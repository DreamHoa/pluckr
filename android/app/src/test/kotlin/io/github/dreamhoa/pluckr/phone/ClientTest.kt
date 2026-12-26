package io.github.dreamhoa.pluckr.phone

// 用 JDK 自带的 com.sun.net.httpserver 当假电脑，测真实请求的格式（头、长度、multipart 体）和各种回应的处理。

import com.sun.net.httpserver.HttpExchange
import com.sun.net.httpserver.HttpServer
import org.json.JSONObject
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Before
import org.junit.Test
import java.io.ByteArrayInputStream
import java.net.InetSocketAddress
import java.net.ServerSocket
import java.util.concurrent.atomic.AtomicReference

class ClientTest {
    private class Seen(val method: String, val path: String, val headers: Map<String, String>, val body: ByteArray)

    private lateinit var server: HttpServer
    private val last = AtomicReference<Seen>()
    private val key = "k7Rm2xQp"
    private lateinit var client: PcClient

    /** 每个测试自己设：收到请求后回什么 */
    private var respond: (HttpExchange, Seen) -> Unit = { ex, _ -> reply(ex, 200, """{"ok":true}""") }

    private fun reply(ex: HttpExchange, status: Int, body: String, extra: Map<String, String> = emptyMap()) {
        val bytes = body.toByteArray(Charsets.UTF_8)
        ex.responseHeaders.add("Content-Type", "application/json; charset=utf-8")
        extra.forEach { (k, v) -> ex.responseHeaders.add(k, v) }
        ex.sendResponseHeaders(status, bytes.size.toLong())
        ex.responseBody.use { it.write(bytes) }
    }

    @Before fun start() {
        server = HttpServer.create(InetSocketAddress("127.0.0.1", 0), 0)
        server.createContext("/") { ex ->
            val headers = ex.requestHeaders.entries.associate { it.key.lowercase() to it.value.first() }
            val seen = Seen(ex.requestMethod, ex.requestURI.path, headers, ex.requestBody.readAllBytes())
            last.set(seen)
            respond(ex, seen)
        }
        server.start()
        client = PcClient(Address("127.0.0.1", server.address.port), key)
    }

    @After fun stop() = server.stop(0)

    @Test fun pingSendsBearerKeyAndReturnsName() {
        respond = { ex, _ -> reply(ex, 200, """{"name":"DESKTOP-7K2M","version":1}""") }
        assertEquals("DESKTOP-7K2M", client.ping())
        assertEquals("GET", last.get().method)
        assertEquals("/ping", last.get().path)
        assertEquals("Bearer $key", last.get().headers["authorization"])
    }

    @Test fun wrongKeyGivesServerMessage() {
        respond = { ex, _ -> reply(ex, 401, """{"error":"密钥不对"}""") }
        val e = runCatching { client.ping() }.exceptionOrNull() as TransferException
        assertEquals(401, e.status)
        assertEquals("密钥不对", e.serverMessage)
    }

    @Test fun nothingListeningIsStatusZero() {
        val port = ServerSocket(0).use { it.localPort } // 拿一个刚释放的端口，没人听
        val e = runCatching { PcClient(Address("127.0.0.1", port), key).ping() }.exceptionOrNull() as TransferException
        assertEquals(0, e.status)
        assertEquals(null, e.serverMessage)
    }

    @Test fun textIsJsonWithLength() {
        val text = "你好 \"world\"\n第二行 😀"
        client.sendText(text)
        val s = last.get()
        assertEquals("POST", s.method)
        assertEquals("/text", s.path)
        assertEquals("application/json; charset=utf-8", s.headers["content-type"])
        assertEquals(s.body.size.toString(), s.headers["content-length"])
        assertEquals(text, JSONObject(s.body.toString(Charsets.UTF_8)).getString("text"))
        assertEquals("Bearer $key", s.headers["authorization"])
    }

    @Test fun textErrorsCarryServerMessage() {
        respond = { ex, _ -> reply(ex, 400, """{"error":"文字为空"}""") }
        val e = runCatching { client.sendText("x") }.exceptionOrNull() as TransferException
        assertEquals(400, e.status)
        assertEquals("文字为空", e.serverMessage)
    }

