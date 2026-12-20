// 翻译服务签名要用的摘要：HMAC 用浏览器自带的 WebCrypto（crypto.subtle，Node 测试里也有）；
// WebCrypto 没有 MD5（百度要），下面照 RFC 1321 写一段。浏览器和 Node 测试共用，不碰 window。

const utf8 = (s) => new TextEncoder().encode(s);
const hex = (buf) => [...new Uint8Array(buf)].map((b) => b.toString(16).padStart(2, "0")).join("");

/** HMAC：key 是文字或上一步的结果（ArrayBuffer），返回 ArrayBuffer；hash 是 "SHA-256" / "SHA-1" */
export async function hmac(key, text, hash = "SHA-256") {
  const k = await crypto.subtle.importKey("raw", typeof key === "string" ? utf8(key) : key, { name: "HMAC", hash }, false, [
    "sign",
  ]);
  return crypto.subtle.sign("HMAC", k, utf8(text));
}
export const hmacBase64 = async (key, text, hash) => btoa(String.fromCharCode(...new Uint8Array(await hmac(key, text, hash))));

// ───── MD5（RFC 1321）─────
// 每步左移位数；常数表 K[i] = floor(|sin(i + 1)| × 2^32)
const S = [7, 12, 17, 22, 5, 9, 14, 20, 4, 11, 16, 23, 6, 10, 15, 21];
const K = Array.from({ length: 64 }, (_, i) => Math.floor(Math.abs(Math.sin(i + 1)) * 2 ** 32) >>> 0);

/** 文字按 UTF-8 算 MD5，返回 32 位小写十六进制 */
export function md5(text) {
  const bytes = utf8(text);
  const n = bytes.length;
  // 补位：先补一个 0x80，再补 0 到「长度 ≡ 56 (mod 64)」，最后 8 字节是原长度（位数，小端）
  const total = (((n + 8) >> 6) + 1) * 64;
  const buf = new Uint8Array(total);
  buf.set(bytes);
  buf[n] = 0x80;
  const view = new DataView(buf.buffer);
  view.setUint32(total - 8, (n * 8) >>> 0, true);
  view.setUint32(total - 4, Math.floor(n / 0x20000000), true);

  let a0 = 0x67452301, b0 = 0xefcdab89, c0 = 0x98badcfe, d0 = 0x10325476;
  const M = new Uint32Array(16);
  for (let off = 0; off < total; off += 64) {
    for (let j = 0; j < 16; j++) M[j] = view.getUint32(off + j * 4, true);
    let a = a0, b = b0, c = c0, d = d0;
    for (let i = 0; i < 64; i++) {
      let f, g;
      if (i < 16) [f, g] = [(b & c) | (~b & d), i];
      else if (i < 32) [f, g] = [(d & b) | (~d & c), (5 * i + 1) % 16];
      else if (i < 48) [f, g] = [b ^ c ^ d, (3 * i + 5) % 16];
      else [f, g] = [c ^ (b | ~d), (7 * i) % 16];
      const s = S[(i >> 4) * 4 + (i % 4)];
      const x = (a + f + K[i] + M[g]) >>> 0;
      [a, d, c] = [d, c, b];
      b = (b + ((x << s) | (x >>> (32 - s)))) >>> 0;
    }
    a0 = (a0 + a) >>> 0;
    b0 = (b0 + b) >>> 0;
    c0 = (c0 + c) >>> 0;
    d0 = (d0 + d) >>> 0;
  }
  const out = new DataView(new ArrayBuffer(16));
  [a0, b0, c0, d0].forEach((v, i) => out.setUint32(i * 4, v, true));
  return hex(out.buffer);
}
