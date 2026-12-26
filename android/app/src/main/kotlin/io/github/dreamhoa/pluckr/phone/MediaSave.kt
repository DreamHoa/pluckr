package io.github.dreamhoa.pluckr.phone

import android.content.ContentValues
import android.content.Context
import android.net.Uri
import android.os.Environment
import android.provider.MediaStore
import android.webkit.MimeTypeMap
import java.io.IOException
import java.io.InputStream

/**
 * 把从电脑收到的文件存进媒体库：图片进 Pictures/Pluckr，其余进 Download/Pluckr。
 * 用 MediaStore（安卓 10 起不需要存储权限）；写的时候标 IS_PENDING，写完才对别的应用可见；失败删掉。
 * 重名由 MediaStore 自己改成 `名字 (1).扩展名`。返回存在哪、存的类型（给点通知打开用）、是不是存进了图片。
 */
data class Saved(val uri: Uri, val type: String, val image: Boolean)

fun Context.saveToMediaStore(name: String, mime: String?, input: InputStream, onProgress: (Long) -> Unit): Saved {
    val image = isImage(mime, name)
    val collection = if (image) MediaStore.Images.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)
    else MediaStore.Downloads.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)
    val type = mime?.takeIf { it != "application/octet-stream" }
        ?: MimeTypeMap.getSingleton().getMimeTypeFromExtension(name.substringAfterLast('.', "").lowercase())
        ?: if (image) "image/jpeg" else "application/octet-stream"
    val values = ContentValues().apply {
        put(MediaStore.MediaColumns.DISPLAY_NAME, name)
        put(MediaStore.MediaColumns.MIME_TYPE, type)
        put(MediaStore.MediaColumns.RELATIVE_PATH, (if (image) Environment.DIRECTORY_PICTURES else Environment.DIRECTORY_DOWNLOADS) + "/Pluckr")
        put(MediaStore.MediaColumns.IS_PENDING, 1)
    }
    val uri = try {
        contentResolver.insert(collection, values)
    } catch (e: RuntimeException) {
        throw IOException(e.message, e)
    } ?: throw IOException("MediaStore insert failed")
    try {
        contentResolver.openOutputStream(uri)!!.use { out ->
            val buf = ByteArray(64 * 1024)
            var done = 0L
            while (true) {
                val n = input.read(buf)
                if (n < 0) break
                out.write(buf, 0, n)
                done += n
                onProgress(done)
            }
        }
        contentResolver.update(uri, ContentValues().apply { put(MediaStore.MediaColumns.IS_PENDING, 0) }, null, null)
        return Saved(uri, type, image)
    } catch (e: Exception) {
        try { contentResolver.delete(uri, null, null) } catch (_: Exception) {}
        throw if (e is IOException) e else IOException(e.message, e)
    }
}
