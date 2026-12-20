//! 宿主接口 helper.fetch：由本软件代发网络请求，插件网页因此没有跨域限制（DeepL 等服务不许网页直接调）。
//! 做法同 Pot（请求由 Rust 发，不走网页的 fetch）。Windows 上用系统自带的 WinHTTP，不加新库；
//! 代理跟随系统设置（WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY，Windows 8.1 起），开着 Clash 之类的系统代理也能用。
//! 整个程序共用一个 WinHTTP 会话（第一次请求时开）：WinHTTP 按会话留着连接，同一家服务的下一次请求接着用，
//! 省掉重新连接、重新握手的时间（.NET 的 WinHttpHandler 也是一个会话用到底）；请求没成就丢掉会话、下次重开。
//! 留着的只有一个会话句柄和暂时没关的连接，没有线程、没有定时器。
//! 请求、回应的内容都按字节收发（网页那边用 base64 传过来），文字怎么解码（按 charset）交给网页的 TextDecoder，见 src/bridge.js。
//! helper.fetchStream（给大模型逐字出译文用）走同一条路，只是回应到一段就交一段（send_parts），不等收完。

use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use std::collections::BTreeMap;

const TIMEOUT_DEFAULT: u32 = 15_000;
const TIMEOUT_MIN: u32 = 1_000;
const TIMEOUT_MAX: u32 = 120_000;
/// 回应最多收这么多，超过就停下报错（免得插件一不小心把大文件读进内存）
#[cfg_attr(not(windows), allow(dead_code))]
const MAX_BODY: usize = 20 * 1024 * 1024;

#[derive(Debug)]
#[cfg_attr(not(windows), allow(dead_code))]
pub struct Request {
    pub url: String,
    pub method: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// 毫秒；解析域名、连接、发送、等回应每一步各自的上限
    pub timeout: u32,
}

#[derive(Debug)]
pub struct Response {
    pub status: u16,
    /// 名字一律小写；同名的几行用「, 」连起来
    pub headers: BTreeMap<String, String>,
    pub body: Vec<u8>,
}

impl Response {
    /// 交给网页：{ status, headers, body: base64 }
    pub fn to_json(&self) -> Value {
        json!({ "status": self.status, "headers": self.headers, "body": STANDARD.encode(&self.body) })
    }
}

/// 回应到一部分交一部分：先是开头（状态码和响应头），然后内容一段一段来
#[derive(Debug)]
#[cfg_attr(not(windows), allow(dead_code))]
pub enum Part<'a> {
    Head(u16, BTreeMap<String, String>),
    Data(&'a [u8]),
}

impl Part<'_> {
    /// 流式时交给网页：开头是 { status, headers }，内容每段是一个 base64 字符串
    pub fn to_json(&self) -> Value {
        match self {
            Part::Head(status, headers) => json!({ "status": status, "headers": headers }),
            Part::Data(bytes) => Value::String(STANDARD.encode(bytes)),
        }
    }
}

