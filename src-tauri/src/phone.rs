//! 手机互传（电脑端）：开着插件「手机互传」时，电脑在局域网里开一个很小的 HTTP 服务，手机（安卓 App、iPhone 快捷指令）
//! 用密钥连上来，把文字、文件发到电脑，或把电脑剪贴板里的内容取走。路由全在 Shared::route，协议的细节写在各路由的注释里。
//!
//! - HTTP 自己解析（标准库的 TcpListener，每个连接一个短命线程，回应后关连接）：只有几条路由，不值得加 HTTP 库；
//!   请求行加头最多 16 KB，读头 10 秒、读体每次 30 秒超时。
//! - 除 GET /app（下载安卓 App）外都要 `Authorization: Bearer <密钥>`，恒定时间比较；密钥不对时在读请求体之前就回 401，剪贴板、文件夹一点不动。
//! - 收文件：multipart/form-data，边读边找边界边写进 `<名>.part`，找到结束边界才改名；断开、边界不完整就删掉 .part。
//! - 读剪贴板、写剪贴板、弹通知、宣告电脑名这些碰系统的事交给 `Host`：Windows 上是 AppHost，单元测试里是 fake::Fake，
//!   所以服务逻辑在开发机（Linux）上就能用真的 TcpListener 测。
//! - 日志只记事件、类型、长度、文件名，不记文字内容和密钥（log.rs 开头的规矩）。

pub use crate::clipboard::Clip;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub const PLUGIN: &str = "phone-transfer";
const NAME: &str = "name";
const PORT: &str = "port";
/// 密钥的设置项名（lib.rs 自动生成密钥后写回设置用）
pub const KEY: &str = "key";
const SAVE_DIR: &str = "saveDir";

const DEFAULT_PORT: u16 = 53320;
/// 设备名没填、电脑名又不能直接当主机名（含中文等）时用这个
const FALLBACK_NAME: &str = "pluckr";
const KEY_LEN: usize = 8;
/// 请求行加头的上限
const HEAD_MAX: usize = 16 * 1024;
const HEAD_TIMEOUT: Duration = Duration::from_secs(10);
const BODY_TIMEOUT: Duration = Duration::from_secs(30);
/// 文字（JSON 体）最大 10 MB
const TEXT_MAX: u64 = 10 * 1024 * 1024;
/// 读写文件的缓冲
const CHUNK: usize = 64 * 1024;
/// 通知里显示文字的前几个字
const PREVIEW_CHARS: usize = 40;
const NAME_MAX_CHARS: usize = 200;
/// 同时最多几个连接：再多的直接断开。线程是先接下来再等请求头、核对密钥的，不设上限的话同一网络里谁都能开一堆慢连接把线程耗光
const MAX_CONNECTIONS: usize = 16;

// ───────────── 设置 ─────────────

/// 插件设置里的值。enabled = 插件没被停用：插件开关就是接收开关（不另设「接收」开关）
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Options {
    pub enabled: bool,
    pub name: String,
    pub port: u16,
    pub key: String,
    pub save_dir: String,
}

impl Options {
    /// values：plugin_settings 里这个插件的值（补过 default）；plugin_on：插件没被停用
    pub fn from_settings(plugin_on: bool, values: &BTreeMap<String, String>) -> Options {
        let get = |k: &str| values.get(k).map(|v| v.trim().to_string()).unwrap_or_default();
        let port = get(PORT).parse::<u16>().ok().filter(|p| *p >= 1024).unwrap_or(DEFAULT_PORT);
        Options { enabled: plugin_on, name: get(NAME), port, key: get(KEY), save_dir: get(SAVE_DIR) }
    }

    fn resolve(&self) -> Config {
        Config {
            name: resolve_name(&self.name),
            port: self.port,
            key: self.key.clone(),
            // 不是完整路径（空的、相对路径）用「下载」：相对路径会落到进程的当前目录，开机自启时那是 System32
            save_dir: Some(PathBuf::from(&self.save_dir)).filter(|p| p.is_absolute()).unwrap_or_else(default_save_dir),
        }
    }
}

/// 开服务时用的、已经定下来的值
#[derive(Debug, Clone, PartialEq)]
struct Config {
    name: String,
    port: u16,
    key: String,
    save_dir: PathBuf,
}

/// 能直接当主机名的：字母、数字、连字符，不以连字符开头结尾，最长 63
fn valid_host_label(s: &str) -> bool {
    !s.is_empty() && s.len() <= 63 && !s.starts_with('-') && !s.ends_with('-') && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// 设备名（也是 `<名>.local`）：填了合格的用填的；没填或不合格的用电脑名；电脑名也不合格（含中文等）用 pluckr
fn resolve_name(typed: &str) -> String {
    [typed.trim(), computer_name().trim()].into_iter().find(|n| valid_host_label(n)).unwrap_or(FALLBACK_NAME).to_string()
}

fn computer_name() -> String {
    std::env::var("COMPUTERNAME").or_else(|_| std::env::var("HOSTNAME")).unwrap_or_default()
}

/// 默认保存文件夹：当前用户的「下载」
#[cfg(windows)]
fn default_save_dir() -> PathBuf {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{FOLDERID_Downloads, SHGetKnownFolderPath, KF_FLAG_DEFAULT};
    unsafe {
        match SHGetKnownFolderPath(&FOLDERID_Downloads, KF_FLAG_DEFAULT, None) {
            Ok(p) => {
                let s = p.to_string().unwrap_or_default();
                CoTaskMemFree(Some(p.0 as _));
                PathBuf::from(s)
            }
            Err(_) => PathBuf::from(std::env::var("USERPROFILE").unwrap_or_default()).join("Downloads"),
        }
    }
}

#[cfg(not(windows))]
fn default_save_dir() -> PathBuf {
    PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("Downloads")
}

/// 8 位 [A-Za-z0-9] 的密钥，用系统的安全随机数
pub fn new_key() -> Result<String, String> {
    // 不用容易看错的 0 O o 1 l I：用户要照着电脑屏幕在手机上敲（iPhone 快捷指令）
    const ALPHABET: &[u8; 56] = b"ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnpqrstuvwxyz23456789";
    let mut key = String::new();
    while key.len() < KEY_LEN {
        let mut bytes = [0u8; 16];
        random_bytes(&mut bytes)?;
        // 224 = 56 × 4：只取这以下的字节，每个字符出现的机会一样
        for b in bytes.into_iter().filter(|b| *b < 224).take(KEY_LEN - key.len()) {
            key.push(ALPHABET[(b % 56) as usize] as char);
        }
    }
    Ok(key)
}

#[cfg(windows)]
fn random_bytes(buf: &mut [u8]) -> Result<(), String> {
    use windows::Win32::Security::Cryptography::{BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG};
    unsafe { BCryptGenRandom(None, buf, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }.ok().map_err(|e| e.to_string())
}

/// 开发机上只有测试会用到
#[cfg(not(windows))]
fn random_bytes(buf: &mut [u8]) -> Result<(), String> {
    File::open("/dev/urandom").and_then(|mut f| f.read_exact(buf)).map_err(|e| e.to_string())
}

// ───────────── 宿主（碰系统的事） ─────────────

pub trait Host: Send + Sync {
    /// 读剪贴板（文件 → 文字 → 图片，见 clipboard.rs）
    fn read_clipboard(&self) -> Clip;
    /// 本机局域网地址（见 lan.rs）；没连网是 None
    fn lan_ip(&self) -> Option<Ipv4Addr>;
    fn write_text(&self, text: &str) -> Result<(), String>;
    /// 通知：收到文字（preview 是前 40 字）、收到文件（已存好的路径）、出错
    fn notify_text(&self, preview: &str);
    fn notify_file(&self, path: &Path);
    fn notify_error(&self, message: &str);
    /// 在局域网里宣告电脑名；返回的东西被丢掉时撤销宣告。None = 没宣告成（没有地址、系统登记失败），下次地址有变化时再试
    fn announce(&self, name: &str, ip: Option<Ipv4Addr>, port: u16) -> Option<Box<dyn Send>>;
}

// ───────────── 文件名 ─────────────

/// 文字方向控制符：U+202E 这类能让「报表\u{202E}txt.exe」在资源管理器里显示成「报表exe.txt」，把 exe 伪装成别的类型
fn is_bidi_control(c: char) -> bool {
    matches!(c, '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// 清理手机给的文件名：去掉 Windows 不许的字符、控制字符和文字方向控制符，去掉首尾的空格和点，保留名（CON、NUL…）前加 `_`，空了用 file，最长 200 个字
pub fn sanitize_name(raw: &str) -> String {
    // 带路径的只取最后一段（照浏览器下载），再清不许的字符
    let raw = raw.rsplit(['/', '\\']).next().unwrap_or_default();
    let cleaned: String = raw.chars().filter(|c| !c.is_control() && !is_bidi_control(*c) && !"\\/:*?\"<>|".contains(*c)).collect();
    // Windows 只禁止结尾的点和空格；开头的点要留着（.gitignore）
    let mut name = cleaned.trim_start_matches(' ').trim_end_matches([' ', '.']).to_string();
    if name.is_empty() {
        name = "file".into();
    }
    const RESERVED: [&str; 22] = [
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7",
        "LPT8", "LPT9",
    ];
    // 保留名带扩展名也不行（CON.txt）
    let stem = name.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    if RESERVED.contains(&stem.as_str()) {
        name.insert(0, '_');
    }
    if name.chars().count() > NAME_MAX_CHARS {
        let (stem, ext) = split_ext(&name);
        let ext_len = ext.chars().count();
        name = if ext_len <= 20 {
            format!("{}{ext}", stem.chars().take(NAME_MAX_CHARS - ext_len).collect::<String>())
        } else {
            name.chars().take(NAME_MAX_CHARS).collect()
        };
        name = name.trim_end_matches([' ', '.']).to_string();
    }
    name
}

/// 名字拆成（主名，带点的扩展名）；点在最前面的不算扩展名
fn split_ext(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(i) if i > 0 => name.split_at(i),
        _ => (name, ""),
    }
}

/// 第 n 个重名：`名字 (n).扩展名`，照资源管理器
fn numbered(name: &str, n: u32) -> String {
    if n == 0 {
        return name.to_string();
    }
    let (stem, ext) = split_ext(name);
    format!("{stem} ({n}){ext}")
}

/// 正在收的 .part（引擎里一份，换设置重开服务、停用后还在传的都算）。退出软件时按这份删，不按扩展名扫文件夹：那里可能有别的软件的 .part。
/// 选名字、建 .part、改成最终名这几步也都拿着这把锁，一次只让一个上传做：「最终名不存在」和「建 .part」之间别人改了名的话，
/// 两个同名文件会互相盖掉
#[derive(Default)]
struct Parts(Mutex<PartList>);

#[derive(Default)]
struct PartList {
    /// 正在退出：.part 都删了，不再建新的，也不再改成最终名
    closed: bool,
    open: Vec<PathBuf>,
}

impl Parts {
    fn lock(&self) -> MutexGuard<'_, PartList> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn closed(&self) -> bool {
        self.lock().closed
    }

    /// 退出软件：正在改名的那个先等它改完（已经收全了），其余没收完的删掉。
    /// 收的那个线程还开着文件也删得掉：标准库打开文件时允许别人删
    fn close(&self) {
        let mut list = self.lock();
        list.closed = true;
        for part in std::mem::take(&mut list.open) {
            let r = std::fs::remove_file(&part);
            crate::log!(Info, "手机互传：退出时文件没收完，删掉已收的部分：{r:?}");
        }
    }
}

impl PartList {
    /// 退出时已经删掉了的报错，不接着往下做
    fn check(&self) -> io::Result<()> {
        if self.closed { Err(io::Error::other("Pluckr is closing")) } else { Ok(()) }
    }

    /// 没收完或存不成：删掉 .part
    fn discard(&mut self, part: &Path) {
        self.open.retain(|p| p != part);
        let _ = std::fs::remove_file(part);
    }
}

/// 在 dir 里建 `<最终名>.part`（重名就换 (1)、(2)…；最终名或它的 .part 已存在都算重名，同时来的两个同名文件也不会撞）。
/// 返回（文件，.part 路径）
fn create_part(parts: &Parts, dir: &Path, name: &str) -> io::Result<(File, PathBuf)> {
    let mut list = parts.lock();
    list.check()?;
    for n in 0..10_000 {
        let candidate = numbered(name, n);
        let target = dir.join(&candidate);
        if target.exists() {
            continue;
        }
        let part = dir.join(format!("{candidate}.part"));
        match OpenOptions::new().write(true).create_new(true).open(&part) {
            Ok(f) => {
                list.open.push(part.clone());
                return Ok((f, part));
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::other("too many files with the same name"))
}

// ───────────── multipart 流式解析 ─────────────

/// 照 RFC 7578 / 2046：`--边界` 开头的几个部分，每部分是头 + 空行 + 内容，内容后面紧跟 `\r\n--边界`，最后一个边界带 `--`。
/// 一块一块喂进来，只在内存里留头和边界长度那么多的尾巴，文件内容直接交给 sink
trait MpSink {
    /// 找到 `file` 字段了，filename 是手机给的文件名（没给就是空的）
    fn start(&mut self, filename: &str) -> io::Result<()>;
    fn data(&mut self, bytes: &[u8]) -> io::Result<()>;
}

enum MpError {
    /// 请求本身不合格（头太长等）
    Bad,
    Io(io::Error),
}

impl From<io::Error> for MpError {
    fn from(e: io::Error) -> Self {
        MpError::Io(e)
    }
}

#[derive(PartialEq)]
enum MpState {
    /// 找边界（还没到 file 字段，或跳过别的字段）
    Scan,
    /// 边界后面：`--` = 结束，换行 = 接着是这一部分的头
    AfterDelim,
    Headers,
    /// file 字段的内容
    Content,
    Done,
}

struct Multipart {
    /// `\r\n--边界`。请求体开头没有前一行，缓冲里先垫一个 `\r\n`，第一个边界也能这样找
    delim: Vec<u8>,
    buf: Vec<u8>,
    state: MpState,
    started: bool,
    finished: bool,
}

/// 在 hay 里找 needle：先找第一个字节，文件内容里很少有 `\r`，比逐位置整段比较快
fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    let mut from = 0;
    while from + needle.len() <= hay.len() {
        let i = from + hay[from..=hay.len() - needle.len()].iter().position(|b| *b == needle[0])?;
        if hay[i..].starts_with(needle) {
            return Some(i);
        }
        from = i + 1;
    }
    None
}

impl Multipart {
    fn new(boundary: &str) -> Self {
        Multipart { delim: format!("\r\n--{boundary}").into_bytes(), buf: b"\r\n".to_vec(), state: MpState::Scan, started: false, finished: false }
    }

    fn feed(&mut self, chunk: &[u8], sink: &mut dyn MpSink) -> Result<(), MpError> {
        self.buf.extend_from_slice(chunk);
        loop {
            match self.state {
                MpState::Scan => {
                    if let Some(i) = find(&self.buf, &self.delim) {
                        self.buf.drain(..i + self.delim.len());
                        self.state = MpState::AfterDelim;
                        continue;
                    }
                    // 边界可能被切在两块中间，留下够拼出一个边界的尾巴
                    let keep = self.delim.len() - 1;
                    if self.buf.len() > keep {
                        self.buf.drain(..self.buf.len() - keep);
                    }
                    return Ok(());
                }
                MpState::AfterDelim => {
                    if self.buf.len() < 2 {
                        return Ok(());
                    }
                    if self.buf.starts_with(b"--") {
                        self.state = MpState::Done;
                        continue;
                    }
                    // 边界行后面可能有空格，到换行为止
                    match find(&self.buf, b"\r\n") {
                        Some(i) => {
                            self.buf.drain(..i + 2);
                            self.state = MpState::Headers;
                        }
                        None if self.buf.len() > HEAD_MAX => return Err(MpError::Bad),
                        None => return Ok(()),
                    }
                }
                MpState::Headers => {
                    let Some(i) = find(&self.buf, b"\r\n\r\n") else {
                        return if self.buf.len() > HEAD_MAX { Err(MpError::Bad) } else { Ok(()) };
                    };
                    let head = String::from_utf8_lossy(&self.buf[..i]).into_owned();
                    self.buf.drain(..i + 4);
                    match file_part(&head) {
                        Some(filename) => {
                            sink.start(&filename)?;
                            self.started = true;
                            self.state = MpState::Content;
                        }
                        None => self.state = MpState::Scan,
                    }
                }
                MpState::Content => {
                    if let Some(i) = find(&self.buf, &self.delim) {
                        sink.data(&self.buf[..i])?;
                        self.buf.clear();
                        self.finished = true;
                        self.state = MpState::Done;
                        continue;
                    }
                    let keep = self.delim.len() - 1;
                    if self.buf.len() > keep {
                        let n = self.buf.len() - keep;
                        sink.data(&self.buf[..n])?;
                        self.buf.drain(..n);
                    }
                    return Ok(());
                }
                MpState::Done => {
                    self.buf.clear();
                    return Ok(());
                }
            }
        }
    }
}

/// 这一部分的头是不是 `file` 字段；是就返回文件名（没给是空字符串）。filename*=UTF-8''… 优先于 filename
fn file_part(head: &str) -> Option<String> {
    let line = head.split("\r\n").find(|l| l.split_once(':').is_some_and(|(k, _)| k.trim().eq_ignore_ascii_case("content-disposition")))?;
    let params = header_params(line.split_once(':')?.1);
    let get = |k: &str| params.iter().find(|(name, _)| name == k).map(|(_, v)| v.clone());
    if get("name")? != "file" {
        return None;
    }
    let from_star = get("filename*").and_then(|v| {
        let (charset, rest) = v.split_once('\'')?;
        let encoded = rest.split_once('\'')?.1;
        // 只认 UTF-8；别的字符集当没有，退回 filename
        charset.eq_ignore_ascii_case("utf-8").then(|| percent_encoding::percent_decode_str(encoded).decode_utf8_lossy().into_owned())
    });
    Some(from_star.or_else(|| get("filename")).unwrap_or_default())
}

/// 头里 `;` 分隔的参数：`form-data; name="file"; filename="a;b.jpg"` → [(name, file), (filename, a;b.jpg)]。引号里的 `;` 不分隔，`\"` 是引号
fn header_params(value: &str) -> Vec<(String, String)> {
    let mut parts = Vec::new();
    let (mut cur, mut quoted, mut escaped) = (String::new(), false, false);
    for c in value.chars() {
        match c {
            _ if escaped => {
                cur.push(c);
                escaped = false;
            }
            '\\' if quoted => escaped = true,
            '"' => quoted = !quoted,
            ';' if !quoted => parts.push(std::mem::take(&mut cur)),
            _ => cur.push(c),
        }
    }
    parts.push(cur);
    parts
        .into_iter()
        .skip(1)
        .filter_map(|p| p.split_once('=').map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string())))
        .collect()
}

/// Content-Type 里的 boundary；不是 multipart/form-data 或没写就是 None
fn boundary_of(content_type: &str) -> Option<String> {
    let mut it = header_params_with_first(content_type);
    let first = it.remove(0);
    if !first.1.eq_ignore_ascii_case("multipart/form-data") {
        return None;
    }
    it.into_iter().find(|(k, _)| k == "boundary").map(|(_, v)| v).filter(|v| !v.is_empty())
}

/// 同 header_params，但第一项（媒体类型本身）也留下，key 写成 ""
fn header_params_with_first(value: &str) -> Vec<(String, String)> {
    let first = value.split(';').next().unwrap_or("").trim().to_string();
    let mut v = vec![(String::new(), first)];
    v.extend(header_params(value));
    v
}

// ───────────── HTTP ─────────────

struct Request {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    /// 读头时多读到的、已经属于请求体的字节
    leftover: Vec<u8>,
}

impl Request {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }
}

