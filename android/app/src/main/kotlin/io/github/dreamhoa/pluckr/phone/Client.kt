package io.github.dreamhoa.pluckr.phone

// 和电脑端说话：HttpURLConnection，不用第三方库。这个文件不碰安卓框架，JVM 单元测试里用假服务端测。
// 上传用固定长度流式（setFixedLengthStreamingMode），边读边写，文件不进内存；下载同样边读边交给调用方写盘。

import org.json.JSONObject
import java.io.IOException
import java.io.InputStream
import java.net.HttpRetryException
import java.net.HttpURLConnection
import java.net.URL

/** status 0 = 没连上（网络不通、超时、中途断开）；其它是电脑端回的 HTTP 状态码，serverMessage 是它给的那一句 */
class TransferException(val status: Int, val serverMessage: String?, cause: Throwable? = null) : IOException(serverMessage ?: "HTTP $status", cause)

/** 下载一个文件时电脑端给的信息 */
class Download(val name: String?, val mime: String?, val length: Long, val input: InputStream)

class PcClient(private val address: Address, private val key: String) {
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

    /** 发请求、读回应；网络层的错误统一成 status 0 的 TransferException */
    private fun <T> call(method: String, path: String, block: (HttpURLConnection) -> T): T {
        val c = open(method, path)
        try {
            return block(c)
        } catch (e: TransferException) {
            throw e
        } catch (e: HttpRetryException) {
            // 流式上传遇到 401，JDK 会抛这个而不是给回应（说「流式不能重试认证」）；状态码在里面，句子拿不到，调用方用按状态码的备用文案
            throw TransferException(e.responseCode(), null, e)
        } catch (e: IOException) {
            throw TransferException(0, null, e)
        } finally {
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
     * 发一个文件，返回电脑上最终的文件名。length 必须是内容的真实字节数（固定长度流式要先知道）。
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
                        val n = input.read(buf)
                        if (n < 0) break
                        out.write(buf, 0, n)
                        sent += n
                        onProgress(sent)
                    }
                    if (sent != length) throw IOException("size changed: $sent != $length")
                    out.write(tail)
                }
            } catch (e: IOException) {
                // 电脑端不收（密钥不对、文件夹不存在）会在读完体之前就回应并断开：这时手机这边写会报断管，回应其实已经到了
                val status = try { c.responseCode } catch (_: IOException) { -1 }
                if (status >= 400) throw failure(c)
                throw e
            }
            if (c.responseCode != 200) throw failure(c)
            JSONObject(readBody(c.inputStream)).optString("name", name)
        }
    }

    /** GET /clipboard：电脑剪贴板里是什么 */
    fun clipboard(): ClipboardReply = call("GET", "/clipboard") { c ->
        val status = c.responseCode
        val body = readBody(if (status == 200) c.inputStream else c.errorStream)
        parseClipboardReply(status, body)
    }

    /** GET /clipboard/file/<序号>：把文件内容交给 block（block 里读完 input；返回后连接就关了） */
    fun <T> download(index: Int, block: (Download) -> T): T = call("GET", "/clipboard/file/$index") { c ->
        if (c.responseCode != 200) throw failure(c)
        val info = Download(
            parseDispositionName(c.getHeaderField("Content-Disposition")),
            c.contentType?.substringBefore(';')?.trim(),
            c.contentLengthLong,
            c.inputStream,
        )
        block(info)
    }
}