/// 读插件传来的参数：{ url, method, headers, body（文字）或 bodyBase64（二进制，bridge.js 转的）, timeout }。
/// 插件权限全部放开（只导入可信插件），这里只做类型转换，方法名、请求头的内容交给 WinHTTP
pub fn parse(args: &Value) -> Result<Request, String> {
    let url = args.get("url").and_then(Value::as_str).unwrap_or_default().to_string();
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err(crate::tr!("fetch 只接受 http:// 或 https:// 开头的网址", "fetch only accepts http:// or https:// URLs"));
    }
    let method = match args.get("method") {
        None | Some(Value::Null) => "GET".to_string(),
        Some(Value::String(m)) => m.to_ascii_uppercase(),
        Some(_) => return Err(crate::tr!("method 必须是字符串", "method must be a string")),
    };
    let mut headers = Vec::new();
    match args.get("headers") {
        None | Some(Value::Null) => {}
        Some(Value::Object(map)) => {
            for (k, v) in map {
                let Some(v) = v.as_str() else {
                    return Err(crate::tr!("请求头 {k} 的值必须是字符串", "Header {k} must be a string"));
                };
                headers.push((k.clone(), v.to_string()));
            }
        }
        Some(_) => return Err(crate::tr!("headers 须为 {{ 名称: 值 }} 格式", "headers must be {{ name: value }}")),
    }
    let body = match (args.get("body"), args.get("bodyBase64")) {
        (_, Some(Value::String(b))) => STANDARD.decode(b).map_err(|e| crate::tr!("bodyBase64 不是有效的 base64：{e}", "bodyBase64 is not valid base64: {e}"))?,
        (None | Some(Value::Null), _) => Vec::new(),
        (Some(Value::String(s)), _) => s.clone().into_bytes(),
        _ => return Err(crate::tr!("body 必须是字符串、ArrayBuffer 或 Uint8Array（JSON 请先 JSON.stringify）", "body must be a string, ArrayBuffer or Uint8Array (JSON.stringify objects first)")),
    };
    let timeout = match args.get("timeout") {
        None | Some(Value::Null) => TIMEOUT_DEFAULT,
        Some(v) => {
            let ms = v.as_f64().ok_or_else(|| crate::tr!("timeout 必须是数字（毫秒）", "timeout must be a number (milliseconds)"))?;
            (ms as u32).clamp(TIMEOUT_MIN, TIMEOUT_MAX)
        }
    };
    Ok(Request { url, method, headers, body, timeout })
}

/// 日志只记主机名（网址的路径和参数里可能带着要翻译的文字、密钥）
pub fn host_of(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    authority.rsplit_once('@').map_or(authority, |(_, h)| h)
}

/// WinHTTP 给的原始响应头（第一行是状态行，之后一行一个「名字: 值」）→ { 小写名字: 值 }
#[cfg_attr(not(windows), allow(dead_code))]
fn parse_headers(raw: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::<String, String>::new();
    for line in raw.split("\r\n").skip(1) {
        let Some((name, value)) = line.split_once(':') else { continue };
        let (name, value) = (name.trim().to_ascii_lowercase(), value.trim());
        if name.is_empty() {
            continue;
        }
        map.entry(name)
            .and_modify(|v| {
                v.push_str(", ");
                v.push_str(value);
            })
            .or_insert_with(|| value.to_string());
    }
    map
}

/// 会一直等到回应读完，调用方要放在后台线程里
pub fn send(req: &Request) -> Result<Response, String> {
    let mut resp = Response { status: 0, headers: BTreeMap::new(), body: Vec::new() };
    send_parts(req, false, &mut |part| match part {
        Part::Head(status, headers) => (resp.status, resp.headers) = (status, headers),
        Part::Data(bytes) => resp.body.extend_from_slice(bytes),
    })?;
    Ok(resp)
}

/// 发请求，回应到一部分就交给 sink 一部分；同样一直等到读完才返回。
/// stream = 内容来多少交多少（逐字显示用）；false = 尽量攒满一个缓冲区再交（整段下载最快）
pub fn send_parts(req: &Request, stream: bool, sink: &mut dyn FnMut(Part)) -> Result<(), String> {
    #[cfg(windows)]
    return win::send(req, stream, sink);
    #[cfg(not(windows))]
    {
        let _ = (req, stream, sink);
        Err(crate::tr!("fetch 仅支持 Windows", "fetch only works on Windows"))
    }
}

