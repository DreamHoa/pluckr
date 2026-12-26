package io.github.dreamhoa.pluckr.phone

// 和电脑端说话：HttpURLConnection，不用第三方库。这个文件不碰安卓框架，JVM 单元测试里用假服务端测。
// 上传用固定长度流式（setFixedLengthStreamingMode），边读边写，文件不进内存；下载同样边读边交给调用方写盘。

import org.json.JSONObject
import java.io.File
import java.io.FilterInputStream
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import java.net.HttpRetryException
import java.net.HttpURLConnection
import java.net.URL

/** status 0 = 没连上（网络不通、超时、中途断开）；其它是电脑端回的 HTTP 状态码，serverMessage 是它给的那一句 */
class TransferException(val status: Int, val serverMessage: String?, cause: Throwable? = null) : IOException(serverMessage ?: "HTTP $status", cause)

/** 手机本地读写出错，和连接无关。reading：读不了要发的内容；否则是存不下（收到的文件、发之前的缓存） */
class LocalException(val reading: Boolean, cause: IOException) : IOException(cause.message, cause)

/** 内容的实际字节数和说好的长度不一样 */
class SizeMismatchException(message: String) : IOException(message)

/** 被 PcClient.abort 中断 */
class AbortedException(cause: Throwable? = null) : IOException("aborted", cause)

private inline fun <T> local(reading: Boolean, block: () -> T): T = try {
    block()
} catch (e: IOException) {
    throw LocalException(reading, e)
}

/** 从电脑来的流：读的时候出错是连接断了。调用方边读边写本地文件，靠这一层分清是哪边的错 */
private class NetworkInput(input: InputStream) : FilterInputStream(input) {
    override fun read(): Int = net { super.read() }
    override fun read(b: ByteArray, off: Int, len: Int): Int = net { super.read(b, off, len) }

    private inline fun net(block: () -> Int): Int = try {
        block()
    } catch (e: IOException) {
        throw TransferException(0, null, e)
    }
}

/** 下载一个文件时电脑端给的信息 */
class Download(val name: String?, val mime: String?, val length: Long, val input: InputStream)

class PcClient(private val address: Address, private val key: String) {
    @Volatile private var aborted = false
    @Volatile private var current: HttpURLConnection? = null

    /** 中断正在做的，之后的也都不做，一律抛 AbortedException。可以在别的线程调（安卓的 disconnect 就是只断开连接、不动流） */
    fun abort() {
        aborted = true
        current?.disconnect()
    }

    private fun open(method: String, path: String): HttpURLConnection {
        val c = URL("http://${address.host}:${address.port}$path").openConnection() as HttpURLConnection
        c.requestMethod = method
        c.connectTimeout = 5_000
        c.readTimeout = 30_000
        c.useCaches = false
        c.instanceFollowRedirects = false
        c.setRequestProperty("Authorization", "Bearer $key")
        c.setRequestProperty("Connection", "close")
        return c
    }

    private fun readBody(stream: InputStream?): String = try {
        stream?.use { it.readBytes().toString(Charsets.UTF_8) } ?: ""
    } catch (_: IOException) {
        ""
    }

    /** 非 2xx 的回应变成 TransferException */
    private fun failure(c: HttpURLConnection): TransferException =
        TransferException(c.responseCode, serverError(readBody(c.errorStream)))

    /** 发请求、读回应；网络层的错误统一成 status 0 的 TransferException，本地读写的错误（LocalException、SizeMismatchException）原样抛出 */
    private fun <T> call(method: String, path: String, block: (HttpURLConnection) -> T): T {
        val c = open(method, path)
        current = c
        try {
            if (aborted) throw AbortedException()
            return block(c)
        } catch (e: IOException) {
            throw when {
                aborted -> AbortedException(e)
                e is TransferException || e is LocalException || e is SizeMismatchException -> e
                // 流式上传遇到 401，JDK 会抛这个而不是给回应（说「流式不能重试认证」）；状态码在里面，句子拿不到，调用方用按状态码的备用文案
                e is HttpRetryException -> TransferException(e.responseCode(), null, e)
                else -> TransferException(0, null, e)
            }
        } finally {
            current = null
            c.disconnect()
        }
    }

    /** 测试连接：返回电脑的设备名 */
    fun ping(): String = call("GET", "/ping") { c ->
        if (c.responseCode != 200) throw failure(c)
        JSONObject(readBody(c.inputStream)).optString("name")
    }