    @Test fun fileUploadIsFixedLengthMultipartWithExactBody() {
        respond = { ex, _ -> reply(ex, 200, """{"ok":true,"name":"照片 (1).jpg"}""") }
        // 大于 64 KB 缓冲、不是缓冲的整数倍，里面带 \r\n 和一段像边界的字节，确认原样送到
        val content = ByteArray(200_001) { (it * 31 + 7).toByte() }
        val trick = "\r\n--fake\r\n".toByteArray()
        trick.copyInto(content, 1000)
        val progress = ArrayList<Long>()
        val finalName = client.sendFile("照片.jpg", "image/jpeg", content.size.toLong(), ByteArrayInputStream(content)) { progress += it }

        assertEquals("照片 (1).jpg", finalName)
        assertEquals(content.size.toLong(), progress.last())
        assertTrue(progress.zipWithNext().all { (a, b) -> a < b })

        val s = last.get()
        assertEquals("POST", s.method)
        assertEquals("/file", s.path)
        assertEquals("Bearer $key", s.headers["authorization"])
        assertEquals(s.body.size.toString(), s.headers["content-length"])
        assertTrue(s.headers["transfer-encoding"] == null)
        val ct = s.headers.getValue("content-type")
        assertTrue(ct, ct.startsWith("multipart/form-data; boundary="))
        val boundary = ct.substringAfter("boundary=")

        val head = multipartHead(boundary, "照片.jpg", "image/jpeg")
        val tail = multipartTail(boundary)
        assertEquals(head.size + content.size + tail.size, s.body.size)
        assertArrayEquals(head, s.body.copyOfRange(0, head.size))
        assertArrayEquals(content, s.body.copyOfRange(head.size, head.size + content.size))
        assertArrayEquals(tail, s.body.copyOfRange(head.size + content.size, s.body.size))
        val headText = head.toString(Charsets.UTF_8)
        assertTrue(headText, headText.contains("name=\"file\""))
        assertTrue(headText, headText.contains("filename*=UTF-8''%E7%85%A7%E7%89%87.jpg"))
    }

    @Test fun emptyFileStillHasHeadAndTail() {
        client.sendFile("empty.txt", "text/plain", 0, ByteArrayInputStream(ByteArray(0)))
        val s = last.get()
        val boundary = s.headers.getValue("content-type").substringAfter("boundary=")
        assertEquals(multipartHead(boundary, "empty.txt", "text/plain").size + multipartTail(boundary).size, s.body.size)
    }

    @Test fun fileErrorStatusIsReported() {
        respond = { ex, _ -> reply(ex, 500, """{"error":"保存文件夹「D:\\x」不存在"}""") }
        val e = runCatching { client.sendFile("a.bin", "application/octet-stream", 3, ByteArrayInputStream(byteArrayOf(1, 2, 3))) }.exceptionOrNull() as TransferException
        assertEquals(500, e.status)
        assertEquals("保存文件夹「D:\\x」不存在", e.serverMessage)
    }

    @Test fun shortInputIsAnErrorNotASilentTruncation() {
        val e = runCatching { client.sendFile("a.bin", "application/octet-stream", 10, ByteArrayInputStream(ByteArray(4))) }.exceptionOrNull()
        assertTrue(e is java.io.IOException)
    }

    @Test fun failingToReadTheLocalFileIsNotAConnectionError() {
        val broken = object : java.io.InputStream() {
            override fun read(): Int = throw java.io.IOException("EIO")
            override fun read(b: ByteArray, off: Int, len: Int): Int = throw java.io.IOException("EIO")
        }
        val e = runCatching { client.sendFile("a.bin", "application/octet-stream", 10, broken) }.exceptionOrNull()
        assertTrue("$e", e is LocalException && e.reading)
    }

    @Test fun failingToSaveADownloadIsNotAConnectionError() {
        respond = { ex, _ -> reply(ex, 200, "some content") }
        val e = runCatching { client.download(0) { d -> d.input.read(); throw java.io.IOException("ENOSPC") } }.exceptionOrNull()
        assertTrue("$e", e is LocalException && !e.reading)
    }