#[cfg(windows)]
mod win {
    use super::{parse_headers, Part, Request, MAX_BODY};
    use std::ffi::c_void;
    use std::sync::{Arc, Mutex};
    use windows::core::{w, HSTRING, PCWSTR, PWSTR};
    use windows::Win32::Networking::WinHttp::*;
    use windows::Win32::System::Diagnostics::Debug::{
        FormatMessageW, FORMAT_MESSAGE_FROM_HMODULE, FORMAT_MESSAGE_FROM_SYSTEM, FORMAT_MESSAGE_IGNORE_INSERTS,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;

    /// WinHTTP 句柄，离开作用域就关
    struct Handle(*mut c_void);

    impl Drop for Handle {
        fn drop(&mut self) {
            if !self.0.is_null() {
                let _ = unsafe { WinHttpCloseHandle(self.0) };
            }
        }
    }

    /// 会话句柄要放进全局、给发请求的各个线程一起用：WinHTTP 的句柄可以多个线程同时用（微软文档 WinHttpOpen）
    unsafe impl Send for Handle {}
    unsafe impl Sync for Handle {}

    /// 共用的会话。正在发的请求各拿着一份引用，所以 forget 换掉它时，还在用旧会话的请求不受影响，用完旧会话才关
    static SESSION: Mutex<Option<Arc<Handle>>> = Mutex::new(None);

    fn session() -> Result<Arc<Handle>, String> {
        let mut slot = SESSION.lock().unwrap();
        if let Some(s) = slot.as_ref() {
            return Ok(s.clone());
        }
        let s = Arc::new(open(
            unsafe {
                WinHttpOpen(w!("Pluckr"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0)
            },
            "打开会话",
        )?);
        *slot = Some(s.clone());
        Ok(s)
    }

    /// 这次请求没成（连不上、超时、中途断了）：丢掉共用的会话，下一次请求重新开。
    /// 留着的连接可能已经坏了，系统代理也可能刚换过（开关 Clash 之类），重开一个最干净；代价只是下一次要重新连接
    fn forget(used: &Arc<Handle>) {
        let mut slot = SESSION.lock().unwrap();
        if slot.as_ref().is_some_and(|s| Arc::ptr_eq(s, used)) {
            *slot = None;
        }
    }

    fn open(h: *mut c_void, step: &str) -> Result<Handle, String> {
        if h.is_null() {
            Err(explain(&windows::core::Error::from_thread(), step))
        } else {
            Ok(Handle(h))
        }
    }

    /// 错误说明向系统要：WinHTTP 的错误码（12xxx）的说明在 winhttp.dll 里，系统通用的错误码在系统里；
    /// 用的是系统语言（中文 Windows 上就是中文）
    fn explain(e: &windows::core::Error, step: &str) -> String {
        let code = (e.code().0 as u32) & 0xFFFF;
        let mut buf = [0u16; 512];
        let n = unsafe {
            let module = GetModuleHandleW(w!("winhttp.dll")).ok();
            FormatMessageW(
                FORMAT_MESSAGE_FROM_HMODULE | FORMAT_MESSAGE_FROM_SYSTEM | FORMAT_MESSAGE_IGNORE_INSERTS,
                module.map(|m| m.0 as *const c_void),
                code,
                0,
                PWSTR(buf.as_mut_ptr()),
                buf.len() as u32,
                None,
            )
        };
        let text = String::from_utf16_lossy(&buf[..n as usize]);
        crate::log!(Warn, "网络请求失败：{step}，错误码 {code}");
        crate::tr!("网络请求失败（{code}）：{}", "Network request failed ({code}): {}", text.trim())
    }

    pub fn send(req: &Request, stream: bool, sink: &mut dyn FnMut(Part)) -> Result<(), String> {
        let session = session()?;
        let r = exchange(&session, req, stream, sink);
        if r.is_err() {
            forget(&session);
        }
        r
    }

    fn exchange(session: &Handle, req: &Request, stream: bool, sink: &mut dyn FnMut(Part)) -> Result<(), String> {
        let url: Vec<u16> = req.url.encode_utf16().collect();
        // 指针留空、长度非零：WinHttpCrackUrl 把各部分指回 url 里的位置
        let mut parts = URL_COMPONENTS {
            dwStructSize: size_of::<URL_COMPONENTS>() as u32,
            dwSchemeLength: u32::MAX,
            dwHostNameLength: u32::MAX,
            dwUrlPathLength: u32::MAX,
            dwExtraInfoLength: u32::MAX,
            ..Default::default()
        };
        unsafe { WinHttpCrackUrl(&url, 0, &mut parts) }.map_err(|e| explain(&e, "解析网址"))?;
        let slice = |p: windows::core::PWSTR, len: u32| unsafe { std::slice::from_raw_parts(p.0, len as usize) };
        let host = String::from_utf16_lossy(slice(parts.lpszHostName, parts.dwHostNameLength));
        // 路径和 ? 后面的参数在 url 里是连着的
        let path = String::from_utf16_lossy(slice(
            parts.lpszUrlPath,
            parts.dwUrlPathLength + parts.dwExtraInfoLength,
        ));
        let path = if path.is_empty() { "/".to_string() } else { path };

        let connect = open(
            unsafe { WinHttpConnect(session.0, &HSTRING::from(host), parts.nPort, 0) },
            "连接",
        )?;
        let secure = if parts.nScheme == WINHTTP_INTERNET_SCHEME_HTTPS {
            WINHTTP_FLAG_SECURE
        } else {
            WINHTTP_OPEN_REQUEST_FLAGS(0)
        };
        let request = open(
            unsafe {
                WinHttpOpenRequest(
                    connect.0,
                    &HSTRING::from(req.method.as_str()),
                    &HSTRING::from(path),
                    PCWSTR::null(),
                    PCWSTR::null(),
                    std::ptr::null(),
                    secure,
                )
            },
            "建立请求",
        )?;
        // 超时设在这一次请求上（会话是共用的，各个请求的超时不一样）
        let t = req.timeout as i32;
        unsafe { WinHttpSetTimeouts(request.0, t, t, t, t) }.map_err(|e| explain(&e, "设置超时"))?;

        let headers: String = req.headers.iter().map(|(k, v)| format!("{k}: {v}\r\n")).collect();
        let headers: Vec<u16> = headers.encode_utf16().collect();
        let body = req.body.as_slice();
        unsafe {
            WinHttpSendRequest(
                request.0,
                (!headers.is_empty()).then_some(headers.as_slice()),
                (!body.is_empty()).then_some(body.as_ptr() as *const c_void),
                body.len() as u32,
                body.len() as u32,
                0,
            )
        }
        .map_err(|e| explain(&e, "发送"))?;
        unsafe { WinHttpReceiveResponse(request.0, std::ptr::null_mut()) }.map_err(|e| explain(&e, "等回应"))?;

        let mut status: u32 = 0;
        let mut len = size_of::<u32>() as u32;
        unsafe {
            WinHttpQueryHeaders(
                request.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some(&mut status as *mut u32 as *mut c_void),
                &mut len,
                std::ptr::null_mut(),
            )
        }
        .map_err(|e| explain(&e, "读状态码"))?;

        // 响应头：先问要多大（这一次必然报「缓冲区不够」），再读
        let mut size = 0u32;
        let _ = unsafe {
            WinHttpQueryHeaders(
                request.0,
                WINHTTP_QUERY_RAW_HEADERS_CRLF,
                PCWSTR::null(),
                None,
                &mut size,
                std::ptr::null_mut(),
            )
        };
        let mut raw = vec![0u16; size as usize / 2 + 1];
        unsafe {
            WinHttpQueryHeaders(
                request.0,
                WINHTTP_QUERY_RAW_HEADERS_CRLF,
                PCWSTR::null(),
                Some(raw.as_mut_ptr() as *mut c_void),
                &mut size,
                std::ptr::null_mut(),
            )
        }
        .map_err(|e| explain(&e, "读响应头"))?;
        sink(Part::Head(status as u16, parse_headers(&String::from_utf16_lossy(&raw[..size as usize / 2]))));

        let mut total = 0usize;
        let mut buf = vec![0u8; 16 * 1024];
        loop {
            // WinHttpReadData 会尽量把缓冲区填满才返回（微软文档）。流式要「来多少交多少」：先问现在到了多少（没到就等到有为止），
            // 只读那么多。问到 0 不一定是收完了，仍以读到 0 字节为准
            let mut want = buf.len() as u32;
            if stream {
                let mut available = 0u32;
                unsafe { WinHttpQueryDataAvailable(request.0, &mut available) }.map_err(|e| explain(&e, "读回应"))?;
                if available > 0 {
                    want = want.min(available);
                }
            }
            let mut read = 0u32;
            unsafe { WinHttpReadData(request.0, buf.as_mut_ptr() as *mut c_void, want, &mut read) }
                .map_err(|e| explain(&e, "读回应"))?;
            if read == 0 {
                break;
            }
            total += read as usize;
            if total > MAX_BODY {
                return Err(crate::tr!("响应超过 {} MB，已中止接收", "Response is larger than {} MB", MAX_BODY / 1024 / 1024));
            }
            sink(Part::Data(&buf[..read as usize]));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parse_defaults_and_full() {
        let r = parse(&json!({ "url": "https://api.example.com/v2?x=1" })).unwrap();
        assert_eq!((r.method.as_str(), r.body.as_slice(), r.timeout), ("GET", &b""[..], TIMEOUT_DEFAULT));
        assert!(r.headers.is_empty());

        let r = parse(&json!({
            "url": "http://127.0.0.1:8080/a", "method": "post",
            "headers": { "Content-Type": "application/json" }, "body": "{}", "timeout": 3000
        }))
        .unwrap();
        assert_eq!(r.method, "POST");
        assert_eq!(r.headers, vec![("Content-Type".to_string(), "application/json".to_string())]);
        assert_eq!((r.body.as_slice(), r.timeout), (&b"{}"[..], 3000));

        // 二进制内容：bridge.js 转成 bodyBase64
        let r = parse(&json!({ "url": "https://a", "method": "PUT", "bodyBase64": "AP8=" })).unwrap();
        assert_eq!(r.body, vec![0u8, 255]);
    }

    #[test]
    fn parse_rejects_bad_input() {
        // 干扰数据：只差一点的网址
        for url in ["file:///c:/x", "ftp://a", "HTTPS://a", "//a", ""] {
            assert!(parse(&json!({ "url": url })).is_err(), "{url}");
        }
        assert!(parse(&json!({ "url": "https://a", "method": 1 })).is_err());
        assert!(parse(&json!({ "url": "https://a", "headers": { "X": 1 } })).is_err());
        assert!(parse(&json!({ "url": "https://a", "headers": ["X"] })).is_err());
        assert!(parse(&json!({ "url": "https://a", "body": { "a": 1 } })).is_err());
        assert!(parse(&json!({ "url": "https://a", "timeout": "5" })).is_err());
        assert!(parse(&json!({ "url": "https://a", "bodyBase64": "不是base64" })).is_err());
    }

    #[test]
    fn headers_lowercased_and_repeats_joined() {
        let raw = "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=GBK\r\nSet-Cookie: a=1\r\nset-cookie: b=2\r\nX-Empty:\r\n\r\n";
        let h = parse_headers(raw);
        assert_eq!(h["content-type"], "text/html; charset=GBK");
        assert_eq!(h["set-cookie"], "a=1, b=2");
        assert_eq!(h["x-empty"], "");
        // 干扰数据：状态行里也有冒号样的东西时不能当成响应头
        assert_eq!(parse_headers("HTTP/1.1 200 OK: yes\r\nA: 1\r\n").len(), 1);
    }

    #[test]
    fn response_goes_to_page_as_base64() {
        let r = Response { status: 200, headers: BTreeMap::new(), body: vec![0, 255, b'a'] };
        assert_eq!(r.to_json(), json!({ "status": 200, "headers": {}, "body": "AP9h" }));
    }

    #[test]
    fn stream_parts_go_to_page_as_head_then_base64_strings() {
        let head = Part::Head(200, BTreeMap::from([("content-type".to_string(), "text/event-stream".to_string())]));
        assert_eq!(head.to_json(), json!({ "status": 200, "headers": { "content-type": "text/event-stream" } }));
        // 干扰数据：内容不是合法的 UTF-8（一个汉字的前两个字节）也原样交过去，拼字的事在网页那边
        assert_eq!(Part::Data(&[0xE4, 0xBD]).to_json(), json!("5L0="));
    }

    #[test]
    fn timeout_is_clamped() {
        let t = |ms: f64| parse(&json!({ "url": "https://a", "timeout": ms })).unwrap().timeout;
        assert_eq!((t(10.0), t(5000.0), t(1e9)), (TIMEOUT_MIN, 5000, TIMEOUT_MAX));
    }

    #[test]
    fn host_for_log_drops_path_query_and_userinfo() {
        assert_eq!(host_of("https://api.deepl.com/v2/translate?text=secret"), "api.deepl.com");
        assert_eq!(host_of("http://user:key@127.0.0.1:8080?q=1"), "127.0.0.1:8080");
        assert_eq!(host_of("https://a.com#frag"), "a.com");
    }
}
