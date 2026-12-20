package io.github.dreamhoa.pluckr.phone

// 和电脑端（src-tauri/src/phone.rs）约定的那些格式：地址怎么解析、multipart 头尾怎么写、/clipboard 的回应怎么读、出错说哪一句。
// 这里全是纯 Kotlin（不碰安卓框架），JVM 单元测试直接测。

import org.json.JSONObject
import java.util.UUID

const val DEFAULT_PORT = 53320

data class Address(val host: String, val port: Int) {
    val text: String get() = "$host:$port"
}

private val HOST_RE = Regex("^[A-Za-z0-9]([A-Za-z0-9.-]*[A-Za-z0-9])?$")

/**
 * 用户填的电脑地址：`host:port`；缺端口用 53320；可以带 `http://`（或 https://）前缀和后面的路径。
 * 不合格（空的、主机名里有怪字符、端口不在 1–65535、IPv6）返回 null。
 */
fun parseAddress(input: String): Address? {
    var s = input.trim()
    for (scheme in listOf("http://", "https://")) {
        if (s.startsWith(scheme, ignoreCase = true)) s = s.substring(scheme.length)
    }
    s = s.takeWhile { it != '/' && it != '?' && it != '#' }
    if (s.isEmpty()) return null
    val colon = s.lastIndexOf(':')
    val host = if (colon < 0) s else s.substring(0, colon)
    val port = if (colon < 0) DEFAULT_PORT else s.substring(colon + 1).toIntOrNull() ?: return null
    if (!HOST_RE.matches(host) || port !in 1..65535) return null
    return Address(host, port)
}

// ───────────── multipart 请求体 ─────────────

fun newBoundary(): String = "----Pluckr" + UUID.randomUUID().toString().replace("-", "")

/** RFC 5987：字母数字和 !#$&+-.^_`|~ 原样，其余按 UTF-8 字节写成 %XX（空格是 %20，不是 +） */
fun percentEncodeUtf8(s: String): String {
    val sb = StringBuilder()
    for (b in s.toByteArray(Charsets.UTF_8)) {
        val c = b.toInt() and 0xFF
        val keep = c < 0x80 && (c.toChar().isLetterOrDigit() || "!#$&+-.^_`|~".indexOf(c.toChar()) >= 0)
        if (keep) sb.append(c.toChar()) else sb.append('%').append("%02X".format(c))
    }
    return sb.toString()
}

/** 给不认 filename* 的旧服务端看的名字：非 ASCII、引号、反斜杠、控制字符都换成 _ */
fun asciiFallbackName(name: String): String =
    name.map { if (it.code in 0x20..0x7E && it != '"' && it != '\\') it else '_' }.joinToString("")

/** multipart 请求体开头：边界行 + `file` 字段的头 + 空行。文件内容紧跟在后面 */
fun multipartHead(boundary: String, filename: String, contentType: String): ByteArray =
    ("--$boundary\r\n" +
        "Content-Disposition: form-data; name=\"file\"; filename=\"${asciiFallbackName(filename)}\"; filename*=UTF-8''${percentEncodeUtf8(filename)}\r\n" +
        "Content-Type: $contentType\r\n\r\n").toByteArray(Charsets.UTF_8)

/** multipart 请求体结尾：文件内容后的换行 + 结束边界 */
fun multipartTail(boundary: String): ByteArray = "\r\n--$boundary--\r\n".toByteArray(Charsets.UTF_8)

fun multipartContentType(boundary: String) = "multipart/form-data; boundary=$boundary"

// ───────────── 回应 ─────────────

data class RemoteFile(val name: String, val size: Long)

sealed interface ClipboardReply {
    data class Text(val text: String) : ClipboardReply
    data class Files(val files: List<RemoteFile>) : ClipboardReply
    /** message 是电脑端给的那一句（已翻译）；电脑端没给（或格式不认识）是 null */
    data class Error(val status: Int, val message: String?) : ClipboardReply
}

/** 电脑端出错时回的 `{"error":"…"}` 里那一句；不是这种格式、没有或空的返回 null */
fun serverError(body: String?): String? {
    if (body.isNullOrBlank()) return null
    return try {
        JSONObject(body).optString("error", "").ifBlank { null }
    } catch (_: Exception) {
        null
    }
}