    /** 走 sendSource 发 content，来源报的大小是 reported；返回（电脑端收全的文件内容，打开了几次来源） */
    private fun sendReported(content: ByteArray, reported: Long): Pair<ByteArray, Int> {
        val dir = java.nio.file.Files.createTempDirectory("send").toFile()
        var opened = 0
        val progress = ArrayList<Pair<Long, Long>>()
        try {
            client.sendSource("a.bin", "application/octet-stream", reported, dir, { opened++; ByteArrayInputStream(content) }) { sent, total -> progress += sent to total }
            assertEquals("temp file left behind", 0, dir.list()!!.size)
        } finally {
            dir.deleteRecursively()
        }
        if (content.isNotEmpty()) assertEquals(content.size.toLong() to content.size.toLong(), progress.last())
        val s = last.get()
        val boundary = s.headers.getValue("content-type").substringAfter("boundary=")
        val head = multipartHead(boundary, "a.bin", "application/octet-stream").size
        return s.body.copyOfRange(head, s.body.size - multipartTail(boundary).size) to opened
    }

    @Test fun wrongReportedSizeStillSendsTheWholeFile() {
        val content = ByteArray(200_001) { (it * 31 + 7).toByte() }
        // 报大了、报小了、报 0、不知道：都收全；报对了只打开一次，不绕缓存文件
        for ((reported, opens) in listOf(300_000L to 2, 100_000L to 2, 200_000L to 2, 0L to 2, -1L to 1, 200_001L to 1)) {
            val (got, opened) = sendReported(content, reported)
            assertArrayEquals("reported $reported", content, got)
            assertEquals("reported $reported", opens, opened)
        }
        assertEquals(0 to 1, sendReported(ByteArray(0), 0).let { it.first.size to it.second })
    }

    @Test fun sourceThatCannotBeOpenedOrCachedIsALocalError() {
        val dir = java.nio.file.Files.createTempDirectory("send").toFile()
        val gone = java.io.File(dir, "gone")
        val open = runCatching { client.sendSource("a", "text/plain", 3, dir, { throw java.io.FileNotFoundException("a") }) }.exceptionOrNull()
        val cache = runCatching { client.sendSource("a", "text/plain", -1, gone, { ByteArrayInputStream(ByteArray(3)) }) }.exceptionOrNull()
        dir.deleteRecursively()
        assertTrue("$open", open is LocalException && open.reading)
        assertTrue("$cache", cache is LocalException && !cache.reading)
        assertEquals(null, last.get())
    }

    @Test fun abortStopsTheCurrentAndLaterRequests() {
        // 在两次读之间中断。不测「正卡在读」时从别的线程中断：JDK 的 disconnect 会等那次读完，安卓的不等
        respond = { ex, _ -> reply(ex, 200, "x".repeat(1000)) }
        val e = runCatching { client.download(0) { d -> d.input.read(); client.abort(); while (d.input.read() >= 0) Unit; throw java.io.IOException("cut") } }.exceptionOrNull()
        assertTrue("$e", e is AbortedException)
        last.set(null)
        assertTrue(runCatching { client.ping() }.exceptionOrNull() is AbortedException)
        assertTrue(runCatching { client.sendSource("a", "text/plain", 1, java.io.File("."), { ByteArrayInputStream(ByteArray(1)) }) }.exceptionOrNull() is AbortedException)
        assertEquals(null, last.get())
    }

    @Test fun pendingTextsAreMatchedByIdNotByOrder() {
        val texts = PendingTexts()
        texts.put("A") // 这一份的启动没送到服务，没人来取
        val b = texts.put("B")
        assertEquals("B", texts.take(b))
        assertEquals(null, texts.take(b))
        assertEquals(null, texts.take(null))
    }

    @Test fun losingTheConnectionDuringADownloadIsStillAConnectionError() {
        // 分块回应，说好 100 字节只给 4 个就断开（固定长度的回应提前断开，JDK 当成正常结束，测不出来；安卓会报错）
        server.stop(0)
        val socket = ServerSocket(0, 1, java.net.InetAddress.getByName("127.0.0.1"))
        val t = Thread {
            socket.accept().use { s ->
                val head = StringBuilder()
                while (!head.endsWith("\r\n\r\n")) head.append(s.getInputStream().read().toChar())
                s.getOutputStream().write("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n64\r\nabcd".toByteArray())
            }
        }
        t.start()
        val e = runCatching { PcClient(Address("127.0.0.1", socket.localPort), key).download(0) { it.input.readBytes() } }.exceptionOrNull()
        t.join()
        socket.close()
        assertTrue("$e", e is TransferException && e.status == 0)
    }

