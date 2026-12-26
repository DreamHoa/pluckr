package io.github.dreamhoa.pluckr.phone

import android.content.ContentResolver
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Bundle

/**
 * 分享菜单里的「发送到电脑」：透明界面，接到内容就交给前台服务发，自己关掉。
 * 有 EXTRA_STREAM（文件、图片）走 /file；只有 EXTRA_TEXT 走 /text。
 * 只收 content:// 的文件：file:// 会让本 App 用自己的权限去读那个路径（别的 App 能借它读本 App 自己的私有文件），一律不收。
 */
class ShareActivity : TransparentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        if (awaitingPermission) return // 授权框开着时转了屏：等结果，不重新发
        val uris = streamUris(intent)
        val text = intent.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString()
        if (uris.isEmpty() && text.isNullOrEmpty()) return finish()
        if (!requireReady()) return finish()
        withNotificationPermission {
            if (uris.isNotEmpty()) TransferService.sendFiles(it, uris) else TransferService.sendText(it, text!!)
            it.finish()
        }
    }

    private fun streamUris(i: Intent): List<Uri> = rawUris(i).filter { it.scheme == ContentResolver.SCHEME_CONTENT }

    @Suppress("DEPRECATION")
    private fun rawUris(i: Intent): List<Uri> = if (Build.VERSION.SDK_INT >= 33) {
        if (i.action == Intent.ACTION_SEND_MULTIPLE) i.getParcelableArrayListExtra(Intent.EXTRA_STREAM, Uri::class.java).orEmpty()
        else listOfNotNull(i.getParcelableExtra(Intent.EXTRA_STREAM, Uri::class.java))
    } else {
        if (i.action == Intent.ACTION_SEND_MULTIPLE) i.getParcelableArrayListExtra<Uri>(Intent.EXTRA_STREAM).orEmpty()
        else listOfNotNull(i.getParcelableExtra<Uri>(Intent.EXTRA_STREAM))
    }
}