enum Body {
    Bytes(Vec<u8>),
    Reader(Box<dyn Read + Send>),
}

struct Reply {
    status: u16,
    ctype: &'static str,
    extra: Vec<(&'static str, String)>,
    len: u64,
    body: Body,
}

impl Reply {
    fn json(status: u16, v: Value) -> Reply {
        let bytes = v.to_string().into_bytes();
        Reply { status, ctype: "application/json; charset=utf-8", extra: Vec::new(), len: bytes.len() as u64, body: Body::Bytes(bytes) }
    }

    fn error(status: u16, message: String) -> Reply {
        Reply::json(status, json!({ "error": message }))
    }

    fn ok() -> Reply {
        Reply::json(200, json!({ "ok": true }))
    }
}

fn reason(status: u16) -> &'static str {
    match status {
        100 => "Continue",
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        404 => "Not Found",
        411 => "Length Required",
        413 => "Payload Too Large",
        _ => "Internal Server Error",
    }
}

fn write_reply(stream: &mut TcpStream, reply: Reply) -> io::Result<()> {
    let mut head = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n",
        reply.status,
        reason(reply.status),
        reply.ctype,
        reply.len
    );
    for (k, v) in &reply.extra {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes())?;
    match reply.body {
        Body::Bytes(b) => stream.write_all(&b)?,
        Body::Reader(r) => {
            let mut r = r.take(reply.len);
            let mut buf = vec![0u8; CHUNK];
            loop {
                let n = r.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                stream.write_all(&buf[..n])?;
            }
        }
    }
    stream.flush()
}

/// 读头失败：对方断了、超时（不用回话），或请求不合格（回 400）
enum HeadError {
    Closed,
    Bad(String),
}

fn read_request(stream: &mut TcpStream) -> Result<Request, HeadError> {
    let deadline = Instant::now() + HEAD_TIMEOUT;
    let mut buf: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 4096];
    let end = loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(HeadError::Closed);
        }
        stream.set_read_timeout(Some(left)).map_err(|_| HeadError::Closed)?;
        let n = match stream.read(&mut chunk) {
            Ok(0) | Err(_) => return Err(HeadError::Closed),
            Ok(n) => n,
        };
        // 新来的字节前面最多 3 个字节可能和上次的末尾拼成空行
        let from = buf.len().saturating_sub(3);
        buf.extend_from_slice(&chunk[..n]);
        if let Some(i) = find(&buf[from..], b"\r\n\r\n") {
            break from + i;
        }
        if buf.len() > HEAD_MAX {
            return Err(HeadError::Bad(crate::tr!("请求头过长", "Request headers are too long")));
        }
    };
    if end + 4 > HEAD_MAX {
        return Err(HeadError::Bad(crate::tr!("请求头过长", "Request headers are too long")));
    }
    let bad = || HeadError::Bad(crate::tr!("请求格式无效", "Malformed request"));
    let head = String::from_utf8_lossy(&buf[..end]).into_owned();
    let mut lines = head.split("\r\n");
    let mut first = lines.next().unwrap_or("").split_whitespace();
    let (method, target, version) = (first.next().ok_or_else(bad)?, first.next().ok_or_else(bad)?, first.next().ok_or_else(bad)?);
    if !version.starts_with("HTTP/1.") {
        return Err(bad());
    }
    let headers = lines.filter_map(|l| l.split_once(':')).map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string())).collect();
    Ok(Request {
        method: method.to_string(),
        path: target.split('?').next().unwrap_or("").to_string(),
        headers,
        leftover: buf[end + 4..].to_vec(),
    })
}

/// 恒定时间比较：不管差在哪一位，耗时一样
fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    let mut diff = a.len() ^ b.len();
    for i in 0..a.len().max(b.len()) {
        diff |= (a.get(i).copied().unwrap_or(0) ^ b.get(i).copied().unwrap_or(1)) as usize;
    }
    diff == 0
}

fn authorized(req: &Request, key: &str) -> bool {
    let given = req.header("authorization").and_then(|v| v.split_once(' ')).filter(|(scheme, _)| scheme.eq_ignore_ascii_case("bearer")).map(|(_, k)| k.trim());
    !key.is_empty() && given.is_some_and(|g| ct_eq(g.as_bytes(), key.as_bytes()))
}

/// 读请求体的结果：对方断了（含超时），或者 sink 出了错
enum PumpError<E> {
    Disconnected,
    Sink(E),
}

/// 把请求体的 len 个字节一块一块交给 sink：先是读头时多读到的，然后从连接上读，每次读最多等 30 秒
fn pump<E>(stream: &mut TcpStream, leftover: &[u8], len: u64, mut sink: impl FnMut(&[u8]) -> Result<(), E>) -> Result<(), PumpError<E>> {
    let mut remaining = len;
    let first = (leftover.len() as u64).min(remaining) as usize;
    if first > 0 {
        sink(&leftover[..first]).map_err(PumpError::Sink)?;
        remaining -= first as u64;
    }
    if remaining == 0 {
        return Ok(());
    }
    stream.set_read_timeout(Some(BODY_TIMEOUT)).map_err(|_| PumpError::Disconnected)?;
    let mut buf = vec![0u8; CHUNK];
    while remaining > 0 {
        let want = (buf.len() as u64).min(remaining) as usize;
        match stream.read(&mut buf[..want]) {
            Ok(0) => return Err(PumpError::Disconnected),
            Ok(n) => {
                sink(&buf[..n]).map_err(PumpError::Sink)?;
                remaining -= n as u64;
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => return Err(PumpError::Disconnected),
        }
    }
    Ok(())
}

/// 剪贴板快照里的一项：手机之后按序号取
struct Item {
    name: String,
    size: u64,
    source: Source,
}

enum Source {
    Path(PathBuf),
    Bytes(Vec<u8>),
}

/// 下载剪贴板文件时的 Content-Type。文字类（txt、json…）不给 text/* 和 application/json：
/// iPhone 快捷指令会把它们读成文字、字典，分享时丢了文件名（在 iPhone 上实测），一律走 octet-stream 当文件
fn mime_of(name: &str) -> &'static str {
    let ext = split_ext(name).1.trim_start_matches('.').to_ascii_lowercase();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "heic" => "image/heic",
        "svg" => "image/svg+xml",
        "mp4" => "video/mp4",
        "mov" => "video/quicktime",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "pdf" => "application/pdf",
        "zip" => "application/zip",
        "apk" => "application/vnd.android.package-archive",
        _ => "application/octet-stream",
    }
}

/// 文件名放进 Content-Disposition 的 filename*：除字母数字和 - . _ ~ 外都百分号编码（RFC 8187）
const ATTR_CHAR: &percent_encoding::AsciiSet = &percent_encoding::NON_ALPHANUMERIC.remove(b'-').remove(b'.').remove(b'_').remove(b'~');

/// 两种写法都给（RFC 6266）：认 filename* 的用原名，不认的（iPhone 快捷指令存文件时未必认）至少拿到一个像样的 ASCII 名字
fn attachment(name: &str) -> String {
    let ascii: String = name.chars().map(|c| if (c.is_ascii_graphic() && c != '"' && c != '\\') || c == ' ' { c } else { '_' }).collect();
    format!("attachment; filename=\"{ascii}\"; filename*=UTF-8''{}", percent_encoding::utf8_percent_encode(name, ATTR_CHAR))
}