    @Test fun clipboardTextAndFilesAndEmpty() {
        respond = { ex, _ -> reply(ex, 200, """{"type":"text","text":"hi"}""") }
        assertEquals(ClipboardReply.Text("hi"), client.clipboard())
        respond = { ex, _ -> reply(ex, 200, """{"type":"files","files":[{"name":"a.jpg","size":3}]}""") }
        assertEquals(ClipboardReply.Files(listOf(RemoteFile("a.jpg", 3))), client.clipboard())
        respond = { ex, _ -> reply(ex, 404, """{"error":"剪贴板是空的"}""") }
        assertEquals(ClipboardReply.Error(404, "剪贴板是空的"), client.clipboard())
        assertEquals("/clipboard", last.get().path)
    }

    @Test fun downloadReadsNameTypeAndBytes() {
        val data = ByteArray(100_000) { (it % 251).toByte() }
        respond = { ex, _ ->
            ex.responseHeaders.add("Content-Type", "image/jpeg")
            ex.responseHeaders.add("Content-Disposition", "attachment; filename*=UTF-8''%E7%85%A7%E7%89%87.jpg")
            ex.sendResponseHeaders(200, data.size.toLong())
            ex.responseBody.use { it.write(data) }
        }
        val got = client.download(2) { d ->
            assertEquals("照片.jpg", d.name)
            assertEquals("image/jpeg", d.mime)
            assertEquals(data.size.toLong(), d.length)
            d.input.readBytes()
        }
        assertArrayEquals(data, got)
        assertEquals("/clipboard/file/2", last.get().path)
        assertEquals("Bearer $key", last.get().headers["authorization"])
    }

    @Test fun downloadMissingFileIs404WithMessage() {
        respond = { ex, _ -> reply(ex, 404, """{"error":"没有这个文件，请重新读取剪贴板"}""") }
        try {
            client.download(5) { fail("should not get a body") }
            fail("expected an exception")
        } catch (e: TransferException) {
            assertEquals(404, e.status)
            assertEquals("没有这个文件，请重新读取剪贴板", e.serverMessage)
        }
    }

    @Test fun earlyRejectionWhileTheBodyIsStillComingIsReportedByStatus() {
        // 电脑端在读体之前就回 401（密钥不对）：回应先到、体还在路上，读完体再关连接，手机这边要读到那个 401
        server.stop(0)
        val socket = ServerSocket(0, 1, java.net.InetAddress.getByName("127.0.0.1"))
        val t = Thread {
            socket.accept().use { s ->
                val input = s.getInputStream()
                val head = StringBuilder()
                while (!head.endsWith("\r\n\r\n")) head.append(input.read().toChar())
                val total = Regex("(?i)content-length: (\\d+)").find(head)!!.groupValues[1].toLong()
                val body = """{"error":"密钥不对"}""".toByteArray(Charsets.UTF_8)
                s.getOutputStream().write(("HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\nContent-Length: ${body.size}\r\nConnection: close\r\n\r\n").toByteArray() + body)
                s.getOutputStream().flush()
                var left = total
                val buf = ByteArray(64 * 1024)
                while (left > 0) {
                    val n = input.read(buf)
                    if (n < 0) break
                    left -= n
                }
            }
        }
        t.start()
        val big = ByteArray(4 * 1024 * 1024)
        val e = runCatching { PcClient(Address("127.0.0.1", socket.localPort), key).sendFile("big.bin", "application/octet-stream", big.size.toLong(), ByteArrayInputStream(big)) }.exceptionOrNull() as TransferException
        t.join()
        socket.close()
        // JVM 的 HttpURLConnection 在流式上传遇到 401 时拿不到回应体（抛 HttpRetryException），所以只认状态码；句子由「按 401 的备用文案」补
        assertEquals(401, e.status)
    }
}