    fun sendText(text: String) {
        val body = JSONObject().put("text", text).toString().toByteArray(Charsets.UTF_8)
        call("POST", "/text") { c ->
            c.doOutput = true
            c.setFixedLengthStreamingMode(body.size)
            c.setRequestProperty("Content-Type", "application/json; charset=utf-8")
            c.outputStream.use { it.write(body) }
            if (c.responseCode != 200) throw failure(c)
        }
    }

    /**
     * 发一个文件，返回电脑上最终的文件名。length 必须是内容的真实字节数（固定长度流式要先知道），不一致抛 SizeMismatchException
     * （这时请求体不完整，电脑端会丢掉）。
     * onProgress 收到已发的内容字节数。
     */
    fun sendFile(name: String, mime: String, length: Long, input: InputStream, onProgress: (Long) -> Unit = {}): String {
        val boundary = newBoundary()
        val head = multipartHead(boundary, name, mime)
        val tail = multipartTail(boundary)
        return call("POST", "/file") { c ->
            c.doOutput = true
            c.setFixedLengthStreamingMode(head.size + length + tail.size)
            c.setRequestProperty("Content-Type", multipartContentType(boundary))
            try {
                c.outputStream.use { out ->
                    out.write(head)
                    val buf = ByteArray(64 * 1024)
                    var sent = 0L
                    while (true) {
                        val n = local(reading = true) { input.read(buf) }
                        if (n < 0) break
                        if (sent + n > length) throw SizeMismatchException("more than $length")
                        out.write(buf, 0, n)
                        sent += n
                        onProgress(sent)
                    }
                    if (sent != length) throw SizeMismatchException("$sent != $length")
                    out.write(tail)
                }
            } catch (e: IOException) {
                if (e is LocalException || e is SizeMismatchException) throw e
                // 电脑端不收（密钥不对、文件夹不存在）会在读完体之前就回应并断开：这时手机这边写会报断管，回应其实已经到了
                val status = try { c.responseCode } catch (_: IOException) { -1 }
                if (status >= 400) throw failure(c)
                throw e
            }
            if (c.responseCode != 200) throw failure(c)
            JSONObject(readBody(c.inputStream)).optString("name", name)
        }
    }

    /**
     * 发一个来源：open 每次打开一份新的流，size 是来源报的大小（不知道传负数）。
     * 报的大小不一定准，和实际对不上时，跟不知道大小一样，先拷进 cacheDir 的临时文件量出真实长度再发。
     * onProgress 收到已发的字节数和总数。
     */
    fun sendSource(name: String, mime: String, size: Long, cacheDir: File, open: () -> InputStream, onProgress: (Long, Long) -> Unit = { _, _ -> }): String {
        if (size >= 0) {
            try {
                return local(reading = true) { open() }.use { input -> sendFile(name, mime, size, input) { onProgress(it, size) } }
            } catch (_: SizeMismatchException) {
            }
        }
        val temp = local(reading = false) { File.createTempFile("send", null, cacheDir) }
        try {
            local(reading = true) { open() }.use { input -> local(reading = false) { temp.outputStream() }.use { copy(input, it) } }
            val length = temp.length()
            return temp.inputStream().use { input -> sendFile(name, mime, length, input) { onProgress(it, length) } }
        } finally {
            temp.delete()
        }
    }

    private fun copy(input: InputStream, out: OutputStream) {
        val buf = ByteArray(64 * 1024)
        while (true) {
            if (aborted) throw AbortedException()
            val n = local(reading = true) { input.read(buf) }
            if (n < 0) return
            local(reading = false) { out.write(buf, 0, n) }
        }
    }

    /** GET /clipboard：电脑剪贴板里是什么 */
    fun clipboard(): ClipboardReply = call("GET", "/clipboard") { c ->
        val status = c.responseCode
        val body = readBody(if (status == 200) c.inputStream else c.errorStream)
        parseClipboardReply(status, body)
    }

    /** GET /clipboard/file/<序号>：把文件内容交给 block（block 里读完 input；返回后连接就关了）。block 里除了读 input 以外的 IOException 算本地存不下 */
    fun <T> download(index: Int, block: (Download) -> T): T = call("GET", "/clipboard/file/$index") { c ->
        if (c.responseCode != 200) throw failure(c)
        val info = Download(
            parseDispositionName(c.getHeaderField("Content-Disposition")),
            c.contentType?.substringBefore(';')?.trim(),
            c.contentLengthLong,
            NetworkInput(c.inputStream),
        )
        try {
            block(info)
        } catch (e: TransferException) {
            throw e
        } catch (e: IOException) {
            throw LocalException(reading = false, e)
        }
    }
}