/** 读 GET /clipboard 的回应：200 + type=text / files；其它状态码（404 空、400 只有文件夹…）一律当出错 */
fun parseClipboardReply(status: Int, body: String): ClipboardReply {
    if (status != 200) return ClipboardReply.Error(status, serverError(body))
    return try {
        val json = JSONObject(body)
        when (json.optString("type")) {
            "text" -> ClipboardReply.Text(json.getString("text"))
            "files" -> {
                val arr = json.getJSONArray("files")
                val files = (0 until arr.length()).map {
                    val f = arr.getJSONObject(it)
                    RemoteFile(f.getString("name"), f.optLong("size", -1))
                }
                if (files.isEmpty()) ClipboardReply.Error(status, null) else ClipboardReply.Files(files)
            }
            else -> ClipboardReply.Error(status, null)
        }
    } catch (_: Exception) {
        ClipboardReply.Error(status, null)
    }
}

/**
 * 给用户看的出错的一句：电脑端给了就用它；没给时，status 0（连不上、超时）说连不上，401 说密钥不对，其余说通用的。
 * 文案由调用方传（要跟着手机语言走）。
 */
fun chooseError(status: Int, serverMessage: String?, unreachable: String, wrongKey: String, other: String): String = when {
    !serverMessage.isNullOrBlank() -> serverMessage
    status == 0 -> unreachable
    status == 401 -> wrongKey
    else -> other
}

// ───────────── 下载文件名、类型 ─────────────

/** 从 `Content-Disposition: attachment; filename*=UTF-8''%E7%…` 取文件名；也认 `filename="…"`。没有返回 null */
fun parseDispositionName(header: String?): String? {
    if (header == null) return null
    var plain: String? = null
    for (part in header.split(';').drop(1)) {
        val (k, v) = part.split('=', limit = 2).let { if (it.size == 2) it[0].trim().lowercase() to it[1].trim() else continue }
        when (k) {
            "filename*" -> {
                val rest = v.substringAfter('\'', "")
                val encoded = rest.substringAfter('\'', "")
                if (v.substringBefore('\'').equals("utf-8", ignoreCase = true) && encoded.isNotEmpty()) return percentDecodeUtf8(encoded)
            }
            "filename" -> plain = v.removeSurrounding("\"")
        }
    }
    return plain?.ifEmpty { null }
}

fun percentDecodeUtf8(s: String): String {
    val out = java.io.ByteArrayOutputStream()
    var i = 0
    while (i < s.length) {
        if (s[i] == '%' && i + 2 < s.length) {
            val v = s.substring(i + 1, i + 3).toIntOrNull(16)
            if (v != null && s[i + 1] != '+' && s[i + 1] != '-') {
                out.write(v)
                i += 3
                continue
            }
        }
        val cp = s.codePointAt(i)
        out.write(String(Character.toChars(cp)).toByteArray(Charsets.UTF_8))
        i += Character.charCount(cp)
    }
    return out.toString(Charsets.UTF_8.name())
}

/** 文字方向控制符（U+202E 等）：能把「报表\u202Etxt.apk」显示成「报表kpa.txt」，伪装扩展名（同电脑端 phone.rs 的 sanitize_name） */
private fun isBidiControl(c: Char) = c == '\u061C' || c == '\u200E' || c == '\u200F' || c in '\u202A'..'\u202E' || c in '\u2066'..'\u2069'

/** 存到手机上的文件名：去掉路径分隔符、控制字符和文字方向控制符；空了用 file */
fun safeLocalName(name: String): String {
    val cleaned = name.substringAfterLast('/').substringAfterLast('\\').filter { !it.isISOControl() && !isBidiControl(it) }.trim()
    return cleaned.ifEmpty { "file" }
}

private val IMAGE_EXT = setOf("jpg", "jpeg", "png", "gif", "webp", "bmp", "heic", "heif", "avif")

/** 图片放「图片」库，其余放「下载」：看 Content-Type，不认识（octet-stream）再看扩展名 */
fun isImage(mime: String?, name: String): Boolean =
    mime?.startsWith("image/", ignoreCase = true) == true || name.substringAfterLast('.', "").lowercase() in IMAGE_EXT
