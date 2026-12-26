package io.github.dreamhoa.pluckr.phone

// 前台服务：真正收发的地方。分享菜单、快捷开关、首页的按钮都把活交给它，通知栏显示进度和结果。
// 活排队，一个工作线程一个一个做；全部做完才停服务。

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.net.Uri
import android.os.Build
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.provider.OpenableColumns
import android.system.ErrnoException
import android.system.OsConstants
import android.app.DownloadManager
import android.widget.Toast
import java.io.IOException
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicInteger

/** 等着发的文字，凭编号取：哪次启动没送到服务，只丢那一份，后面的不会错位 */
class PendingTexts {
    private val texts = ConcurrentHashMap<String, String>()
    fun put(text: String): String = UUID.randomUUID().toString().also { texts[it] = text }
    fun take(id: String?): String? = id?.let(texts::remove)
}

class TransferService : Service() {
    private val worker = Executors.newSingleThreadExecutor()
    private val main = Handler(Looper.getMainLooper())
    /** 只在主线程改：还没做完的活的个数 */
    private var pending = 0
    /** 只在主线程用：最后收到的启动编号；还没做完的活各自用的连接 */
    private var lastStartId = 0
    private val clients = ArrayList<PcClient>()
    /** 前台时限到了，正在收尾：不再更新进度通知（服务已不在前台，发了就没人收走） */
    @Volatile private var timedOut = false
    private lateinit var notifications: NotificationManager
    private var lastProgressAt = 0L

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        notifications = getSystemService(NotificationManager::class.java)
        notifications.createNotificationChannel(NotificationChannel(CH_PROGRESS, getString(R.string.channel_progress), NotificationManager.IMPORTANCE_LOW))
        notifications.createNotificationChannel(NotificationChannel(CH_RESULT, getString(R.string.channel_result), NotificationManager.IMPORTANCE_DEFAULT))
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        lastStartId = startId
        val text = if (intent?.action == ACTION_TEXT) TEXTS.take(intent.getStringExtra(EXTRA_TEXT_ID)) else null
        val failed = failedTitle(intent?.action)
        // startForegroundService 之后要尽快调 startForeground
        try {
            startForeground(FG_ID, progress(getString(R.string.notif_preparing), -1), ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC)
        } catch (_: IllegalStateException) {
            // ForegroundServiceStartNotAllowedException：前台时限用完了（见 onTimeout），打开过一次 App 才能再传
            result(getString(failed), getString(R.string.err_time_limit), null)
            finishIfIdle()
            return START_NOT_STICKY
        }
        timedOut = false
        // 发给哪台在提交时就定下：排队期间换了选中的电脑，排着的这些仍发给原来那台
        val target = client()
        val job: (() -> Unit)? = when (intent?.action) {
            ACTION_TEXT -> text?.let { { sendText(target, it) } }
            ACTION_FILES -> intent.clipData?.let { clip -> val uris = (0 until clip.itemCount).mapNotNull { clip.getItemAt(it).uri }; { sendFiles(target, uris) } }
            ACTION_RECEIVE -> ({ receive(target) })
            else -> null
        }
        if (job == null) {
            finishIfIdle()
            return START_NOT_STICKY
        }
        pending++
        target?.let(clients::add)
        worker.execute {
            try {
                job()
            } catch (e: Exception) {
                result(getString(failed), detail(e), null)
            } finally {
                main.post { pending--; clients.remove(target); finishIfIdle() }
            }
        }
        return START_NOT_STICKY
    }

    override fun onDestroy() {
        worker.shutdown()
        super.onDestroy()
    }

    /**
     * 没活了就停（前台通知跟着服务一起消失）。要带最后收到的启动编号：这时可能又有一次启动已经发出、还没送到 onStartCommand，
     * 不带编号会把它一起停掉，系统见它没来得及调 startForeground 就让 App 崩溃；带了编号，有新的启动时这次停止不算数。
     */
    private fun finishIfIdle() {
        if (pending == 0) stopSelfResult(lastStartId)
    }

    /**
     * 安卓 15 起 dataSync 前台服务 24 小时内累计最多 6 小时（App 回到前台重新算），到了系统调这里，几秒内不退出前台就让 App 崩溃。
     * 正在传的和排着的都中断，各自按失败报。
     */
    override fun onTimeout(startId: Int, fgsType: Int) {
        timedOut = true
        clients.forEach { it.abort() }
        stopForeground(STOP_FOREGROUND_REMOVE)
        stopSelfResult(lastStartId)
    }

    // ───────────── 做事 ─────────────

    private fun client(): PcClient? = Prefs(this).ready()?.let { (a, k) -> PcClient(a, k) }

    /** 存不下是不是因为空间满了：系统的错误码在原因里，可能隔着几层 */
    private fun storageFull(e: Throwable) = generateSequence(e) { it.cause }.any { it is ErrnoException && it.errno == OsConstants.ENOSPC }

    /** 出错的说明 */
    private fun detail(e: Exception): String = when {
        e is LocalException -> getString(if (e.reading) R.string.err_file_unreadable else if (storageFull(e)) R.string.err_storage_full else R.string.err_file_unsaved)
        e is AbortedException -> getString(R.string.err_time_limit) // 只有 onTimeout 会中断
        else -> describeError(e)
    }

    private fun sendText(target: PcClient?, text: String) {
        val client = target ?: return result(getString(R.string.send_failed), getString(R.string.need_key), null)
        try {
            client.sendText(text)
            result(getString(R.string.sent_text), null, null)
        } catch (e: IOException) {
            result(getString(R.string.send_failed), detail(e), null)
        }
    }

    private fun sendFiles(target: PcClient?, uris: List<Uri>) {
        val client = target ?: return result(getString(R.string.send_failed), getString(R.string.need_key), null)
        // 先问一声：密钥不对时电脑端不等文件发完就回应，大文件发到一半连接可能被重置、看不到那句回应；先 ping 能得到明确的错误
        try {
            client.ping()
        } catch (e: IOException) {
            return result(getString(R.string.send_failed), detail(e), null)
        }
        var sentCount = 0
        for ((i, uri) in uris.withIndex()) {
            val meta = meta(uri)
            val title = if (uris.size == 1) getString(R.string.notif_sending, meta.name) else getString(R.string.notif_sending_n, meta.name, i + 1, uris.size)
            showProgress(title, 0, force = true)
            try {
                upload(client, uri, meta) { sent, total -> showProgress(title, if (total > 0) (sent * 1000 / total).toInt() else -1) }
                sentCount++
            } catch (e: IOException) {
                val msg = detail(e)
                result(
                    getString(R.string.send_failed),
                    if (uris.size == 1) msg else getString(R.string.sent_partial, sentCount, uris.size, msg),
                    null,
                )
                return
            } catch (e: SecurityException) {
                result(getString(R.string.send_failed), getString(R.string.err_file_unreadable), null)
                return
            }
        }
        result(getString(R.string.sent_files, sentCount), null, null)
    }

    private class Meta(val name: String, val mime: String, val size: Long)

    private fun meta(uri: Uri): Meta {
        var name: String? = null
        var size = -1L
        if (uri.scheme == "content") {
            try {
                contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE), null, null, null)?.use { c ->
                    if (c.moveToFirst()) {
                        name = c.getString(0)
                        if (!c.isNull(1)) size = c.getLong(1)
                    }
                }
            } catch (_: Exception) {}
        }
        val mime = contentResolver.getType(uri) ?: "application/octet-stream"
        return Meta(name?.takeIf { it.isNotBlank() } ?: uri.lastPathSegment ?: "file", mime, size)
    }

    /** 长度要先知道：问文件本身，其次问提供方报的大小；都不知道（管道）或报的不准，sendSource 会先拷进缓存文件 */
    private fun upload(client: PcClient, uri: Uri, meta: Meta, onProgress: (Long, Long) -> Unit) {
        val real = try { contentResolver.openAssetFileDescriptor(uri, "r")?.use { it.length } ?: -1L } catch (_: IOException) { -1L }
        val open = { contentResolver.openInputStream(uri) ?: throw IOException("no stream: $uri") }
        client.sendSource(meta.name, meta.mime, if (real >= 0) real else meta.size, cacheDir, open, onProgress)
    }

    private fun receive(target: PcClient?) {
        val client = target ?: return result(getString(R.string.receive_failed), getString(R.string.need_key), null)
        showProgress(getString(R.string.notif_receiving), -1, force = true)
        try {
            when (val reply = client.clipboard()) {
                is ClipboardReply.Text -> main.post {
                    // 文字太大（超过系统单次传输的上限，约 1 MB）时这里会抛异常；在主线程，外面的 try 接不住，不接就闪退
                    try {
                        getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("PC", reply.text))
                        Toast.makeText(this, R.string.received_text, Toast.LENGTH_SHORT).show()
                    } catch (_: RuntimeException) {
                        result(getString(R.string.receive_failed), getString(R.string.err_text_too_large), null)
                    }
                }
                is ClipboardReply.Files -> receiveFiles(client, reply.files)
                is ClipboardReply.Error -> {
                    val e = TransferException(reply.status, reply.message)
                    result(getString(R.string.receive_failed), detail(e), null)
                }
            }
        } catch (e: IOException) {
            result(getString(R.string.receive_failed), detail(e), null)
        }
    }

    private fun receiveFiles(client: PcClient, files: List<RemoteFile>) {
        val saved = ArrayList<Saved>()
        for ((i, f) in files.withIndex()) {
            val title = getString(R.string.notif_receiving_file, f.name)
            showProgress(title, 0, force = true)
            try {
                client.download(i) { d ->
                    val name = safeLocalName(d.name ?: f.name)
                    val total = if (d.length > 0) d.length else f.size
                    // 点通知打开用存进媒体库时定的类型：电脑端给文字类文件回的是 octet-stream（照顾 iPhone），按它打开找不到应用
                    saved += saveToMediaStore(name, d.mime, d.input) { done -> showProgress(title, if (total > 0) (done * 1000 / total).toInt() else -1) }
                }
            } catch (e: IOException) {
                result(getString(R.string.receive_failed), detail(e), receivedNotice(saved).open)
                return
            }
        }
        val n = receivedNotice(saved)
        result(getString(R.string.received_files, saved.size), n.detail, n.open, toastDetail = !n.tappable)
    }

    private class Notice(val open: Intent?, val detail: String, val tappable: Boolean)

    /**
     * 收完文件后点通知做什么、说明写什么。一个文件就打开它（APK 会进安装界面，要 REQUEST_INSTALL_PACKAGES）；
     * 多个且都在下载里就打开系统的下载列表；有照片的批次不给入口（照片存在图片文件夹，下载列表里看不到，系统也没有通用的「打开某个相册」）。
     * 打得开说明写「点击打开」，打不开写存在哪（点通知照样试着打开，万一查得不准也不少一条路）
     */
    private fun receivedNotice(saved: List<Saved>): Notice {
        val images = saved.count { it.image }
        val open = when {
            saved.isEmpty() -> null
            saved.size == 1 -> Intent(Intent.ACTION_VIEW).setDataAndType(saved[0].uri, saved[0].type).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            images == 0 -> Intent(DownloadManager.ACTION_VIEW_DOWNLOADS)
            else -> null
        }
        if (open?.resolveActivity(packageManager) != null) return Notice(open, getString(R.string.received_tap_open), true)
        val downloads = getString(R.string.folder_downloads)
        val pictures = getString(R.string.folder_pictures)
        val place = when (images) {
            0 -> getString(R.string.saved_to, downloads)
            saved.size -> getString(R.string.saved_to, pictures)
            else -> getString(R.string.saved_to_both, downloads, pictures)
        }
        return Notice(open, place, false)
    }

    // ───────────── 通知 ─────────────

    private fun progress(title: String, permille: Int): Notification {
        val open = PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE)
        val b = Notification.Builder(this, CH_PROGRESS)
            .setSmallIcon(R.drawable.ic_laptop)
            .setContentTitle(title)
            .setContentIntent(open)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setProgress(1000, permille.coerceAtLeast(0), permille < 0)
        // 安卓 12（API 31）才有；10、11 上调它直接闪退。旧版本本来就立即显示前台通知
        if (Build.VERSION.SDK_INT >= 31) b.setForegroundServiceBehavior(Notification.FOREGROUND_SERVICE_IMMEDIATE)
        return b.build()
    }

    /** 更新进度条；一秒最多刷三四次，不然通知栏被刷爆 */
    private fun showProgress(title: String, permille: Int, force: Boolean = false) {
        if (timedOut) return
        val now = System.currentTimeMillis()
        if (!force && now - lastProgressAt < 300) return
        lastProgressAt = now
        notifications.notify(FG_ID, progress(title, permille))
    }

    /**
     * 做完了：通知栏留一条结果（点了打开）。没有通知权限的话通知看不到，改用 Toast。
     * detail 为 null 时只有标题。open 是点通知要做的事。
     */
    private fun result(title: String, detail: String?, open: Intent?, toastDetail: Boolean = open == null) {
        val id = RESULT_IDS.getAndIncrement()
        val tap = open?.let { PendingIntent.getActivity(this, id, it, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT) }
        val b = Notification.Builder(this, CH_RESULT)
            .setSmallIcon(R.drawable.ic_laptop)
            .setContentTitle(title)
            .setAutoCancel(true)
        if (detail != null) b.setContentText(detail).setStyle(Notification.BigTextStyle().bigText(detail))
        if (tap != null) b.setContentIntent(tap)
        notifications.notify(id, b.build())
        if (!notifications.areNotificationsEnabled()) {
            main.post { Toast.makeText(this, if (detail != null && toastDetail) "$title: $detail" else title, Toast.LENGTH_LONG).show() }
        }
    }

    companion object {
        private const val ACTION_TEXT = "io.github.dreamhoa.pluckr.phone.SEND_TEXT"
        private const val ACTION_FILES = "io.github.dreamhoa.pluckr.phone.SEND_FILES"
        private const val ACTION_RECEIVE = "io.github.dreamhoa.pluckr.phone.RECEIVE"
        private const val CH_PROGRESS = "progress"
        private const val CH_RESULT = "result"
        private const val FG_ID = 1
        private const val RESULT_ID_BASE = 100

        /** 结果通知的编号：整个进程里递增。服务每做完一批就停，放在实例里的话下次又从 100 开始，把上一条没点的结果顶掉 */
        private val RESULT_IDS = AtomicInteger(RESULT_ID_BASE)

        /** 文字可能很大，Intent 装不下（Binder 限 1 MB）：留在同一个进程里，Intent 只带编号 */
        private val TEXTS = PendingTexts()
        private const val EXTRA_TEXT_ID = "textId"

        private fun failedTitle(action: String?) = if (action == ACTION_RECEIVE) R.string.receive_failed else R.string.send_failed

        /** 安卓 12 起 App 退到后台几秒后就不许开前台服务，抛 ForegroundServiceStartNotAllowedException（授权框开着时离开就可能赶上）：提示失败，不闪退 */
        private fun start(context: Context, intent: Intent): Boolean = try {
            context.startForegroundService(intent)
            true
        } catch (_: IllegalStateException) {
            Toast.makeText(context, failedTitle(intent.action), Toast.LENGTH_LONG).show()
            false
        }

        fun sendText(context: Context, text: String) {
            val id = TEXTS.put(text)
            if (!start(context, Intent(context, TransferService::class.java).setAction(ACTION_TEXT).putExtra(EXTRA_TEXT_ID, id))) TEXTS.take(id)
        }

        /** 文件的内容不走 Intent，只传 URI；FLAG_GRANT_READ_URI_PERMISSION 把读权限一起交给服务 */
        fun sendFiles(context: Context, uris: List<Uri>) {
            val clip = ClipData.newRawUri("", uris[0])
            uris.drop(1).forEach { clip.addItem(ClipData.Item(it)) }
            val intent = Intent(context, TransferService::class.java).setAction(ACTION_FILES).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            intent.clipData = clip
            start(context, intent)
        }

        fun receive(context: Context) {
            start(context, Intent(context, TransferService::class.java).setAction(ACTION_RECEIVE))
        }
    }
}
