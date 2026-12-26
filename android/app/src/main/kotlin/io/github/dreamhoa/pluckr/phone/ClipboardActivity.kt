package io.github.dreamhoa.pluckr.phone

/**
 * 快捷开关「发送剪贴板」开的透明界面。照 KDE Connect 的做法：安卓 10 起后台读不了剪贴板，
 * 只有拿到焦点的界面才行，所以开一个看不见的界面，等窗口拿到焦点再读，读完（或出错）就关。
 */
class ClipboardActivity : TransparentActivity() {
    private var started = false

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (!hasFocus || started || awaitingPermission) return
        started = true
        sendClipboard { it.finish() }
    }
}
