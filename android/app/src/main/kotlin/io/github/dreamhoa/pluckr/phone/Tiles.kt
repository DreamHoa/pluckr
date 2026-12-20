package io.github.dreamhoa.pluckr.phone

import android.app.PendingIntent
import android.content.Intent
import android.os.Build
import android.service.quicksettings.Tile
import android.service.quicksettings.TileService

// 快捷设置里的两个开关。点一下就做一次，不保持开关状态（一直是「未激活」样子）。

private fun TileService.openActivity(intent: Intent) {
    intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
    if (Build.VERSION.SDK_INT >= 34) {
        startActivityAndCollapse(PendingIntent.getActivity(this, 0, intent, PendingIntent.FLAG_IMMUTABLE))
    } else {
        @Suppress("DEPRECATION")
        startActivityAndCollapse(intent)
    }
}

private fun TileService.resetTile() {
    qsTile?.let {
        it.state = Tile.STATE_INACTIVE
        it.updateTile()
    }
}

/** 发送剪贴板：开透明的 ClipboardActivity 拿焦点读剪贴板 */
class SendClipboardTile : TileService() {
    override fun onStartListening() = resetTile()
    override fun onClick() = openActivity(Intent(this, ClipboardActivity::class.java))
}

/** 从电脑接收：直接交给前台服务（点快捷开关属于允许从后台启动前台服务的情形）；没选电脑、没填密钥就打开 App 去设置 */
class ReceiveTile : TileService() {
    override fun onStartListening() = resetTile()
    override fun onClick() {
        if (Prefs(this).ready() == null) {
            openActivity(Intent(this, MainActivity::class.java).putExtra(MainActivity.EXTRA_OPEN_SETTINGS, true))
        } else {
            TransferService.receive(this)
        }
    }
}