/// 通知里显示的文字：前 40 个字，换行当空格
fn preview(text: &str) -> String {
    let mut out: String = text.chars().take(PREVIEW_CHARS).map(|c| if c.is_control() { ' ' } else { c }).collect();
    if text.chars().count() > PREVIEW_CHARS {
        out.push('…');
    }
    out
}

/// 本地时间的「年月日-时分秒」，剪贴板图片的文件名用
#[cfg(windows)]
fn stamp() -> String {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    format!("{:04}{:02}{:02}-{:02}{:02}{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
}

/// 开发机上（只有测试用）：UTC，从 1970 年起的天数换算成日期（Howard Hinnant 的 civil_from_days）
#[cfg(not(windows))]
fn stamp() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs() as i64;
    let (days, rem) = (secs.div_euclid(86400), secs.rem_euclid(86400));
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}{month:02}{day:02}-{:02}{:02}{:02}", rem / 3600, rem % 3600 / 60, rem % 60)
}

/// 一个服务实例共用的东西
struct Shared {
    cfg: Config,
    host: Arc<dyn Host>,
    apk: PathBuf,
    /// 最近一次 GET /clipboard 的结果，GET /clipboard/file/<序号> 按它取
    snapshot: Mutex<Vec<Arc<Item>>>,
    parts: Arc<Parts>,
    denied: Mutex<Repeats>,
}

/// 同一种事连着发生时少记几行日志：一分钟里只在第 1、10、100… 次时记。
/// 密钥不对的请求谁都能发，每次都记的话同一局域网里的设备能把日志冲掉
#[derive(Default)]
struct Repeats {
    since: Option<Instant>,
    count: u32,
}

impl Repeats {
    /// 又发生了一次；这次要记就返回这一分钟里的第几次
    fn hit(&mut self, now: Instant) -> Option<u32> {
        if self.since.is_none_or(|t| now.duration_since(t) >= Duration::from_secs(60)) {
            *self = Repeats { since: Some(now), count: 0 };
        }
        self.count = self.count.saturating_add(1);
        (10u32.pow(self.count.ilog10()) == self.count).then_some(self.count)
    }
}

/// 写进日志的请求：方法和路径是对方给的，可能很长，只留开头
fn brief(req: &Request) -> String {
    let cut = |s: &str, max: usize| match s.char_indices().nth(max) {
        Some((i, _)) => format!("{}…", &s[..i]),
        None => s.to_string(),
    };
    format!("{} {}", cut(&req.method, 16), cut(&req.path, 64))
}

type Conn<'a> = (&'a mut TcpStream, &'a Request);

impl Shared {
    fn handle(&self, mut stream: TcpStream) {
        let _ = stream.set_write_timeout(Some(BODY_TIMEOUT));
        let req = match read_request(&mut stream) {
            Ok(r) => r,
            Err(HeadError::Closed) => return,
            Err(HeadError::Bad(msg)) => {
                let _ = write_reply(&mut stream, Reply::error(400, msg));
                return;
            }
        };
        let reply = self.route(&mut stream, &req);
        crate::log!(Debug, "手机互传：{} → {}", brief(&req), reply.status);
        let _ = write_reply(&mut stream, reply);
        // 请求体没读完就回话（密钥不对、太大…）时，直接关连接会让对方收到「连接被重置」而看不到回应：先告诉对方发完了，再把还在路上的字节读掉一点
        let _ = stream.shutdown(std::net::Shutdown::Write);
        let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
        let mut sink = [0u8; 4096];
        for _ in 0..16 {
            if !matches!(stream.read(&mut sink), Ok(n) if n > 0) {
                break;
            }
        }
    }

    fn route(&self, stream: &mut TcpStream, req: &Request) -> Reply {
        let is_app = req.method == "GET" && req.path == "/app";
        if !is_app && !authorized(req, &self.cfg.key) {
            if let Some(n) = self.denied.lock().unwrap().hit(Instant::now()) {
                crate::log!(Warn, "手机互传：密钥不对（{}），这一分钟里第 {n} 次", brief(req));
            }
            return Reply::error(401, crate::tr!("密钥错误", "Wrong key"));
        }
        let conn = (stream, req);
        match (req.method.as_str(), req.path.as_str()) {
            ("GET", "/ping") => Reply::json(200, json!({ "name": self.cfg.name, "version": 1 })),
            ("POST", "/text") => self.text(conn),
            ("POST", "/file") => self.file(conn),
            ("GET", "/clipboard") => self.clipboard(),
            ("GET", "/app") => self.app(),
            ("GET", p) if p.starts_with("/clipboard/file/") => self.clipboard_file(&p["/clipboard/file/".len()..]),
            _ => Reply::error(404, crate::tr!("地址不存在", "Not found")),
        }
    }

    /// 请求体的长度：必须有 Content-Length（chunked 不收，没有长度没法提前拒绝）
    fn body_len(req: &Request) -> Result<u64, Reply> {
        let need = || Reply::error(411, crate::tr!("请求须包含 Content-Length", "Content-Length is required"));
        if req.header("transfer-encoding").is_some_and(|v| !v.eq_ignore_ascii_case("identity")) {
            return Err(need());
        }
        req.header("content-length").ok_or_else(need)?.parse::<u64>().map_err(|_| Reply::error(400, crate::tr!("Content-Length 无效", "Invalid Content-Length")))
    }

    /// curl 这类客户端发大请求体前会问一声（Expect: 100-continue）：检查都过了才让它发
    fn continue_100(conn: &mut Conn) {
        if conn.1.header("expect").is_some_and(|v| v.eq_ignore_ascii_case("100-continue")) {
            let _ = conn.0.write_all(b"HTTP/1.1 100 Continue\r\n\r\n");
        }
    }

    /// POST /text：体是 JSON {"text":"…"}，文字写进电脑剪贴板
    fn text(&self, mut conn: Conn) -> Reply {
        let len = match Self::body_len(conn.1) {
            Ok(l) => l,
            Err(r) => return r,
        };
        if len > TEXT_MAX {
            return Reply::error(413, crate::tr!("文本过大，上限为 10 MB", "Text is too large (max 10 MB)"));
        }
        Self::continue_100(&mut conn);
        let mut data = Vec::with_capacity(len as usize);
        let read = pump(conn.0, &conn.1.leftover, len, |c| {
            data.extend_from_slice(c);
            Ok::<_, ()>(())
        });
        if read.is_err() {
            return Reply::error(400, crate::tr!("接收中断", "Transfer interrupted"));
        }
        let text = match serde_json::from_slice::<Value>(&data) {
            Ok(v) => v.get("text").and_then(Value::as_str).unwrap_or("").to_string(),
            Err(_) => return Reply::error(400, crate::tr!("请求内容不是有效的 JSON", "The request body is not valid JSON")),
        };
        if text.is_empty() {
            return Reply::error(400, crate::tr!("文字为空", "No text"));
        }
        if let Err(e) = self.host.write_text(&text) {
            crate::log!(Warn, "手机互传：写剪贴板失败：{e}");
            return Reply::error(500, crate::tr!("无法写入电脑剪贴板：{e}", "Couldn't write to the PC clipboard: {e}"));
        }
        crate::log!(Info, "手机互传：收到文字 {} 字", text.chars().count());
        self.host.notify_text(&preview(&text));
        Reply::ok()
    }

    /// POST /file：multipart/form-data，`file` 字段的内容边收边写进 .part，收完（找到结束边界）才改名
    fn file(&self, mut conn: Conn) -> Reply {
        let len = match Self::body_len(conn.1) {
            Ok(l) => l,
            Err(r) => return r,
        };
        let Some(boundary) = conn.1.header("content-type").and_then(boundary_of) else {
            return Reply::error(400, crate::tr!("请求须使用 multipart/form-data", "The request must be multipart/form-data"));
        };
        if !self.cfg.save_dir.is_dir() {
            let msg = crate::tr!("保存文件夹「{}」不存在", "The save folder \"{}\" doesn't exist", self.cfg.save_dir.display());
            crate::log!(Warn, "手机互传：{msg}");
            self.host.notify_error(&msg);
            return Reply::error(500, msg);
        }
        Self::continue_100(&mut conn);

        let mut sink = FileSink { dir: &self.cfg.save_dir, parts: &self.parts, out: None };
        let mut parser = Multipart::new(&boundary);
        let result = pump(conn.0, &conn.1.leftover, len, |c| parser.feed(c, &mut sink));
        let fail = |sink: FileSink, status: u16, msg: String| {
            sink.discard();
            Reply::error(status, msg)
        };
        match result {
            Err(PumpError::Disconnected) => {
                crate::log!(Info, "手机互传：接收文件时连接断开，已删掉未收完的部分");
                return fail(sink, 400, crate::tr!("接收中断", "Transfer interrupted"));
            }
            Err(PumpError::Sink(MpError::Bad)) => return fail(sink, 400, crate::tr!("请求格式无效", "Malformed request")),
            Err(PumpError::Sink(MpError::Io(e))) => {
                sink.discard();
                return self.save_failed(e);
            }
            Ok(()) => {}
        }
        if !parser.started {
            return Reply::error(400, crate::tr!("缺少 file 字段", "Missing \"file\" field"));
        }
        if !parser.finished {
            return fail(sink, 400, crate::tr!("上传的内容不完整", "The upload is incomplete"));
        }
        match sink.finish() {
            Ok((path, name, size)) => {
                crate::log!(Info, "手机互传：收到文件 {name}（{size} 字节）");
                self.host.notify_file(&path);
                Reply::json(200, json!({ "ok": true, "name": name }))
            }
            Err(e) => self.save_failed(e),
        }
    }

    fn save_failed(&self, e: io::Error) -> Reply {
        crate::log!(Warn, "手机互传：保存文件失败：{e}");
        let msg = crate::tr!("无法保存文件到「{}」：{e}", "Couldn't save the file to \"{}\": {e}", self.cfg.save_dir.display());
        // 用户自己退出软件时没收完的不弹通知
        if !self.parts.closed() {
            self.host.notify_error(&msg);
        }
        Reply::error(500, msg)
    }

    /// GET /clipboard：读剪贴板（文件 → 文字 → 图片），结果记成快照。图片也当「文件」回，名字 clipboard-年月日-时分秒.png
    fn clipboard(&self) -> Reply {
        let (items, reply) = match self.host.read_clipboard() {
            Clip::Text(text) => {
                crate::log!(Info, "手机互传：手机取走文字 {} 字", text.chars().count());
                (Vec::new(), Reply::json(200, json!({ "type": "text", "text": text })))
            }
            Clip::Files(paths) => {
                let mut items = Vec::new();
                let mut folders = 0;
                for p in paths {
                    match std::fs::metadata(&p) {
                        Ok(m) if m.is_file() => {
                            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                            items.push(Arc::new(Item { name, size: m.len(), source: Source::Path(p) }));
                        }
                        Ok(m) if m.is_dir() => folders += 1,
                        _ => {}
                    }
                }
                if items.is_empty() {
                    *self.snapshot.lock().unwrap() = Vec::new();
                    return if folders > 0 {
                        Reply::error(400, crate::tr!("只能接收文件，不能接收文件夹", "Only files can be received, not folders"))
                    } else {
                        Reply::error(404, crate::tr!("电脑剪贴板为空", "The PC clipboard is empty"))
                    };
                }
                crate::log!(Info, "手机互传：手机取走文件 {} 个", items.len());
                let list = list_json(&items);
                (items, Reply::json(200, json!({ "type": "files", "files": list })))
            }
            Clip::Image(png) => {
                crate::log!(Info, "手机互传：手机取走剪贴板图片（{} 字节）", png.len());
                let item = Arc::new(Item { name: format!("clipboard-{}.png", stamp()), size: png.len() as u64, source: Source::Bytes(png) });
                let list = list_json(std::slice::from_ref(&item));
                (vec![item], Reply::json(200, json!({ "type": "files", "files": list })))
            }
            Clip::Empty => {
                *self.snapshot.lock().unwrap() = Vec::new();
                return Reply::error(404, crate::tr!("电脑剪贴板为空", "The PC clipboard is empty"));
            }
        };
        *self.snapshot.lock().unwrap() = items;
        reply
    }

    /// GET /clipboard/file/<序号>：快照里第几个文件的字节。
    /// 截图只给取一次：取走就从快照里拿掉，发完这块内存就还了（不然一张 4K 截图约 30 MB 一直挂到下次读剪贴板）
    fn clipboard_file(&self, index: &str) -> Reply {
        let item = {
            let mut snap = self.snapshot.lock().unwrap();
            match index.parse::<usize>().ok().filter(|&i| i < snap.len()) {
                Some(i) if matches!(snap[i].source, Source::Bytes(_)) => Some(snap.remove(i)),
                Some(i) => Some(snap[i].clone()),
                None => None,
            }
        };
        let Some(item) = item else {
            return Reply::error(404, crate::tr!("文件不存在，请重新接收", "File not found. Receive again"));
        };
        let name = item.name.clone();
        let (len, body) = match Arc::try_unwrap(item) {
            Ok(Item { source: Source::Bytes(b), .. }) => (b.len() as u64, Body::Bytes(b)),
            Ok(Item { source: Source::Path(p), .. }) => match open_sized(&p) {
                Some((len, f)) => (len, Body::Reader(Box::new(f))),
                None => return Reply::error(404, crate::tr!("文件已不存在", "The file no longer exists")),
            },
            // 别的请求同时拿着这一项（只有文件会这样）：各自打开
            Err(item) => match &item.source {
                Source::Path(p) => match open_sized(p) {
                    Some((len, f)) => (len, Body::Reader(Box::new(f))),
                    None => return Reply::error(404, crate::tr!("文件已不存在", "The file no longer exists")),
                },
                Source::Bytes(b) => (b.len() as u64, Body::Bytes(b.clone())),
            },
        };
        crate::log!(Info, "手机互传：手机取走文件 {name}（{len} 字节）");
        Reply { status: 200, ctype: mime_of(&name), extra: vec![("Content-Disposition", attachment(&name))], len, body }
    }

