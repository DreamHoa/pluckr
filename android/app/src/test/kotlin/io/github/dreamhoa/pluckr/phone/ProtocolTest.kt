package io.github.dreamhoa.pluckr.phone

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ProtocolTest {
    // ───────────── 地址 ─────────────

    @Test fun addressWithPort() = assertEquals(Address("192.168.1.23", 53321), parseAddress("192.168.1.23:53321"))

    @Test fun addressWithoutPortUsesDefault() {
        assertEquals(Address("desktop-7k2m.local", 53320), parseAddress("desktop-7k2m.local"))
        assertEquals(53320, DEFAULT_PORT)
    }

    @Test fun addressWithHttpPrefixAndPath() {
        assertEquals(Address("pc.local", 8080), parseAddress("http://pc.local:8080/"))
        assertEquals(Address("10.0.0.5", 53320), parseAddress("  HTTP://10.0.0.5/app  "))
        assertEquals(Address("10.0.0.5", 9000), parseAddress("https://10.0.0.5:9000/x?y=1"))
    }

    @Test fun badAddressesAreRejected() {
        for (bad in listOf("", "  ", "http://", ":53320", "pc:abc", "pc:0", "pc:65536", "pc:-1", "a b:1", "pc..:1".replace("..", "_"), "-pc:1", "::1", "[::1]:1", "pc:1:2")) {
            assertNull("should reject: $bad", parseAddress(bad))
        }
    }

    @Test fun addressPortBoundaries() {
        assertEquals(1, parseAddress("pc:1")?.port)
        assertEquals(65535, parseAddress("pc:65535")?.port)
        assertEquals("pc:53320", parseAddress("pc")?.text)
    }

    // ───────────── multipart ─────────────

    @Test fun multipartHeadAndTailForAsciiName() {
        val head = multipartHead("BOUND", "a.jpg", "image/jpeg").toString(Charsets.UTF_8)
        assertEquals(
            "--BOUND\r\n" +
                "Content-Disposition: form-data; name=\"file\"; filename=\"a.jpg\"; filename*=UTF-8''a.jpg\r\n" +
                "Content-Type: image/jpeg\r\n\r\n",
            head,
        )
        assertEquals("\r\n--BOUND--\r\n", multipartTail("BOUND").toString(Charsets.UTF_8))
    }

    @Test fun multipartHeadForChineseName() {
        val head = multipartHead("B", "照片 1.jpg", "image/jpeg").toString(Charsets.UTF_8)
        // 旧服务端看 filename（非 ASCII 换成 _），认 filename* 的看 UTF-8 百分号编码；空格是 %20 不是 +
        assertTrue(head, head.contains("filename=\"__ 1.jpg\""))
        assertTrue(head, head.contains("filename*=UTF-8''%E7%85%A7%E7%89%87%201.jpg\r\n"))
        assertTrue(head.endsWith("\r\n\r\n"))
    }

    @Test fun fallbackNameNeverBreaksTheQuotedString() {
        assertEquals("a_b_c_d.txt", asciiFallbackName("a\"b\\c\nd.txt"))
    }

    @Test fun percentEncodingKeepsSafeCharsAndEncodesTheRest() {
        assertEquals("a-b_c.d~e", percentEncodeUtf8("a-b_c.d~e"))
        assertEquals("%25%2F%3B%3D%27%22", percentEncodeUtf8("%/;='\""))
        assertEquals("%F0%9F%98%80", percentEncodeUtf8("😀"))
    }

    @Test fun boundariesAreUnique() = assertTrue(newBoundary() != newBoundary())

    @Test fun contentTypeCarriesBoundary() = assertEquals("multipart/form-data; boundary=XYZ", multipartContentType("XYZ"))

    // ───────────── /clipboard 回应 ─────────────

    @Test fun clipboardText() {
        assertEquals(ClipboardReply.Text("你好\n\"world\""), parseClipboardReply(200, """{"type":"text","text":"你好\n\"world\""}"""))
    }

    @Test fun clipboardFiles() {
        val r = parseClipboardReply(200, """{"type":"files","files":[{"name":"a.jpg","size":123},{"name":"照片.png","size":4}]}""")
        assertEquals(ClipboardReply.Files(listOf(RemoteFile("a.jpg", 123), RemoteFile("照片.png", 4))), r)
    }

    @Test fun clipboardErrorsKeepServerMessage() {
        assertEquals(ClipboardReply.Error(404, "剪贴板是空的"), parseClipboardReply(404, """{"error":"剪贴板是空的"}"""))
        assertEquals(ClipboardReply.Error(400, "只能接收文件，不能接收文件夹"), parseClipboardReply(400, """{"error":"只能接收文件，不能接收文件夹"}"""))
        assertEquals(ClipboardReply.Error(500, null), parseClipboardReply(500, "<html>oops</html>"))
        assertEquals(ClipboardReply.Error(502, null), parseClipboardReply(502, ""))
    }

    @Test fun clipboardUnknownOrBrokenBodiesAreErrors() {
        assertEquals(ClipboardReply.Error(200, null), parseClipboardReply(200, """{"type":"image"}"""))
        assertEquals(ClipboardReply.Error(200, null), parseClipboardReply(200, """{"type":"files","files":[]}"""))
        assertEquals(ClipboardReply.Error(200, null), parseClipboardReply(200, """{"type":"text"}"""))
        assertEquals(ClipboardReply.Error(200, null), parseClipboardReply(200, "not json"))
    }

    // ───────────── 出错信息 ─────────────

    @Test fun serverErrorExtraction() {
        assertEquals("密钥不对", serverError("""{"error":"密钥不对"}"""))
        assertNull(serverError("""{"error":""}"""))
        assertNull(serverError("""{"ok":true}"""))
        assertNull(serverError("nope"))
        assertNull(serverError(null))
    }

    @Test fun errorChoice() {
        fun pick(status: Int, server: String?) = chooseError(status, server, "UNREACHABLE", "WRONGKEY", "OTHER")
        assertEquals("电脑说的", pick(500, "电脑说的"))
        assertEquals("电脑说的", pick(401, "电脑说的"))
        assertEquals("UNREACHABLE", pick(0, null))
        assertEquals("UNREACHABLE", pick(0, "  "))
        assertEquals("WRONGKEY", pick(401, null))
        assertEquals("OTHER", pick(500, null))
        assertEquals("OTHER", pick(404, ""))
    }

    // ───────────── 下载文件名 ─────────────

    @Test fun dispositionNames() {
        assertEquals("照片.jpg", parseDispositionName("attachment; filename*=UTF-8''%E7%85%A7%E7%89%87.jpg"))
        assertEquals("a b.png", parseDispositionName("attachment; filename*=utf-8''a%20b.png"))
        assertEquals("plain.zip", parseDispositionName("attachment; filename=\"plain.zip\""))
        // filename* 优先于 filename
        assertEquals("好.txt", parseDispositionName("attachment; filename=\"__.txt\"; filename*=UTF-8''%E5%A5%BD.txt"))
        assertNull(parseDispositionName("attachment"))
        assertNull(parseDispositionName(null))
    }

    @Test fun percentDecodeRoundTrip() {
        for (s in listOf("照片 1.jpg", "a%b;c='d'.txt", "😀.png", "plain")) {
            assertEquals(s, percentDecodeUtf8(percentEncodeUtf8(s)))
        }
        // 不合法的 % 原样留着
        assertEquals("100%", percentDecodeUtf8("100%"))
        assertEquals("%zz", percentDecodeUtf8("%zz"))
    }

    @Test fun localNames() {
        assertEquals("a.txt", safeLocalName("../../etc/a.txt"))
        assertEquals("b.txt", safeLocalName("C:\\x\\b.txt"))
        assertEquals("file", safeLocalName("  "))
        assertEquals("file", safeLocalName("dir/"))
        assertEquals("ab", safeLocalName("a\u0000b"))
        assertEquals("报表txt.apk", safeLocalName("报表\u202Etxt.apk"))
        assertEquals("abc.pdf", safeLocalName("a\u200Fb\u2066c\u2069\u061C.pdf"))
        assertEquals("emoji\u200D照片.jpg", safeLocalName("emoji\u200D照片.jpg"))
    }

    @Test fun imagesGoToPictures() {
        assertTrue(isImage("image/png", "x"))
        assertTrue(isImage("application/octet-stream", "IMG.HEIC"))
        assertTrue(isImage(null, "a.jpg"))
        assertTrue(!isImage("application/pdf", "a.pdf"))
        assertTrue(!isImage(null, "noext"))
        assertTrue(!isImage("application/octet-stream", "photo.jpg.txt"))
    }
}
