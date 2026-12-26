package io.github.dreamhoa.pluckr.phone

// 几个在界面、服务里都要用的小东西：出错说哪一句、读手机剪贴板、权限、选中电脑检查。

import android.Manifest
import android.app.Activity
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.widget.Toast
import java.io.IOException

const val LOCAL_NETWORK_PERMISSION = "android.permission.ACCESS_LOCAL_NETWORK"

fun Context.hasPermission(name: String) = checkSelfPermission(name) == PackageManager.PERMISSION_GRANTED

/** Android 17（API 37）起，目标 37 的应用没有「本地网络」权限就连不上局域网 */
fun Context.localNetworkDenied() = Build.VERSION.SDK_INT >= 37 && !hasPermission(LOCAL_NETWORK_PERMISSION)

/** 给用户看的出错的一句（选哪一句见 chooseError） */
fun Context.describeError(e: Exception): String {
    if (e is TransferException) {
        if (e.status == 0 && localNetworkDenied()) return getString(R.string.err_local_network)
        return chooseError(
            e.status, e.serverMessage,
            getString(R.string.err_unreachable), getString(R.string.err_wrong_key), getString(R.string.err_other, e.status),
        )
    }
    return if (e is IOException && !e.message.isNullOrBlank()) e.message!! else getString(R.string.err_unreachable)
}

/** 读到的手机剪贴板 */
sealed interface ClipRead {
    data class Text(val text: String) : ClipRead
    data class Files(val uris: List<Uri>) : ClipRead
    data object Empty : ClipRead
}

/** 要有焦点的界面才读得到（安卓 10 起）。有文字发文字，没文字但有 URI（图片、文件）发文件 */
fun Context.readClipboard(): ClipRead {
    val clip = getSystemService(ClipboardManager::class.java).primaryClip ?: return ClipRead.Empty
    if (clip.itemCount == 0) return ClipRead.Empty
    val text = clip.getItemAt(0).text?.toString()
    if (!text.isNullOrEmpty()) return ClipRead.Text(text)
    val uris = (0 until clip.itemCount).mapNotNull { clip.getItemAt(it).uri }
    return if (uris.isEmpty()) ClipRead.Empty else ClipRead.Files(uris)
}

/** 开始发之前：选了电脑、填了密钥才行；不行就提示，并把用户带到「设置」。返回 true = 可以发 */
fun Context.requireReady(): Boolean {
    val prefs = Prefs(this)
    if (prefs.ready() != null) return true
    Toast.makeText(this, if (prefs.selected == null) R.string.need_computer else R.string.need_key, Toast.LENGTH_LONG).show()
    startActivity(Intent(this, MainActivity::class.java).putExtra(MainActivity.EXTRA_OPEN_SETTINGS, true).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
    return false
}

/**
 * 带「首次需要时请求通知权限」的 Activity：发之前调 withNotificationPermission，问过一次（不管答应不答应）以后不再问。
 * 没通知权限也能传，只是结果改用 Toast 提示（TransferService 里处理）。
 */
abstract class FlowActivity : Activity() {
    /** 授权框关掉后接着做的事。参数是当时的界面：授权框开着时转屏会重建界面，申请结果交给新的那个 */
    private var afterPermission: ((FlowActivity) -> Unit)? = null

    /** 授权框还开着，要发的内容已经定下（转屏重建后也是） */
    protected val awaitingPermission get() = afterPermission != null

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        @Suppress("UNCHECKED_CAST")
        afterPermission = lastNonConfigurationInstance as? (FlowActivity) -> Unit
    }

    override fun onRetainNonConfigurationInstance(): Any? = afterPermission

    /** 接着做，只做一次 */
    protected fun continueAfterPermission() {
        val next = afterPermission ?: return
        afterPermission = null
        next(this)
    }

    fun withNotificationPermission(next: (FlowActivity) -> Unit) {
        val prefs = getSharedPreferences("perm", MODE_PRIVATE)
        if (Build.VERSION.SDK_INT < 33 || hasPermission(Manifest.permission.POST_NOTIFICATIONS) || prefs.getBoolean("askedNotifications", false)) {
            next(this)
            return
        }
        prefs.edit().putBoolean("askedNotifications", true).apply()
        afterPermission = next
        requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), REQ_NOTIFICATIONS)
    }

    /**
     * 发手机剪贴板（首页的按钮、快捷开关共用）：文字走 /text，图片和文件走 /file；发起后调 after。
     * 读剪贴板要求本界面有焦点：首页有；快捷开关那条路是透明的 ClipboardActivity 拿到焦点后调。
     */
    fun sendClipboard(after: (FlowActivity) -> Unit) {
        if (!requireReady()) return after(this)
        when (val clip = readClipboard()) {
            is ClipRead.Text -> withNotificationPermission { TransferService.sendText(it, clip.text); after(it) }
            is ClipRead.Files -> withNotificationPermission { TransferService.sendFiles(it, clip.uris); after(it) }
            ClipRead.Empty -> { Toast.makeText(this, R.string.clip_empty, Toast.LENGTH_SHORT).show(); after(this) }
        }
    }

    @Deprecated("Deprecated in Java")
    override fun onRequestPermissionsResult(requestCode: Int, permissions: Array<out String>, grantResults: IntArray) {
        if (requestCode == REQ_NOTIFICATIONS) continueAfterPermission()
    }

    companion object {
        const val REQ_NOTIFICATIONS = 1
        const val REQ_LOCAL_NETWORK = 2
    }
}

/**
 * 用户看不见的界面（分享菜单、快捷开关开的）：不在前台了就关掉自己，不留在后台。
 * 授权框还开着就离开（回桌面、锁屏）按没答应算，照样发出去；授权框是透明的，它盖上来时不会走到 onStop。
 */
abstract class TransparentActivity : FlowActivity() {
    override fun onStop() {
        super.onStop()
        if (isChangingConfigurations) return
        continueAfterPermission()
        finish()
    }
}