    /// GET /app：安装包里带的安卓 App，不要密钥（手机还没有密钥时也能装）
    fn app(&self) -> Reply {
        match File::open(&self.apk).and_then(|f| Ok((f.metadata()?.len(), f))) {
            Ok((len, f)) => Reply {
                status: 200,
                ctype: "application/vnd.android.package-archive",
                extra: vec![("Content-Disposition", "attachment; filename=\"pluckr.apk\"".into())],
                len,
                body: Body::Reader(Box::new(f)),
            },
            Err(_) => Reply::error(404, crate::tr!("本安装包未附带 Android App", "This installer does not include the Android app")),
        }
    }
}

fn open_sized(path: &Path) -> Option<(u64, File)> {
    File::open(path).and_then(|f| Ok((f.metadata()?.len(), f))).ok()
}

fn list_json(items: &[Arc<Item>]) -> Vec<Value> {
    items.iter().map(|i| json!({ "name": i.name, "size": i.size })).collect()
}

/// 接 multipart 里 file 字段的内容：写进 `<名>.part`
struct FileSink<'a> {
    dir: &'a Path,
    parts: &'a Parts,
    out: Option<PartFile>,
}

struct PartFile {
    file: File,
    part: PathBuf,
    /// 清理过的原名（还没排号）
    base: String,
    size: u64,
}

impl MpSink for FileSink<'_> {
    fn start(&mut self, filename: &str) -> io::Result<()> {
        let base = sanitize_name(filename);
        let (file, part) = create_part(self.parts, self.dir, &base)?;
        self.out = Some(PartFile { file, part, base, size: 0 });
        Ok(())
    }

    fn data(&mut self, bytes: &[u8]) -> io::Result<()> {
        let out = self.out.as_mut().ok_or_else(|| io::Error::other("no file"))?;
        out.file.write_all(bytes)?;
        out.size += bytes.len() as u64;
        Ok(())
    }
}

impl FileSink<'_> {
    /// 没收完：删掉 .part
    fn discard(self) {
        if let Some(out) = self.out {
            drop(out.file);
            self.parts.lock().discard(&out.part);
        }
    }

    /// 收完了：改成最终名。返回（最终路径，最终文件名，大小）
    fn finish(self) -> io::Result<(PathBuf, String, u64)> {
        let out = self.out.ok_or_else(|| io::Error::other("no file"))?;
        drop(out.file);
        let mut list = self.parts.lock();
        list.check()?;
        // 标上「来自网络」（Mark of the Web，照浏览器下载）：exe 打开前过 SmartScreen、Office 文档进受保护视图。
        // 写在 .part 上，改名时跟着走；写不上不影响收文件
        #[cfg(windows)]
        let _ = std::fs::write(format!("{}:Zone.Identifier", out.part.display()), "[ZoneTransfer]\r\nZoneId=3\r\n");
        // 收的这段时间里最终名被别人占了（用户自己放了同名文件）就接着往后排号，不盖掉。
        // std 的 rename 在 Windows 上会替换已有的文件：先用 create_new 占住最终名（已存在就失败，原子的），再改名盖上自己占的这个空文件
        let mut last = Err(io::Error::other("too many files with the same name"));
        for n in 0..10_000 {
            let name = numbered(&out.base, n);
            let target = self.dir.join(&name);
            match OpenOptions::new().write(true).create_new(true).open(&target) {
                Ok(_) => {}
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => {
                    last = Err(e);
                    break;
                }
            }
            // 杀毒软件刚扫到 .part 时改名会短暂被拒：fsutil::rename 稍等重试
            last = crate::fsutil::rename(&out.part, &target).map(|_| (target.clone(), name, out.size));
            if last.is_err() {
                let _ = std::fs::remove_file(&target);
            }
            break;
        }
        if last.is_err() {
            list.discard(&out.part);
        }
        list.open.retain(|p| *p != out.part);
        last
    }
}


// ───────────── 服务和引擎 ─────────────

struct Server {
    port: u16,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Server {
    fn start(cfg: &Config, host: Arc<dyn Host>, apk: PathBuf, parts: Arc<Parts>) -> io::Result<Server> {
        let listener = TcpListener::bind(("0.0.0.0", cfg.port))?;
        let port = listener.local_addr()?.port();
        let shared = Arc::new(Shared { cfg: cfg.clone(), host, apk, snapshot: Mutex::new(Vec::new()), parts, denied: Mutex::default() });
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let active = Arc::new(AtomicUsize::new(0));
        let thread = std::thread::Builder::new().name("phone-accept".into()).spawn(move || {
            for conn in listener.incoming() {
                if flag.load(SeqCst) {
                    break;
                }
                match conn {
                    Ok(stream) => {
                        if active.fetch_add(1, SeqCst) >= MAX_CONNECTIONS {
                            active.fetch_sub(1, SeqCst);
                            crate::log!(Debug, "手机互传：同时连接太多，断开新连接");
                            continue;
                        }
                        let (shared, slot) = (shared.clone(), Slot(active.clone()));
                        let _ = std::thread::Builder::new().name("phone-conn".into()).spawn(move || {
                            let _slot = slot;
                            shared.handle(stream);
                        });
                    }
                    // 句柄用完之类的暂时错误：歇一下再接，别空转
                    Err(_) => std::thread::sleep(Duration::from_millis(50)),
                }
            }
        })?;
        Ok(Server { port, stop, thread: Some(thread) })
    }

    /// 停服务：置标志，再自己连一下把阻塞着的 accept 叫醒，等线程退出（监听口随之关掉，端口马上能再用）
    fn stop(mut self) {
        self.stop.store(true, SeqCst);
        let woke = TcpStream::connect_timeout(&SocketAddr::from(([127, 0, 0, 1], self.port)), Duration::from_secs(1)).is_ok();
        if let (true, Some(t)) = (woke, self.thread.take()) {
            let _ = t.join();
        }
    }
}

/// 占着一个连接名额，线程结束（含线程没起来、处理时出错）时还回去
struct Slot(Arc<AtomicUsize>);

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, SeqCst);
    }
}

struct Running {
    cfg: Config,
    server: Server,
    /// 宣告时用的本机地址；变了要重新宣告（refresh_network）
    ip: Option<Ipv4Addr>,
    /// None = 没宣告成，地址再有变化时重试
    announcement: Option<Box<dyn Send>>,
}

#[derive(Default)]
struct State {
    running: Option<Running>,
    /// 开了但没起来的原因
    error: Option<String>,
    /// 最近一次 sync 按哪份设置做的（关着是 None）。和现在的设置不一样 = 刚保存的设置还没生效（status 的 pending）
    applied: Option<Config>,
}

/// 给插件页面看的状态（宿主接口 phoneStatus）
#[derive(Debug, Serialize)]
pub struct Status {
    pub enabled: bool,
    pub running: bool,
    /// 刚保存的设置还在生效中（服务在后台重开）：页面过一会儿再取一次
    pub pending: bool,
    pub error: Option<String>,
    pub name: String,
    pub host: String,
    pub ip: Option<String>,
    pub port: u16,
    pub key: String,
    #[serde(rename = "saveDir")]
    pub save_dir: String,
    pub apk: bool,
}

pub struct Engine {
    host: Arc<dyn Host>,
    apk: PathBuf,
    parts: Arc<Parts>,
    state: Mutex<State>,
}

impl Engine {
    pub fn new(host: Arc<dyn Host>, apk: PathBuf) -> Engine {
        Engine { host, apk, parts: Arc::default(), state: Mutex::new(State::default()) }
    }

    /// 按设置开、关或重开服务：设置在拿到锁以后才读（read），连着改几次，最后执行的那次读到的一定是最新的；
    /// 没变的设置（比如只改了别的插件）不重开
    pub fn sync(&self, read: impl FnOnce() -> Options) {
        let mut st = self.state.lock().unwrap();
        let opts = read();
        let want = opts.enabled.then(|| opts.resolve());
        st.applied = want.clone();
        if let (Some(r), Some(w)) = (&st.running, &want)
            && r.cfg == *w
        {
            return;
        }
        if let Some(r) = st.running.take() {
            stop_running(r);
            crate::log!(Info, "手机互传：服务已关闭");
        }
        st.error = None;
        let Some(cfg) = want else { return };
        match Server::start(&cfg, self.host.clone(), self.apk.clone(), self.parts.clone()) {
            Ok(server) => {
                let ip = self.host.lan_ip();
                let announcement = self.host.announce(&cfg.name, ip, server.port);
                crate::log!(Info, "手机互传：服务已开启，端口 {}", server.port);
                st.running = Some(Running { cfg, server, ip, announcement });
            }
            Err(e) => {
                crate::log!(Warn, "手机互传：开启服务失败（端口 {}）：{e}", cfg.port);
                st.error = Some(if e.kind() == io::ErrorKind::AddrInUse {
                    crate::tr!("端口 {} 已被占用，请在设置中更换端口", "Port {} is in use. Choose another port in settings", cfg.port)
                } else {
                    crate::tr!("无法监听端口 {}：{e}", "Couldn't listen on port {}: {e}", cfg.port)
                });
            }
        }
    }

    /// 本机地址变了（lan.rs 的系统通知）：服务开着、宣告用的地址不对了，或上次没宣告成，就按现在的地址重新宣告。
    /// 开机时 Wi-Fi 还没连上、换网、睡眠唤醒后，`电脑名.local` 和安卓的自动发现才跟得上
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn refresh_network(&self) {
        let mut st = self.state.lock().unwrap();
        let Some(r) = st.running.as_mut() else { return };
        let ip = self.host.lan_ip();
        if ip == r.ip && (r.announcement.is_some() || ip.is_none()) {
            return;
        }
        crate::log!(Info, "手机互传：本机地址 {:?} → {:?}（上次宣告{}），重新宣告电脑名", r.ip, ip, if r.announcement.is_some() { "成功" } else { "未成功" });
        // 先撤销旧的：同一个名字不能同时登记两份
        r.announcement = None;
        r.announcement = self.host.announce(&r.cfg.name, ip, r.server.port);
        r.ip = ip;
    }

    /// 退出软件时：撤销电脑名宣告，关监听，删掉没收完的文件（停用、换设置时不删，让正在传的传完）
    pub fn shutdown(&self) {
        if let Some(r) = self.state.lock().unwrap().running.take() {
            stop_running(r);
        }
        self.parts.close();
    }

    /// 服务开着时，名字、端口、密钥、保存位置按正在生效的那份报（刚保存的设置可能还没生效，见 pending）；没开着按设置报
    pub fn status(&self, opts: &Options) -> Status {
        let want = opts.enabled.then(|| opts.resolve());
        let st = self.state.lock().unwrap();
        let cfg = st.running.as_ref().map(|r| r.cfg.clone()).unwrap_or_else(|| opts.resolve());
        Status {
            enabled: opts.enabled,
            running: st.running.is_some(),
            pending: want != st.applied,
            error: if opts.enabled { st.error.clone() } else { None },
            host: format!("{}.local", cfg.name),
            name: cfg.name,
            ip: self.host.lan_ip().map(|ip| ip.to_string()),
            port: cfg.port,
            key: cfg.key,
            save_dir: cfg.save_dir.to_string_lossy().into_owned(),
            apk: self.apk.is_file(),
        }
    }
}

fn stop_running(r: Running) {
    // 先撤销宣告，再关监听
    drop(r.announcement);
    r.server.stop();
}

// ───────────── Windows 上的宿主 ─────────────

/// 真的宿主：读剪贴板见 clipboard.rs，写文字用 Tauri 的剪贴板插件，通知见 toast.rs，电脑名宣告见 mdns.rs，本机地址见 lan.rs
pub struct AppHost(pub tauri::AppHandle);

impl Host for AppHost {
    /// 读、写剪贴板都排在划词、贴回的后面（clipboard::exclusive），不读到它们临时放进去的内容，也不被它们放回时盖掉
    fn read_clipboard(&self) -> Clip {
        let _clipboard = crate::clipboard::exclusive();
        #[cfg(windows)]
        {
            crate::clipboard::read()
        }
        #[cfg(not(windows))]
        {
            Clip::Empty
        }
    }

    fn lan_ip(&self) -> Option<Ipv4Addr> {
        crate::lan::ipv4()
    }

    fn write_text(&self, text: &str) -> Result<(), String> {
        crate::clipboard::write_text(&self.0, text)
    }

    #[cfg_attr(not(windows), allow(unused_variables))]
    fn notify_text(&self, preview: &str) {
        #[cfg(windows)]
        crate::toast::text_copied(preview);
    }

    #[cfg_attr(not(windows), allow(unused_variables))]
    fn notify_file(&self, path: &Path) {
        #[cfg(windows)]
        crate::toast::file_received(path);
    }

    #[cfg_attr(not(windows), allow(unused_variables))]
    fn notify_error(&self, message: &str) {
        #[cfg(windows)]
        crate::toast::failed(message);
    }

    #[cfg_attr(not(windows), allow(unused_variables))]
    fn announce(&self, name: &str, ip: Option<Ipv4Addr>, port: u16) -> Option<Box<dyn Send>> {
        #[cfg(windows)]
        {
            crate::mdns::announce(name, ip, port).map(|a| Box::new(a) as Box<dyn Send>)
        }
        #[cfg(not(windows))]
        {
            Some(Box::new(()))
        }
    }
}

// ───────────── 测试用的假宿主 ─────────────

#[cfg(test)]
pub(crate) mod fake {
    use super::*;

    /// 记下每次碰系统的动作：events 里是「write:文字」「text:预览」「file:路径」「error:说明」「announce:名字」；ip 是假装的本机地址。
    /// 宣告照真的来：没有地址、或 announce_fails 时没宣告成（None）
    #[derive(Default)]
    pub struct Fake {
        pub clip: Mutex<Option<Clip>>,
        pub ip: Mutex<Option<Ipv4Addr>>,
        pub events: Mutex<Vec<String>>,
        pub announce_fails: Mutex<bool>,
    }

    impl Host for Fake {
        fn read_clipboard(&self) -> Clip {
            self.clip.lock().unwrap().clone().unwrap_or(Clip::Empty)
        }
        fn lan_ip(&self) -> Option<Ipv4Addr> {
            *self.ip.lock().unwrap()
        }
        fn write_text(&self, text: &str) -> Result<(), String> {
            self.events.lock().unwrap().push(format!("write:{text}"));
            Ok(())
        }
        fn notify_text(&self, preview: &str) {
            self.events.lock().unwrap().push(format!("text:{preview}"));
        }
        fn notify_file(&self, path: &Path) {
            self.events.lock().unwrap().push(format!("file:{}", path.display()));
        }
        fn notify_error(&self, message: &str) {
            self.events.lock().unwrap().push(format!("error:{message}"));
        }
        fn announce(&self, name: &str, ip: Option<Ipv4Addr>, _port: u16) -> Option<Box<dyn Send>> {
            self.events.lock().unwrap().push(format!("announce:{name}"));
            (ip.is_some() && !*self.announce_fails.lock().unwrap()).then(|| Box::new(()) as Box<dyn Send>)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::Fake;
    use super::*;

    const KEY_OK: &str = "Abcd1234";

    fn temp(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pluckr-phone-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    struct Rig {
        host: Arc<Fake>,
        server: Option<Server>,
        dir: PathBuf,
        apk: PathBuf,
    }

    impl Rig {
        fn new(tag: &str) -> Rig {
            let dir = temp(tag);
            let save = dir.join("save");
            std::fs::create_dir_all(&save).unwrap();
            let apk = dir.join("pluckr.apk");
            let host = Arc::new(Fake::default());
            let cfg = Config { name: "test-pc".into(), port: 0, key: KEY_OK.into(), save_dir: save };
            let server = Server::start(&cfg, host.clone(), apk.clone(), Arc::default()).unwrap();
            Rig { host, server: Some(server), dir, apk }
        }

        fn port(&self) -> u16 {
            self.server.as_ref().unwrap().port
        }

        fn save(&self) -> PathBuf {
            self.dir.join("save")
        }

        fn events(&self) -> Vec<String> {
            self.host.events.lock().unwrap().clone()
        }

        fn saved(&self) -> Vec<String> {
            let mut v: Vec<String> = std::fs::read_dir(self.save()).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
            v.sort();
            v
        }

        fn req(&self, method: &str, path: &str, key: Option<&str>, extra: &[(&str, &str)], body: &[u8]) -> Resp {
            let mut s = TcpStream::connect(("127.0.0.1", self.port())).unwrap();
            s.write_all(&head(method, path, key, extra, body.len())).unwrap();
            // 服务可能在读完体前就回话并关连接（401、413）：写失败不算错
            let _ = s.write_all(body);
            read_resp(&mut s)
        }

        fn get(&self, path: &str) -> Resp {
            self.req("GET", path, Some(KEY_OK), &[], b"")
        }

        fn post_json(&self, body: &str) -> Resp {
            self.req("POST", "/text", Some(KEY_OK), &[("Content-Type", "application/json")], body.as_bytes())
        }

        fn post_file(&self, filename_header: &str, content: &[u8]) -> Resp {
            let (ct, body) = multipart(filename_header, content);
            self.req("POST", "/file", Some(KEY_OK), &[("Content-Type", &ct)], &body)
        }
    }

    impl Drop for Rig {
        fn drop(&mut self) {
            if let Some(s) = self.server.take() {
                s.stop();
            }
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    struct Resp {
        status: u16,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
    }

    impl Resp {
        fn header(&self, name: &str) -> Option<&str> {
            self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
        }
        fn json(&self) -> Value {
            serde_json::from_slice(&self.body).unwrap_or_else(|e| panic!("不是 JSON：{e}：{:?}", String::from_utf8_lossy(&self.body)))
        }
    }

    fn head(method: &str, path: &str, key: Option<&str>, extra: &[(&str, &str)], len: usize) -> Vec<u8> {
        let mut h = format!("{method} {path} HTTP/1.1\r\nHost: x\r\n");
        if let Some(k) = key {
            h += &format!("Authorization: Bearer {k}\r\n");
        }
        for (k, v) in extra {
            h += &format!("{k}: {v}\r\n");
        }
        if method == "POST" {
            h += &format!("Content-Length: {len}\r\n");
        }
        h += "\r\n";
        h.into_bytes()
    }

    fn read_resp(s: &mut TcpStream) -> Resp {
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let mut all = Vec::new();
        let _ = s.read_to_end(&mut all);
        let end = find(&all, b"\r\n\r\n").unwrap_or_else(|| panic!("没有回应：{:?}", String::from_utf8_lossy(&all)));
        let head = String::from_utf8_lossy(&all[..end]).into_owned();
        let mut lines = head.split("\r\n");
        let status = lines.next().unwrap().split(' ').nth(1).unwrap().parse().unwrap();
        let headers = lines.filter_map(|l| l.split_once(": ")).map(|(k, v)| (k.to_string(), v.to_string())).collect();
        Resp { status, headers, body: all[end + 4..].to_vec() }
    }

    const BOUNDARY: &str = "----WebKitFormBoundaryX7";

    /// 一个只有 file 字段的 multipart 体；disposition 是 Content-Disposition 里 name="file" 后面的部分
    fn multipart(disposition: &str, content: &[u8]) -> (String, Vec<u8>) {
        let mut body = format!("--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"file\"{disposition}\r\nContent-Type: application/octet-stream\r\n\r\n").into_bytes();
        body.extend_from_slice(content);
        body.extend_from_slice(format!("\r\n--{BOUNDARY}--\r\n").as_bytes());
        (format!("multipart/form-data; boundary={BOUNDARY}"), body)
    }

    // ── 密钥 ──

    #[test]
    fn ping_needs_the_exact_key() {
        let rig = Rig::new("ping");
        let ok = rig.get("/ping");
        assert_eq!(ok.status, 200);
        assert_eq!(ok.json(), json!({ "name": "test-pc", "version": 1 }));
        assert_eq!(ok.header("content-type"), Some("application/json; charset=utf-8"));
        // 干扰：只差一位、只差一个大小写、少一位、多一位、没带、不是 Bearer
        for bad in ["Abcd1235", "abcd1234", "Abcd123", "Abcd12345", ""] {
            let r = rig.req("GET", "/ping", Some(bad), &[], b"");
            assert_eq!(r.status, 401, "密钥 {bad:?}");
            assert!(r.json()["error"].is_string());
        }
        assert_eq!(rig.req("GET", "/ping", None, &[], b"").status, 401);
        assert_eq!(rig.req("GET", "/ping", None, &[("Authorization", &format!("Basic {KEY_OK}"))], b"").status, 401);
        assert_eq!(rig.req("GET", "/ping", None, &[("Authorization", &format!("bearer {KEY_OK}"))], b"").status, 200, "Bearer 不分大小写");
    }

    #[test]
    fn wrong_key_changes_nothing_and_gets_401_before_the_body() {
        let rig = Rig::new("wrongkey");
        *rig.host.clip.lock().unwrap() = Some(Clip::Text("秘密".into()));
        let r = rig.req("POST", "/text", Some("Abcd1235"), &[], br#"{"text":"x"}"#);
        assert_eq!(r.status, 401);
        let (ct, body) = multipart("; filename=\"a.txt\"", b"data");
        assert_eq!(rig.req("POST", "/file", Some("Abcd1235"), &[("Content-Type", &ct)], &body).status, 401);
        assert_eq!(rig.req("GET", "/clipboard", Some("Abcd1235"), &[], b"").status, 401);
        assert!(rig.events().is_empty(), "剪贴板和通知都没被碰：{:?}", rig.events());
        assert!(rig.saved().is_empty());
    }

    #[test]
    fn repeated_denials_are_logged_by_powers_of_ten_each_minute() {
        let start = Instant::now();
        let at = |s: u64| start + Duration::from_secs(s);
        let mut r = Repeats::default();
        let logged: Vec<u32> = (0..1500).filter_map(|_| r.hit(at(1))).collect();
        assert_eq!(logged, [1, 10, 100, 1000]);
        // 还差一秒到一分钟：接着数
        assert_eq!(r.hit(at(60)), None);
        // 满一分钟：重新数，头一次又记
        assert_eq!(r.hit(at(61)), Some(1));
    }

    #[test]
    fn logged_request_is_cut_short() {
        let req = |path: String| Request { method: "GET".into(), path, headers: Vec::new(), leftover: Vec::new() };
        // 正好 64 字的原样（中文按字数算，不会从一个字中间截断）
        assert_eq!(brief(&req("字".repeat(64))), format!("GET {}", "字".repeat(64)));
        assert_eq!(brief(&req("字".repeat(65))), format!("GET {}…", "字".repeat(64)));
        assert_eq!(brief(&Request { method: "X".repeat(9000), ..req("/a".into()) }), format!("{}… /a", "X".repeat(16)));
    }

    #[test]
    fn ct_eq_compares_every_position() {
        assert!(ct_eq(b"abc", b"abc"));
        assert!(!ct_eq(b"abc", b"abd"));
        assert!(!ct_eq(b"abc", b"ab"));
        assert!(!ct_eq(b"ab", b"abc"));
        assert!(ct_eq(b"", b""));
    }

    #[test]
    fn unknown_paths_and_methods_are_404_but_only_after_the_key() {
        let rig = Rig::new("404");
        assert_eq!(rig.get("/nope").status, 404);
        assert_eq!(rig.req("POST", "/ping", Some(KEY_OK), &[], b"").status, 404);
        assert_eq!(rig.req("GET", "/nope", None, &[], b"").status, 401);
    }

    // ── /text ──

    #[test]
    fn text_goes_to_the_clipboard_and_notifies_the_first_40_chars() {
        let rig = Rig::new("text");
        let long = "字".repeat(50);
        let r = rig.post_json(&json!({ "text": long }).to_string());
        assert_eq!(r.status, 200);
        assert_eq!(r.json(), json!({ "ok": true }));
        assert_eq!(rig.events(), [format!("write:{long}"), format!("text:{}…", "字".repeat(40))]);
        // 换行、引号、emoji 原样进剪贴板
        let tricky = "第一行\n\"引号\" 😀";
        assert_eq!(rig.post_json(&json!({ "text": tricky }).to_string()).status, 200);
        assert_eq!(rig.events()[2], format!("write:{tricky}"));
    }

    #[test]
    fn text_rejects_empty_missing_and_broken_json() {
        let rig = Rig::new("text-bad");
        for body in [r#"{"text":""}"#, r#"{}"#, r#"{"text":5}"#, "not json", ""] {
            let r = rig.post_json(body);
            assert_eq!(r.status, 400, "{body:?}");
            assert!(r.json()["error"].is_string());
        }
        // 不是 UTF-8
        assert_eq!(rig.req("POST", "/text", Some(KEY_OK), &[], &[b'{', 0xff, 0xfe, b'}']).status, 400);
        assert!(rig.events().is_empty());
    }

    #[test]
    fn text_over_10mb_is_413_without_reading_the_body() {
        let rig = Rig::new("text-big");
        let mut s = TcpStream::connect(("127.0.0.1", rig.port())).unwrap();
        s.write_all(&head("POST", "/text", Some(KEY_OK), &[], (TEXT_MAX + 1) as usize)).unwrap();
        // 只发了头，没发体：服务看长度就拒绝
        assert_eq!(read_resp(&mut s).status, 413);
        // 刚好 10 MB 的 JSON 里文字比它短，收得下
        let text = "a".repeat(10 * 1024 * 1024 - 20);
        assert_eq!(rig.post_json(&json!({ "text": text }).to_string()).status, 200);
    }

    #[test]
    fn missing_content_length_and_chunked_are_411() {
        let rig = Rig::new("411");
        for path in ["/text", "/file"] {
            let mut s = TcpStream::connect(("127.0.0.1", rig.port())).unwrap();
            let raw = format!("POST {path} HTTP/1.1\r\nAuthorization: Bearer {KEY_OK}\r\nContent-Type: multipart/form-data; boundary=b\r\n\r\n");
            s.write_all(raw.as_bytes()).unwrap();
            assert_eq!(read_resp(&mut s).status, 411, "没有 Content-Length：{path}");
            let mut s = TcpStream::connect(("127.0.0.1", rig.port())).unwrap();
            let raw = format!("POST {path} HTTP/1.1\r\nAuthorization: Bearer {KEY_OK}\r\nTransfer-Encoding: chunked\r\nContent-Type: multipart/form-data; boundary=b\r\n\r\n0\r\n\r\n");
            s.write_all(raw.as_bytes()).unwrap();
            assert_eq!(read_resp(&mut s).status, 411, "chunked：{path}");
        }
        assert!(rig.events().is_empty());
    }

    #[test]
    fn expect_continue_gets_a_100_before_the_body() {
        let rig = Rig::new("expect");
        let mut s = TcpStream::connect(("127.0.0.1", rig.port())).unwrap();
        let body = br#"{"text":"hi"}"#;
        s.write_all(&head("POST", "/text", Some(KEY_OK), &[("Expect", "100-continue")], body.len())).unwrap();
        let mut got = [0u8; 25];
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        s.read_exact(&mut got[..25]).unwrap();
        assert_eq!(&got[..], b"HTTP/1.1 100 Continue\r\n\r\n");
        s.write_all(body).unwrap();
        assert_eq!(read_resp(&mut s).status, 200);
    }

    #[test]
    fn oversized_or_broken_head_is_rejected() {
        let rig = Rig::new("head");
        let mut s = TcpStream::connect(("127.0.0.1", rig.port())).unwrap();
        let junk = format!("GET /ping HTTP/1.1\r\nX-Junk: {}\r\n\r\n", "a".repeat(HEAD_MAX));
        s.write_all(junk.as_bytes()).unwrap();
        assert_eq!(read_resp(&mut s).status, 400);
        let mut s = TcpStream::connect(("127.0.0.1", rig.port())).unwrap();
        s.write_all(b"HELLO\r\n\r\n").unwrap();
        assert_eq!(read_resp(&mut s).status, 400);
    }

    // ── /file ──

    #[test]
    fn file_is_saved_under_its_name_and_notified() {
        let rig = Rig::new("file");
        let r = rig.post_file("; filename=\"photo.jpg\"", b"JPEGDATA");
        assert_eq!(r.status, 200);
        assert_eq!(r.json(), json!({ "ok": true, "name": "photo.jpg" }));
        assert_eq!(std::fs::read(rig.save().join("photo.jpg")).unwrap(), b"JPEGDATA");
        assert_eq!(rig.saved(), ["photo.jpg"], "没有留下 .part");
        assert_eq!(rig.events(), [format!("file:{}", rig.save().join("photo.jpg").display())]);
    }

    #[test]
    fn chinese_names_and_filename_star_are_understood() {
        let rig = Rig::new("file-names");
        assert_eq!(rig.post_file("; filename=\"报告 终版.docx\"", b"1").json()["name"], "报告 终版.docx");
        // filename*（RFC 8187）优先于 filename
        let r = rig.post_file("; filename=\"fallback.txt\"; filename*=UTF-8''%E7%85%A7%E7%89%87%20%281%29.heic", b"2");
        assert_eq!(r.json()["name"], "照片 (1).heic");
        // 文件名里带分号、转义的引号
        assert_eq!(rig.post_file("; filename=\"a;b\\\"c.txt\"", b"3").json()["name"], "a;bc.txt", "引号是不许的字符，被清掉");
        assert_eq!(std::fs::read(rig.save().join("报告 终版.docx")).unwrap(), b"1");
        assert_eq!(std::fs::read(rig.save().join("照片 (1).heic")).unwrap(), b"2");
    }

    #[test]
    fn bad_names_are_cleaned_and_traversal_stays_inside() {
        let rig = Rig::new("file-clean");
        assert_eq!(rig.post_file("; filename=\"../../evil:*?.txt\"", b"x").json()["name"], "evil.txt");
        assert_eq!(rig.post_file("; filename=\"CON.txt\"", b"x").json()["name"], "_CON.txt");
        assert_eq!(rig.post_file("", b"x").json()["name"], "file", "没给文件名");
        assert_eq!(rig.saved(), ["_CON.txt", "evil.txt", "file"]);
        assert!(!rig.dir.join("evil.txt").exists());
    }

    #[test]
    fn same_name_gets_a_number_like_explorer() {
        let rig = Rig::new("file-dup");
        let names: Vec<String> = (0..3).map(|i| rig.post_file("; filename=\"a.txt\"", format!("{i}").as_bytes()).json()["name"].as_str().unwrap().to_string()).collect();
        assert_eq!(names, ["a.txt", "a (1).txt", "a (2).txt"]);
        assert_eq!(std::fs::read(rig.save().join("a (2).txt")).unwrap(), b"2");
        // 没有扩展名的、点开头的
        assert_eq!(rig.post_file("; filename=\"README\"", b"x").json()["name"], "README");
        assert_eq!(rig.post_file("; filename=\"README\"", b"x").json()["name"], "README (1)");
    }

    #[test]
    fn content_that_looks_like_a_boundary_is_kept() {
        let rig = Rig::new("file-boundary");
        // 内容里有 \r\n、--、和边界只差一个字符的字节（和边界完全一样的内容 RFC 不许，客户端会换边界）
        let content = format!("line1\r\n--{}\r\n--{}\r\nend\r\n--", &BOUNDARY[..BOUNDARY.len() - 1], BOUNDARY.replace('X', "Y"));
        let r = rig.post_file("; filename=\"tricky.bin\"", content.as_bytes());
        assert_eq!(r.status, 200);
        assert_eq!(std::fs::read(rig.save().join("tricky.bin")).unwrap(), content.as_bytes());
    }

    #[test]
    fn empty_and_large_files_stream_through() {
        let rig = Rig::new("file-size");
        assert_eq!(rig.post_file("; filename=\"empty.txt\"", b"").status, 200);
        assert_eq!(std::fs::read(rig.save().join("empty.txt")).unwrap(), b"");
        // 比读缓冲大好几倍，字节各不相同，收到的一致
        let big: Vec<u8> = (0..300_000u32).map(|i| (i * 7 % 251) as u8).collect();
        assert_eq!(rig.post_file("; filename=\"big.bin\"", &big).status, 200);
        assert_eq!(std::fs::read(rig.save().join("big.bin")).unwrap(), big);
    }

    #[test]
    fn missing_file_field_or_wrong_content_type_is_400() {
        let rig = Rig::new("file-field");
        let other = format!("--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"other\"; filename=\"a.txt\"\r\n\r\ndata\r\n--{BOUNDARY}--\r\n");
        let ct = format!("multipart/form-data; boundary={BOUNDARY}");
        let r = rig.req("POST", "/file", Some(KEY_OK), &[("Content-Type", &ct)], other.as_bytes());
        assert_eq!(r.status, 400);
        assert!(r.json()["error"].is_string());
        // 没有 Content-Type、不是 multipart
        assert_eq!(rig.req("POST", "/file", Some(KEY_OK), &[], b"data").status, 400);
        assert_eq!(rig.req("POST", "/file", Some(KEY_OK), &[("Content-Type", "application/json")], b"{}").status, 400);
        // 别的字段在前、file 字段在后：照样找得到
        let both = format!(
            "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"note\"\r\n\r\nhello\r\n--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"b.txt\"\r\n\r\nBBB\r\n--{BOUNDARY}--\r\n"
        );
        let r = rig.req("POST", "/file", Some(KEY_OK), &[("Content-Type", &ct)], both.as_bytes());
        assert_eq!(r.json()["name"], "b.txt");
        assert_eq!(std::fs::read(rig.save().join("b.txt")).unwrap(), b"BBB");
        assert_eq!(rig.saved(), ["b.txt"]);
    }

    #[test]
    fn boundary_never_closed_is_400_and_leaves_no_part() {
        let rig = Rig::new("file-open");
        // 体收完了，但没有结束边界：不能当成收完
        let body = format!("--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"cut.bin\"\r\n\r\nhalf of the file");
        let ct = format!("multipart/form-data; boundary={BOUNDARY}");
        assert_eq!(rig.req("POST", "/file", Some(KEY_OK), &[("Content-Type", &ct)], body.as_bytes()).status, 400);
        assert!(rig.saved().is_empty(), "{:?}", rig.saved());
    }

    /// 等条件成立，最多 3 秒
    fn wait_for(mut f: impl FnMut() -> bool) -> bool {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(3) {
            if f() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        f()
    }

    #[test]
    fn file_gets_its_final_name_only_after_the_last_byte() {
        let rig = Rig::new("file-part");
        let (ct, body) = multipart("; filename=\"slow.bin\"", b"0123456789");
        let mut s = TcpStream::connect(("127.0.0.1", rig.port())).unwrap();
        s.write_all(&head("POST", "/file", Some(KEY_OK), &[("Content-Type", &ct)], body.len())).unwrap();
        let cut = body.len() - 12;
        s.write_all(&body[..cut]).unwrap();
        assert!(wait_for(|| rig.saved() == ["slow.bin.part"]), "收到一半时只有 .part：{:?}", rig.saved());
        assert!(!rig.save().join("slow.bin").exists());
        s.write_all(&body[cut..]).unwrap();
        assert_eq!(read_resp(&mut s).status, 200);
        assert_eq!(rig.saved(), ["slow.bin"]);
    }

    #[test]
    fn a_same_name_file_put_there_during_the_upload_is_kept() {
        let rig = Rig::new("file-taken");
        let (ct, body) = multipart("; filename=\"report.txt\"", b"from phone");
        let mut s = TcpStream::connect(("127.0.0.1", rig.port())).unwrap();
        s.write_all(&head("POST", "/file", Some(KEY_OK), &[("Content-Type", &ct)], body.len())).unwrap();
        let cut = body.len() - 12;
        s.write_all(&body[..cut]).unwrap();
        assert!(wait_for(|| rig.saved() == ["report.txt.part"]));
        // 收的过程中用户自己放了一个同名文件
        std::fs::write(rig.save().join("report.txt"), b"mine").unwrap();
        s.write_all(&body[cut..]).unwrap();
        let r = read_resp(&mut s);
        assert_eq!(r.status, 200);
        assert_eq!(r.json()["name"], "report (1).txt");
        assert_eq!(std::fs::read(rig.save().join("report.txt")).unwrap(), b"mine");
        assert_eq!(std::fs::read(rig.save().join("report (1).txt")).unwrap(), b"from phone");
        assert_eq!(rig.saved(), ["report (1).txt", "report.txt"]);
    }

    #[test]
    fn part_is_removed_when_the_phone_disconnects() {
        let rig = Rig::new("file-drop");
        let (ct, body) = multipart("; filename=\"drop.bin\"", &[7u8; 5000]);
        let mut s = TcpStream::connect(("127.0.0.1", rig.port())).unwrap();
        s.write_all(&head("POST", "/file", Some(KEY_OK), &[("Content-Type", &ct)], body.len())).unwrap();
        s.write_all(&body[..2000]).unwrap();
        assert!(wait_for(|| rig.saved() == ["drop.bin.part"]));
        drop(s);
        assert!(wait_for(|| rig.saved().is_empty()), "断开后 .part 应被删：{:?}", rig.saved());
        assert!(rig.events().is_empty(), "没收完不弹「已收到」");
    }

    #[test]
    fn concurrent_same_name_uploads_do_not_clobber() {
        let rig = Rig::new("file-race");
        let port = rig.port();
        let handles: Vec<_> = (0..4)
            .map(|i| {
                std::thread::spawn(move || {
                    let (ct, body) = multipart("; filename=\"x.txt\"", format!("content{i}").as_bytes());
                    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
                    s.write_all(&head("POST", "/file", Some(KEY_OK), &[("Content-Type", &ct)], body.len())).unwrap();
                    s.write_all(&body).unwrap();
                    read_resp(&mut s).status
                })
            })
            .collect();
        for h in handles {
            assert_eq!(h.join().unwrap(), 200);
        }
        assert_eq!(rig.saved().len(), 4);
        let mut contents: Vec<_> = rig.saved().iter().map(|n| std::fs::read_to_string(rig.save().join(n)).unwrap()).collect();
        contents.sort();
        assert_eq!(contents, ["content0", "content1", "content2", "content3"]);
    }

    #[test]
    fn missing_save_folder_is_500_with_a_notification_and_nothing_elsewhere() {
        let rig = Rig::new("file-nodir");
        std::fs::remove_dir_all(rig.save()).unwrap();
        let r = rig.post_file("; filename=\"a.txt\"", b"x");
        assert_eq!(r.status, 500);
        assert!(r.json()["error"].as_str().unwrap().contains(&*rig.save().to_string_lossy()), "说明里带上不存在的文件夹");
        let events = rig.events();
        assert_eq!(events.len(), 1);
        assert!(events[0].starts_with("error:"), "{events:?}");
        assert!(!rig.save().exists(), "不替用户新建、也不改存别处");
    }

    // ── multipart 解析器（一个字节一个字节喂，边界、头被切在任何位置都对） ──

    #[derive(Default)]
    struct Collect {
        name: Option<String>,
        data: Vec<u8>,
    }

    impl MpSink for Collect {
        fn start(&mut self, filename: &str) -> io::Result<()> {
            self.name = Some(filename.to_string());
            Ok(())
        }
        fn data(&mut self, bytes: &[u8]) -> io::Result<()> {
            self.data.extend_from_slice(bytes);
            Ok(())
        }
    }

    fn parse_in_pieces(body: &[u8], piece: usize) -> (Collect, bool, bool) {
        let mut mp = Multipart::new(BOUNDARY);
        let mut c = Collect::default();
        for chunk in body.chunks(piece) {
            assert!(mp.feed(chunk, &mut c).is_ok());
        }
        (c, mp.started, mp.finished)
    }

    #[test]
    fn multipart_parses_the_same_whatever_the_chunking() {
        let content = b"abc\r\n--x\r\n\r\n\r\n--".to_vec();
        let (_, body) = multipart("; filename=\"f.txt\"", &content);
        for piece in [1, 2, 3, 7, 64, 4096] {
            let (c, started, finished) = parse_in_pieces(&body, piece);
            assert_eq!(c.name.as_deref(), Some("f.txt"), "每块 {piece} 字节");
            assert_eq!(c.data, content, "每块 {piece} 字节");
            assert!(started && finished);
        }
        // 前言、后记会被忽略
        let mut with_extra = b"preamble\r\n".to_vec();
        with_extra.extend_from_slice(&body);
        with_extra.extend_from_slice(b"epilogue");
        assert_eq!(parse_in_pieces(&with_extra, 5).0.data, content);
    }

    #[test]
    fn multipart_truncated_is_started_but_not_finished() {
        let (_, body) = multipart("; filename=\"f.txt\"", b"hello world");
        let (c, started, finished) = parse_in_pieces(&body[..body.len() - 20], 3);
        assert!(started && !finished);
        assert!(c.data.len() < "hello world".len() + 1);
    }

    #[test]
    fn disposition_params_and_boundary_are_read_correctly() {
        assert_eq!(boundary_of("multipart/form-data; boundary=abc").as_deref(), Some("abc"));
        assert_eq!(boundary_of("Multipart/Form-Data; charset=utf-8; boundary=\"a b;c\"").as_deref(), Some("a b;c"));
        assert_eq!(boundary_of("multipart/form-data"), None);
        assert_eq!(boundary_of("application/json; boundary=abc"), None);
        assert_eq!(file_part("Content-Disposition: form-data; name=\"file\"; filename=\"a.jpg\"").as_deref(), Some("a.jpg"));
        assert_eq!(file_part("content-disposition: form-data; name=file; filename=b.jpg").as_deref(), Some("b.jpg"));
        assert_eq!(file_part("Content-Disposition: form-data; name=\"files\"; filename=\"a.jpg\""), None, "字段名只差一个字母");
        assert_eq!(file_part("Content-Disposition: form-data; name=\"file\"; filename*=ISO-8859-1''%E9.txt; filename=\"ok.txt\"").as_deref(), Some("ok.txt"), "不认识的字符集退回 filename");
    }

    // ── 剪贴板 ──

    #[test]
    fn clipboard_text_is_returned_and_clears_the_snapshot() {
        let rig = Rig::new("clip-text");
        let f = rig.dir.join("a.txt");
        std::fs::write(&f, "A").unwrap();
        *rig.host.clip.lock().unwrap() = Some(Clip::Files(vec![f]));
        assert_eq!(rig.get("/clipboard").json()["type"], "files");
        assert_eq!(rig.get("/clipboard/file/0").status, 200);
        *rig.host.clip.lock().unwrap() = Some(Clip::Text("你好\n世界".into()));
        let r = rig.get("/clipboard");
        assert_eq!(r.status, 200);
        assert_eq!(r.json(), json!({ "type": "text", "text": "你好\n世界" }));
        assert_eq!(rig.get("/clipboard/file/0").status, 404, "新的读取换掉了旧快照");
    }

    #[test]
    fn clipboard_files_skip_folders_and_missing_and_download_by_index() {
        let rig = Rig::new("clip-files");
        let (a, b) = (rig.dir.join("照片.jpg"), rig.dir.join("data.unknown"));
        std::fs::write(&a, b"JPG!").unwrap();
        std::fs::write(&b, vec![1u8; 200_000]).unwrap();
        let folder = rig.dir.join("folder");
        std::fs::create_dir_all(&folder).unwrap();
        *rig.host.clip.lock().unwrap() = Some(Clip::Files(vec![folder, a, rig.dir.join("gone.txt"), b]));
        let r = rig.get("/clipboard");
        assert_eq!(r.json(), json!({ "type": "files", "files": [{ "name": "照片.jpg", "size": 4 }, { "name": "data.unknown", "size": 200_000 }] }));
        let d0 = rig.get("/clipboard/file/0");
        assert_eq!(d0.status, 200);
        assert_eq!(d0.body, b"JPG!");
        assert_eq!(d0.header("content-type"), Some("image/jpeg"));
        assert_eq!(d0.header("content-length"), Some("4"));
        assert_eq!(d0.header("content-disposition"), Some("attachment; filename=\"__.jpg\"; filename*=UTF-8''%E7%85%A7%E7%89%87.jpg"));
        let d1 = rig.get("/clipboard/file/1");
        assert_eq!(d1.body.len(), 200_000);
        assert_eq!(d1.header("content-type"), Some("application/octet-stream"));
        // 快照之外的序号、不是数字
        for p in ["/clipboard/file/2", "/clipboard/file/99", "/clipboard/file/-1", "/clipboard/file/x", "/clipboard/file/"] {
            assert_eq!(rig.get(p).status, 404, "{p}");
        }
        // 快照后文件被删了
        std::fs::remove_file(rig.dir.join("照片.jpg")).unwrap();
        assert_eq!(rig.get("/clipboard/file/0").status, 404);
    }

    #[test]
    fn text_like_files_download_as_plain_files() {
        // iPhone 快捷指令按 Content-Type 解读下载内容：text/plain 变成文字、application/json 变成字典，分享时文件名丢了（存成 text.txt）。
        // 这几种一律给 octet-stream，和 .md 一样当文件；图片照旧给 image/*（分享面板才有「Save Image」）
        let rig = Rig::new("clip-text-files");
        let names = ["a.txt", "b.json", "c.log", "d.png"];
        let paths: Vec<_> = names.iter().map(|n| rig.dir.join(n)).collect();
        for p in &paths {
            std::fs::write(p, b"x").unwrap();
        }
        *rig.host.clip.lock().unwrap() = Some(Clip::Files(paths));
        assert_eq!(rig.get("/clipboard").status, 200);
        let types: Vec<_> = (0..names.len()).map(|i| rig.get(&format!("/clipboard/file/{i}")).header("content-type").map(str::to_string)).collect();
        assert_eq!(types, ["application/octet-stream", "application/octet-stream", "application/octet-stream", "image/png"].map(|t| Some(t.to_string())));
    }

    #[test]
    fn clipboard_only_folders_is_400_and_empty_is_404() {
        let rig = Rig::new("clip-folders");
        assert_eq!(rig.get("/clipboard").status, 404, "空剪贴板");
        let folder = rig.dir.join("only-folder");
        std::fs::create_dir_all(&folder).unwrap();
        *rig.host.clip.lock().unwrap() = Some(Clip::Files(vec![folder]));
        let r = rig.get("/clipboard");
        assert_eq!(r.status, 400);
        assert_eq!(r.json()["error"], "只能接收文件，不能接收文件夹");
        // 只有不存在的文件不是「文件夹」，当空的
        *rig.host.clip.lock().unwrap() = Some(Clip::Files(vec![rig.dir.join("gone.txt")]));
        assert_eq!(rig.get("/clipboard").status, 404);
    }

    #[test]
    fn clipboard_image_is_file_zero_named_with_a_timestamp() {
        let rig = Rig::new("clip-image");
        let png = b"\x89PNG\r\n\x1a\nfakepng".to_vec();
        *rig.host.clip.lock().unwrap() = Some(Clip::Image(png.clone()));
        let r = rig.get("/clipboard").json();
        assert_eq!(r["type"], "files");
        let name = r["files"][0]["name"].as_str().unwrap();
        assert_eq!(r["files"].as_array().unwrap().len(), 1);
        assert_eq!(r["files"][0]["size"], png.len());
        let digits = name.strip_prefix("clipboard-").and_then(|n| n.strip_suffix(".png")).unwrap();
        let (d, t) = digits.split_once('-').unwrap();
        assert!(d.len() == 8 && t.len() == 6 && (d.to_string() + t).chars().all(|c| c.is_ascii_digit()), "{name}");
        let dl = rig.get("/clipboard/file/0");
        assert_eq!(dl.body, png);
        assert_eq!(dl.header("content-type"), Some("image/png"));
        assert_eq!(dl.header("content-disposition"), Some(format!("attachment; filename=\"{name}\"; filename*=UTF-8''{name}").as_str()));
        assert_eq!(rig.get("/clipboard/file/1").status, 404);
        // 截图只给取一次：取走后内存就还了，再取要重新读剪贴板
        assert_eq!(rig.get("/clipboard/file/0").status, 404);
        // 已经没有 /clipboard/image
        assert_eq!(rig.get("/clipboard/image").status, 404);
    }

    #[test]
    fn clipboard_file_download_needs_the_key() {
        let rig = Rig::new("clip-key");
        let f = rig.dir.join("s.txt");
        std::fs::write(&f, "secret").unwrap();
        *rig.host.clip.lock().unwrap() = Some(Clip::Files(vec![f]));
        rig.get("/clipboard");
        assert_eq!(rig.req("GET", "/clipboard/file/0", Some("Abcd1235"), &[], b"").status, 401);
        assert_eq!(rig.req("GET", "/clipboard/file/0", None, &[], b"").status, 401);
        // 文件（不像截图）可以取好几次
        assert_eq!(rig.get("/clipboard/file/0").body, b"secret");
        assert_eq!(rig.get("/clipboard/file/0").body, b"secret");
    }

    // ── /app ──

    #[test]
    fn app_download_needs_no_key_and_is_404_when_not_bundled() {
        let rig = Rig::new("app");
        assert_eq!(rig.req("GET", "/app", None, &[], b"").status, 404);
        std::fs::write(&rig.apk, b"PK-apk-bytes").unwrap();
        let r = rig.req("GET", "/app", None, &[], b"");
        assert_eq!(r.status, 200);
        assert_eq!(r.body, b"PK-apk-bytes");
        assert_eq!(r.header("content-type"), Some("application/vnd.android.package-archive"));
        assert_eq!(r.header("content-disposition"), Some("attachment; filename=\"pluckr.apk\""));
        // 带了错的密钥也照样给（不看密钥）
        assert_eq!(rig.req("GET", "/app", Some("wrong"), &[], b"").status, 200);
        // 其它地址仍要密钥：POST /app 不是下载
        assert_eq!(rig.req("POST", "/app", None, &[], b"").status, 401);
    }

    // ── 文件名、杂项 ──

    #[test]
    fn sanitize_follows_the_rules() {
        assert_eq!(sanitize_name("c:d*e?f\"g<h>i|j.txt"), "cdefghij.txt");
        assert_eq!(sanitize_name("..\\..\\dir/evil.txt"), "evil.txt", "带路径的只取最后一段");
        assert_eq!(sanitize_name("  报告.docx . "), "报告.docx");
        assert_eq!(sanitize_name(".gitignore"), ".gitignore");
        assert_eq!(sanitize_name("tab\tnew\nline\u{7}.txt"), "tabnewline.txt");
        // 文字方向控制符去掉，露出真的扩展名；别的不可见字符（零宽连字等）、中文照留
        assert_eq!(sanitize_name("报表\u{202E}txt.exe"), "报表txt.exe");
        assert_eq!(sanitize_name("a\u{200F}b\u{2066}c\u{2069}\u{061C}.pdf"), "abc.pdf");
        assert_eq!(sanitize_name("emoji\u{200D}照片.jpg"), "emoji\u{200D}照片.jpg");
        assert_eq!(sanitize_name(""), "file");
        assert_eq!(sanitize_name(" . . "), "file");
        assert_eq!(sanitize_name("..."), "file");
        for reserved in ["CON", "nul", "Aux.tar.gz", "com1.txt", "LPT9", "PRN .txt"] {
            assert!(sanitize_name(reserved).starts_with('_'), "{reserved}");
        }
        // 干扰：长得像但不是保留名
        for ok in ["CONSOLE.txt", "COM10", "com", "NULL", "a.CON"] {
            assert_eq!(sanitize_name(ok), ok);
        }
        let long = format!("{}.jpeg", "长".repeat(300));
        let cut = sanitize_name(&long);
        assert_eq!(cut.chars().count(), 200);
        assert!(cut.ends_with(".jpeg"));
        assert_eq!(sanitize_name(&"x".repeat(300)).chars().count(), 200);
        assert_eq!(sanitize_name(&"x".repeat(200)).chars().count(), 200);
    }

    #[test]
    fn numbered_inserts_before_the_extension() {
        assert_eq!(numbered("a.txt", 0), "a.txt");
        assert_eq!(numbered("a.txt", 2), "a (2).txt");
        assert_eq!(numbered("a.tar.gz", 1), "a.tar (1).gz");
        assert_eq!(numbered("README", 1), "README (1)");
        assert_eq!(numbered(".gitignore", 1), ".gitignore (1)");
    }

    #[test]
    fn preview_takes_40_chars_and_flattens_newlines() {
        assert_eq!(preview("短"), "短");
        assert_eq!(preview(&"a".repeat(40)), "a".repeat(40));
        assert_eq!(preview(&"a".repeat(41)), format!("{}…", "a".repeat(40)));
        assert_eq!(preview("a\nb\tc"), "a b c");
    }

    #[test]
    fn keys_are_8_alphanumerics_and_differ() {
        let keys: Vec<String> = (0..20).map(|_| new_key().unwrap()).collect();
        assert!(keys.iter().all(|k| k.len() == 8 && k.chars().all(|c| c.is_ascii_alphanumeric())), "{keys:?}");
        // 没有容易看错的字符（造 200 个，几乎每个字符都会出现，含了就会被抓到）
        let many: String = (0..200).map(|_| new_key().unwrap()).collect();
        assert!(!many.contains(['0', 'O', 'o', '1', 'l', 'I']), "{many}");
        assert!(keys.windows(2).any(|w| w[0] != w[1]));
    }

    #[test]
    fn name_resolution_falls_back_for_non_ascii() {
        assert_eq!(resolve_name("my-pc"), "my-pc");
        assert_eq!(resolve_name("  my-pc "), "my-pc");
        // 填了不能当主机名的（中文、空格、开头连字符）：换成电脑名或 pluckr
        let auto = resolve_name("");
        for bad in ["我的电脑", "my pc", "-pc", "pc-"] {
            assert_eq!(resolve_name(bad), auto, "{bad}");
        }
        assert!(valid_host_label(&auto));
        assert!(!valid_host_label(&"a".repeat(64)));
    }

    #[test]
    fn options_read_the_settings() {
        let v = |pairs: &[(&str, &str)]| pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<BTreeMap<_, _>>();
        let o = Options::from_settings(true, &v(&[("port", "40000"), ("key", " k1 "), ("name", "x"), ("saveDir", "D:\\r")]));
        assert_eq!(o, Options { enabled: true, name: "x".into(), port: 40000, key: "k1".into(), save_dir: "D:\\r".into() });
        // 插件开着就是开；插件停用 = 关（旧版存过的 enabled 设置不再看）；端口不合规矩用默认
        assert!(Options::from_settings(true, &v(&[])).enabled);
        assert!(!Options::from_settings(false, &v(&[("enabled", "true")])).enabled);
        assert_eq!(Options::from_settings(true, &v(&[("port", "80")])).port, DEFAULT_PORT);
        assert_eq!(Options::from_settings(true, &v(&[("port", "abc")])).port, DEFAULT_PORT);
        // 保存文件夹：完整路径照用；相对路径（会落到进程的当前目录）和没填的一样用「下载」
        let abs = std::env::temp_dir().join("pluckr-save");
        let with_dir = |d: &str| Options::from_settings(true, &v(&[("saveDir", d)])).resolve().save_dir;
        assert_eq!(with_dir(&abs.to_string_lossy()), abs);
        assert_eq!(with_dir("收到的文件"), default_save_dir());
        assert_eq!(with_dir(""), default_save_dir());
    }

    #[test]
    fn stamp_looks_like_a_date() {
        let s = stamp();
        let (d, t) = s.split_once('-').unwrap();
        assert_eq!((d.len(), t.len()), (8, 6));
        assert!(d.starts_with("20"));
    }

    // ── 引擎：按设置开、关、重开 ──

    fn engine_opts(port: u16, key: &str) -> Options {
        Options { enabled: true, name: "test-pc".into(), port, key: key.into(), save_dir: std::env::temp_dir().to_string_lossy().into_owned() }
    }

    fn ping(port: u16, key: &str) -> Option<u16> {
        let mut s = TcpStream::connect(("127.0.0.1", port)).ok()?;
        s.write_all(&head("GET", "/ping", Some(key), &[], 0)).ok()?;
        Some(read_resp(&mut s).status)
    }

    /// 找一个现在空着的端口
    fn free_port() -> u16 {
        TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
    }

    #[test]
    fn engine_opens_reopens_and_closes_with_the_settings() {
        let host = Arc::new(Fake::default());
        let engine = Engine::new(host.clone(), PathBuf::from("none.apk"));
        let port = free_port();
        engine.sync(|| engine_opts(port, "k1"));
        assert_eq!(ping(port, "k1"), Some(200));
        assert!(engine.status(&engine_opts(port, "k1")).running);
        assert_eq!(host.events.lock().unwrap().as_slice(), ["announce:test-pc"]);
        // 设置没变：不重开（不再宣告一次）
        engine.sync(|| engine_opts(port, "k1"));
        assert_eq!(host.events.lock().unwrap().len(), 1);
        // 密钥改了：重开，新密钥生效、旧的不行
        engine.sync(|| engine_opts(port, "k2"));
        assert_eq!(ping(port, "k2"), Some(200));
        assert_eq!(ping(port, "k1"), Some(401));
        // 换端口：旧端口关掉
        let other = free_port();
        engine.sync(|| engine_opts(other, "k2"));
        assert_eq!(ping(other, "k2"), Some(200));
        assert_eq!(ping(port, "k2"), None);
        // 关掉
        engine.sync(|| Options { enabled: false, ..engine_opts(other, "k2") });
        assert_eq!(ping(other, "k2"), None);
        let st = engine.status(&Options { enabled: false, ..engine_opts(other, "k2") });
        assert!(!st.running && !st.enabled && st.error.is_none());
        engine.shutdown();
    }

    /// 开始传一个文件，传到一半停住；返回连接和剩下没发的字节
    fn half_upload(port: u16, dir: &Path, name: &str) -> (TcpStream, Vec<u8>) {
        let (ct, body) = multipart(&format!("; filename=\"{name}\""), &[7u8; 5000]);
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.write_all(&head("POST", "/file", Some("k1"), &[("Content-Type", &ct)], body.len())).unwrap();
        s.write_all(&body[..2000]).unwrap();
        let part = dir.join(format!("{name}.part"));
        assert!(wait_for(|| part.metadata().is_ok_and(|m| m.len() > 0)), "收到一半时有 .part");
        (s, body[2000..].to_vec())
    }

    #[test]
    fn turning_off_lets_the_upload_finish_but_quitting_removes_the_part() {
        let dir = temp("quit-part");
        let host = Arc::new(Fake::default());
        let engine = Engine::new(host.clone(), PathBuf::from("none.apk"));
        let opts = |port| Options { save_dir: dir.to_string_lossy().into_owned(), ..engine_opts(port, "k1") };
        let names = || {
            let mut v: Vec<String> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
            v.sort();
            v
        };
        // 用户自己的 .part（别的软件没下完的）不能动
        std::fs::write(dir.join("mine.part"), b"mine").unwrap();
        let port = free_port();
        engine.sync(|| opts(port));
        // 停用：正在传的让它传完
        let (mut s, rest) = half_upload(port, &dir, "a.bin");
        engine.sync(|| Options { enabled: false, ..opts(port) });
        s.write_all(&rest).unwrap();
        assert_eq!(read_resp(&mut s).status, 200);
        assert_eq!(names(), ["a.bin", "mine.part"]);
        // 退出软件：没传完的删掉；停用前开始传的也算
        let port = free_port();
        engine.sync(|| opts(port));
        let (mut before, rest_before) = half_upload(port, &dir, "b.bin");
        let port = free_port();
        engine.sync(|| opts(port));
        let (_after, _) = half_upload(port, &dir, "c.bin");
        engine.shutdown();
        assert_eq!(names(), ["a.bin", "mine.part"]);
        // 退出途中手机又把剩下的发完了：不留下空文件，也不弹「无法保存」
        before.write_all(&rest_before).unwrap();
        let _ = read_resp(&mut before);
        assert_eq!(names(), ["a.bin", "mine.part"]);
        assert!(!host.events.lock().unwrap().iter().any(|e| e.starts_with("error:")), "{:?}", host.events.lock().unwrap());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn engine_announces_again_only_when_the_lan_address_changes() {
        let host = Arc::new(Fake::default());
        let engine = Engine::new(host.clone(), PathBuf::from("none.apk"));
        // 没开服务：地址变了也不宣告
        engine.refresh_network();
        assert!(host.events.lock().unwrap().is_empty());
        // 开机时还没连网：开服务时没有地址
        let port = free_port();
        engine.sync(|| engine_opts(port, "k1"));
        assert_eq!(host.events.lock().unwrap().len(), 1);
        // 之后连上 Wi-Fi：按新地址再宣告一次
        *host.ip.lock().unwrap() = Some(Ipv4Addr::new(192, 168, 1, 8));
        engine.refresh_network();
        assert_eq!(host.events.lock().unwrap().len(), 2);
        // 别的网卡的地址变了、这块没变：不重来
        engine.refresh_network();
        assert_eq!(host.events.lock().unwrap().len(), 2);
        // 换了网
        *host.ip.lock().unwrap() = Some(Ipv4Addr::new(10, 0, 0, 5));
        engine.refresh_network();
        assert_eq!(host.events.lock().unwrap().len(), 3);
        // 宣告的就是页面上显示的地址
        assert_eq!(engine.status(&engine_opts(port, "k1")).ip.as_deref(), Some("10.0.0.5"));
        engine.shutdown();
    }

    #[test]
    fn a_failed_announcement_is_retried_on_the_next_network_change_even_at_the_same_address() {
        let host = Arc::new(Fake::default());
        *host.ip.lock().unwrap() = Some(Ipv4Addr::new(192, 168, 1, 8));
        *host.announce_fails.lock().unwrap() = true;
        let engine = Engine::new(host.clone(), PathBuf::from("none.apk"));
        engine.sync(|| engine_opts(free_port(), "k1"));
        assert_eq!(host.events.lock().unwrap().len(), 1);
        // 地址没变，但上次没宣告成：再来一次
        *host.announce_fails.lock().unwrap() = false;
        engine.refresh_network();
        assert_eq!(host.events.lock().unwrap().len(), 2);
        // 这次成了：同一个地址不再重来
        engine.refresh_network();
        assert_eq!(host.events.lock().unwrap().len(), 2);
        engine.shutdown();
    }

    #[test]
    fn status_reports_the_running_values_and_pending_until_new_settings_take_effect() {
        let engine = Engine::new(Arc::new(Fake::default()), PathBuf::from("none.apk"));
        let (old, new) = (free_port(), free_port());
        engine.sync(|| engine_opts(old, "k1"));
        let st = engine.status(&engine_opts(old, "k1"));
        assert!(st.running && !st.pending);
        // 设置刚存好、后台还没重开：报正在生效的旧端口、旧密钥，并标明在生效中
        let st = engine.status(&engine_opts(new, "k2"));
        assert!(st.running && st.pending);
        assert_eq!((st.port, st.key.as_str()), (old, "k1"));
        // 重开以后
        engine.sync(|| engine_opts(new, "k2"));
        let st = engine.status(&engine_opts(new, "k2"));
        assert!(st.running && !st.pending);
        assert_eq!((st.port, st.key.as_str()), (new, "k2"));
        // 关掉的设置刚存好：还在生效中；关完就不是了
        let off = Options { enabled: false, ..engine_opts(new, "k2") };
        assert!(engine.status(&off).pending);
        engine.sync(|| off.clone());
        assert!(!engine.status(&off).pending);
        engine.shutdown();
    }

    #[test]
    fn too_many_connections_are_dropped_without_waiting_for_the_key() {
        let rig = Rig::new("conn-cap");
        // 占满名额：只连不发（慢连接），服务端每个都在等请求头
        let idle: Vec<TcpStream> = (0..MAX_CONNECTIONS).map(|_| TcpStream::connect(("127.0.0.1", rig.port())).unwrap()).collect();
        let mut extra = TcpStream::connect(("127.0.0.1", rig.port())).unwrap();
        extra.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut buf = [0u8; 16];
        assert!(matches!(extra.read(&mut buf), Ok(0) | Err(_)), "多出来的连接应该马上被断开，不用等请求头超时");
        // 慢连接走了，名额还回来，正常请求又能进来
        drop(idle);
        let back = (0..50).any(|_| {
            std::thread::sleep(Duration::from_millis(20));
            let mut s = TcpStream::connect(("127.0.0.1", rig.port())).unwrap();
            let _ = s.write_all(&head("GET", "/ping", Some(KEY_OK), &[], 0));
            let mut all = Vec::new();
            let _ = s.read_to_end(&mut all);
            all.starts_with(b"HTTP/1.1 200")
        });
        assert!(back, "名额应该还回来");
    }

    #[test]
    fn engine_reports_a_busy_port_and_recovers_when_it_is_free() {
        let engine = Engine::new(Arc::new(Fake::default()), PathBuf::from("none.apk"));
        let squatter = TcpListener::bind("0.0.0.0:0").unwrap();
        let port = squatter.local_addr().unwrap().port();
        engine.sync(|| engine_opts(port, "k1"));
        let st = engine.status(&engine_opts(port, "k1"));
        assert!(!st.running);
        let err = st.error.expect("端口被占要说明原因");
        assert!(err.contains(&port.to_string()), "{err}");
        // 关了就不再报错
        assert!(engine.status(&Options { enabled: false, ..engine_opts(port, "k1") }).error.is_none());
        // 端口放出来，再保存一次设置就起来了（设置没变也要重试）
        drop(squatter);
        engine.sync(|| engine_opts(port, "k1"));
        assert_eq!(ping(port, "k1"), Some(200));
        assert!(engine.status(&engine_opts(port, "k1")).error.is_none());
        engine.shutdown();
    }

    #[test]
    fn status_shows_what_is_in_effect() {
        let engine = Engine::new(Arc::new(Fake::default()), PathBuf::from("none.apk"));
        let st = engine.status(&Options { enabled: true, port: 4321, key: "kk".into(), name: "pc1".into(), save_dir: String::new() });
        assert_eq!((st.name.as_str(), st.host.as_str(), st.port, st.key.as_str()), ("pc1", "pc1.local", 4321, "kk"));
        assert_eq!(st.save_dir, default_save_dir().to_string_lossy());
        assert!(!st.apk);
        let v = serde_json::to_value(&st).unwrap();
        for k in ["enabled", "running", "pending", "error", "name", "host", "ip", "port", "key", "saveDir", "apk"] {
            assert!(v.get(k).is_some(), "缺 {k}");
        }
    }
}
