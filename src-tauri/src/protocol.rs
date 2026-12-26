//! plugin:// 协议：把插件文件夹里的文件交给插件 iframe，并往网页里插入宿主接口脚本。
//! 每个插件一个主机名 = 一个网页的「源」，各插件的 localStorage、IndexedDB 互不相通（删插件时按源清掉，见 lib.rs）：
//! 地址形如 plugin://<id>.localhost/<文件>；Windows 上是 http://plugin.<id>.localhost/<文件>
//! （Tauri 底层 wry 拦下所有 http://plugin. 开头的地址，还原成 plugin://<id>.localhost/… 交给这里）。
//! 网页里拼地址的只有 src/FeatureIcon.svelte 的 pluginUrl。
//! 地址以 `__data__/` 开头的是插件自己的数据文件夹 data/<id>/（helper.files 管的那个），插件页面能直接 <img src="__data__/assets/a.png">，
//! 图片不经过网页内存；插件文件夹里叫 `__data__` 的东西因此访问不到。
//! 认「按范围读」（请求头 Range: bytes=起-止，回 206）：插件可以把很多小数据打成一个大文件、用到哪段读哪段，
//! 不用拆成几千个小文件（翻译插件的词典 dict.pack 就是这样，见 plugins/translate/lib/dict.js）。

use crate::files::Files;
use crate::plugins::{is_safe_relative, valid_id};
use std::borrow::Cow;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use tauri::http::header::{ACCEPT_RANGES, CONTENT_RANGE, CONTENT_TYPE, RANGE};
use tauri::http::{Request, Response, StatusCode};

/// 插件页面里的 window.helper：用 postMessage 请父页面（面板或插件独立窗口，src/bridge.js）代为调用宿主接口。
/// 前面是基座的样子（颜色变量和默认样式，和面板共用 src/theme.css 这一份）。
/// Esc、Ctrl+D：插件自己没拦（没 preventDefault）、也不是输入法在选字，就告诉面板：Esc 照面板自己的 Esc 处理，
/// Ctrl+D = 分离成独立窗口（见 plugin_window.rs）。
/// 等这次按键分发完（setTimeout）再看，插件在 window 上后注册的监听也来得及拦。
/// 页面要被关掉前父页面发 out：跑完插件用 onPluginOut 登记的（可以是 async，出错也算跑完）再回 outDone，父页面这才卸掉（见 bridge.js 的 leave）。
/// 插件设置窗口点「保存」时父页面发 save：跑完插件用 onSave 登记的（可以是 async），回 saveDone；有一个出错就带上 error（它的说明），
/// 父页面据此提示保存失败（见 bridge.js 的 savePage）。
/// 分离成独立窗口前父页面发 detach：插件用 onDetach 登记的函数返回要带到新窗口的东西（能转成 JSON 的值），回 detachDone 带上它；
/// 新窗口打开时放在 onEnter 的 state 里交还（只在内存里传，不写硬盘，见 bridge.js 的 detachState）。
/// fetchStream：父页面在最后的答复之前，先用同一个 id 发若干条带 chunk 的消息，每条交给调用时给的 onChunk。
/// helper.lang：打开页面时的界面语言（"zh" / "en"），见 sdk()。
/// helper.confirm：确认气泡，和基座页面同一份 src/popup.js（放在自己的作用域里，去掉 export 见 sdk()）。
/// helper.copyButton、helper.copyOnClick：复制的统一做法，src/copy.js，同样放在自己的作用域里。
/// helper.fileSearch.iconUrl：文件图标的 fileicon 地址（lib.rs 注册），按插件页面自己的地址认 Windows（http://）还是别的系统，
/// 和面板里 src/FeatureIcon.svelte 用 convertFileSrc 拼出来的一样。
/// 接口说明只写在 docs/plugin-format.md。
const SDK: &str = concat!(
    "<style>",
    include_str!("../../src/theme.css"),
    "</style>",
    "<script>(()=>{const popup=(()=>{",
    include_str!("../../src/popup.js"),
    "\nreturn {confirmPopup};})();const copy=(()=>{",
    include_str!("../../src/copy.js"),
    "\nreturn {copyButton,copyOnClick};})();",
    r#"let seq=0;const pending=new Map();let enterCb=null,lastEnter=null,detachCb=null;const outCbs=[],saveCbs=[];
window.addEventListener("message",(e)=>{if(e.source!==window.parent)return;const m=e.data;if(!m||m.__helper!==1)return;
if(m.event==="enter"){lastEnter=m.payload;if(enterCb)enterCb(lastEnter);return;}
if(m.event==="out"){Promise.allSettled(outCbs.map(async(cb)=>cb())).then(()=>window.parent.postMessage({__helper:1,event:"outDone"},"*"));return;}
if(m.event==="save"){Promise.all(saveCbs.map(async(cb)=>cb())).then(()=>({}),(err)=>({error:String(err?.message??err)})).then((r)=>window.parent.postMessage({__helper:1,event:"saveDone",...r},"*"));return;}
if(m.event==="detach"){Promise.resolve().then(()=>detachCb?detachCb():null).catch(()=>null).then((state)=>window.parent.postMessage({__helper:1,event:"detachDone",state:state??null},"*"));return;}
if(!pending.has(m.id))return;const p=pending.get(m.id);if("chunk" in m){p.onChunk?.(m.chunk);return;}pending.delete(m.id);
m.ok?p.resolve(m.result):p.reject(new Error(m.error));});
const call=(method,args={},onChunk)=>new Promise((resolve,reject)=>{const id=++seq;pending.set(id,{resolve,reject,onChunk});
window.parent.postMessage({__helper:1,id,method,args},"*");});
document.documentElement.lang="__PLUCKR_LANG__";window.helper={lang:"__PLUCKR_LANG__",confirm:(anchor,opts)=>popup.confirmPopup(anchor,opts),copyButton:copy.copyButton,copyOnClick:copy.copyOnClick,onEnter:(cb)=>{enterCb=cb;if(lastEnter)cb(lastEnter);},onPluginOut:(cb)=>{outCbs.push(cb);},onSave:(cb)=>{saveCbs.push(cb);},onDetach:(cb)=>{detachCb=cb;},
readClipboard:()=>call("readClipboard"),copyText:(text)=>call("copyText",{text}),pasteText:(text)=>call("pasteText",{text}),
hideMainWindow:()=>call("hideMainWindow"),outPlugin:()=>call("outPlugin"),setHeight:(height)=>call("setHeight",{height}),
getSettings:()=>call("getSettings"),getFeatures:()=>call("getFeatures"),setFeatures:(features)=>call("setFeatures",{features}),openSettings:()=>call("openSettings"),scrollMode:()=>call("scrollMode"),openUrl:(url)=>call("openUrl",{url}),openPath:(path)=>call("openPath",{path}),fetch:(url,options={})=>call("fetch",{...options,url}),fetchStream:(url,options,onChunk)=>call("fetchStream",{...options,url},onChunk),
db:{get:(key)=>call("dbGet",{key}),set:(key,value)=>call("dbSet",{key,value}),remove:(key)=>call("dbRemove",{key})},
files:{list:(o={})=>call("filesList",{dir:o.dir??"",withText:!!o.withText}),read:(name)=>call("filesRead",{name}),write:(name,text,o)=>call("filesWrite",o?.create?{name,text,create:true}:{name,text}),writeBytes:(name,data)=>call("filesWriteBytes",{name,data}),copyIn:(path,name)=>call("filesCopyIn",{path,name}),copyOut:(name,path)=>call("filesCopyOut",{name,path}),url:(name)=>"/__data__/"+name.split("/").map(encodeURIComponent).join("/"),rename:(from,to)=>call("filesRename",{from,to}),trash:(name)=>call("filesTrash",{name}),remove:(name)=>call("filesRemove",{name}),reveal:(name="")=>call("filesReveal",{name})},
fileSearch:{search:(o={})=>call("fileSearch",{query:o.query??"",type:o.type??"all",sort:o.sort??"modified",offset:o.offset??0}),status:()=>call("fileSearchStatus"),repair:()=>call("fileSearchRepair"),open:(path,how="open")=>call("fileSearchOpen",{path,how}),iconUrl:(path)=>(location.protocol==="http:"?"http://fileicon.localhost/":"fileicon://localhost/")+encodeURIComponent(path)},
phoneStatus:()=>call("phoneStatus"),
saveFile:(o={})=>call("saveFile",{name:o.name??"",text:o.text??"",filters:o.filters??[]}),openFile:(o={})=>call("openFile",{filters:o.filters??[],multiple:!!o.multiple})};
window.addEventListener("keydown",(e)=>{if(e.isComposing)return;
const m=e.key==="Escape"?"escape":e.ctrlKey&&!e.altKey&&!e.shiftKey&&!e.metaKey&&e.code==="KeyD"?"detach":null;if(!m)return;
setTimeout(()=>{if(!e.defaultPrevented)call(m).catch(()=>{});});});})();</script>"#
);

/// 插件数据文件夹的地址前缀（见文件开头）
const DATA_PREFIX: &str = "__data__/";

/// dir_of：插件 id → 它的文件夹（自带插件在安装目录，导入的在数据文件夹）；不是已装的插件返回 None。
/// data_root：各插件数据文件夹的上一层（data/），`__data__/` 开头的地址从 data_root/<id>/ 读
pub fn serve(dir_of: impl Fn(&str) -> Option<PathBuf>, data_root: &Path, request: &Request<Vec<u8>>) -> Response<Cow<'static, [u8]>> {
    let host = request.uri().host().unwrap_or_default();
    let id = host.strip_suffix(".localhost").unwrap_or_default();
    let path = percent_decode(request.uri().path());
    let file = path.trim_start_matches('/');
    if !valid_id(id) || !is_safe_relative(file) {
        return not_found();
    }
    let Some(dir) = dir_of(id) else {
        return not_found();
    };
    // 数据文件夹里的是插件存的东西，不是插件页面，网页也不插入宿主接口脚本。
    // 去掉前缀后剩下的要重新查：「__data__//x」「__data__/C:/x」整段看是相对路径，剩下的却是绝对路径
    let (path, page) = match file.strip_prefix(DATA_PREFIX) {
        Some(rest) => match Files::new(data_root, id).locate(rest) {
            Some(path) => (path, false),
            None => return not_found(),
        },
        None => (dir.join(file), true),
    };
    let mime = mime_of(file);
    let inject = page && mime.starts_with("text/html");
    // 网页要插入宿主接口脚本，总是整个给；别的文件带了能认的 Range 就只读那一段
    let range = request.headers().get(RANGE).and_then(|v| v.to_str().ok()).and_then(parse_range);
    if let (Some(range), false) = (range, inject) {
        return serve_range(&path, range, mime);
    }
    let Ok(bytes) = std::fs::read(&path) else {
        return not_found();
    };
    let body = if inject {
        inject_sdk(&String::from_utf8_lossy(&bytes)).into_bytes()
    } else {
        bytes
    };
    Response::builder()
        .header(CONTENT_TYPE, mime)
        .body(Cow::Owned(body))
        .unwrap()
}

/// 「bytes=起-止」或「bytes=起-」→ (第一个字节, 最后一个字节（没写就是到文件末尾）)。
/// 只认这两种写法；别的（好几段、「最后 N 个字节」）返回 None，照常回整个文件（HTTP 允许不理 Range）
fn parse_range(header: &str) -> Option<(u64, Option<u64>)> {
    let (first, last) = header.trim().strip_prefix("bytes=")?.split_once('-')?;
    let first = first.trim().parse().ok()?;
    let last = match last.trim() {
        "" => None,
        n => Some(n.parse().ok()?),
    };
    Some((first, last))
}

/// 只读文件的一段，回 206。范围不在文件里（起点超出、止在起之前）回 416；止超出文件末尾的收到末尾（HTTP 的规矩）
fn serve_range(path: &Path, (first, last): (u64, Option<u64>), mime: &'static str) -> Response<Cow<'static, [u8]>> {
    let Ok(mut f) = std::fs::File::open(path) else {
        return not_found();
    };
    let Ok(total) = f.metadata().map(|m| m.len()) else {
        return not_found();
    };
    let last = last.unwrap_or(u64::MAX).min(total.saturating_sub(1));
    if first >= total || first > last {
        return Response::builder()
            .status(StatusCode::RANGE_NOT_SATISFIABLE)
            .header(CONTENT_RANGE, format!("bytes */{total}"))
            .body(Cow::Borrowed(&b""[..]))
            .unwrap();
    }
    let mut body = vec![0u8; (last - first + 1) as usize];
    if f.seek(SeekFrom::Start(first)).is_err() || f.read_exact(&mut body).is_err() {
        return not_found();
    }
    Response::builder()
        .status(StatusCode::PARTIAL_CONTENT)
        .header(CONTENT_TYPE, mime)
        .header(ACCEPT_RANGES, "bytes")
        .header(CONTENT_RANGE, format!("bytes {first}-{last}/{total}"))
        .body(Cow::Owned(body))
        .unwrap()
}

fn not_found() -> Response<Cow<'static, [u8]>> {
    Response::builder()
        .status(StatusCode::NOT_FOUND)
        .body(Cow::Borrowed(&b""[..]))
        .unwrap()
}

/// 插在 <head> 之后（让插件自己的脚本一开始就能用 window.helper）；没有 <head> 就放最前面
pub fn inject_sdk(html: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let mut from = 0;
    while let Some(i) = lower[from..].find("<head") {
        let start = from + i;
        let after = lower.as_bytes().get(start + 5).copied();
        if matches!(after, Some(b'>') | Some(b' ') | Some(b'\t') | Some(b'\n') | Some(b'\r'))
            && let Some(end) = lower[start..].find('>')
        {
            let at = start + end + 1;
            return format!("{}{}{}", &html[..at], sdk(), &html[at..]);
        }
        from = start + 5;
    }
    format!("{}{html}", sdk())
}

/// SDK 里填上当前界面语言（helper.lang，插件按它挑自己页面上的字；页面的 lang 属性也跟着，中文字体选得对）；
/// popup.js、copy.js 是模块的写法，塞进普通脚本前去掉 export
fn sdk() -> String {
    SDK.replace("__PLUCKR_LANG__", crate::i18n::lang()).replace("export function ", "function ")
}

pub(crate) fn percent_decode(s: &str) -> String {
    percent_encoding::percent_decode_str(s).decode_utf8_lossy().into_owned()
}

fn mime_of(file: &str) -> &'static str {
    let ext = Path::new(file)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json",
        "txt" => "text/plain; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "wasm" => "application/wasm",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn inject_after_head_tag() {
        let out = inject_sdk("<html><HEAD lang=x><title>t</title></HEAD><body></body></html>");
        assert!(out.starts_with(&format!("<html><HEAD lang=x>{}<title>", sdk())));
        assert!(out.contains(r#"window.helper={lang:"zh","#), "填上了界面语言");
        assert!(out.contains("function confirmPopup(") && !out.contains("export function"), "确认气泡塞进来了，export 去掉了（普通脚本里有 export 整段都不运行）");
    }

    #[test]
    fn inject_skips_header_tag_and_falls_back_to_front() {
        // 干扰数据：<header> 以 <head 开头但不是 <head>
        let out = inject_sdk("<body><header>x</header></body>");
        assert_eq!(out, format!("{}<body><header>x</header></body>", sdk()));
    }

    #[test]
    fn percent_decoding() {
        assert_eq!(percent_decode("/a/%E4%B8%AD.html"), "/a/中.html");
        assert_eq!(percent_decode("/a%2"), "/a%2");
        assert_eq!(percent_decode("/a%zz"), "/a%zz");
        assert_eq!(percent_decode("/a%+1"), "/a%+1");
    }

    #[test]
    fn serve_reads_plugin_files_and_blocks_escape() {
        let root = std::env::temp_dir().join(format!("pluckr-proto-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("demo")).unwrap();
        fs::write(root.join("demo/index.html"), "<head></head>").unwrap();
        fs::write(root.join("demo/a.js"), "1").unwrap();
        fs::write(root.join("secret.txt"), "s").unwrap();

        // 只认已装的插件 demo；它的文件夹由调用方给（自带插件和导入的不在同一个地方）
        let dir_of = |id: &str| (id == "demo").then(|| root.join("demo"));
        let data = root.join("data");
        let get = |uri: &str| serve(dir_of, &data, &Request::builder().uri(uri).body(Vec::new()).unwrap());

        let html = get("plugin://demo.localhost/index.html");
        assert_eq!(html.status(), StatusCode::OK);
        let page = String::from_utf8_lossy(html.body()).into_owned();
        assert!(page.contains("window.helper"));
        assert!(page.contains("--pk-accent"), "基座的样式也注入了");

        let js = get("plugin://demo.localhost/a.js");
        assert_eq!(js.body().as_ref(), b"1");
        assert!(js.headers()[CONTENT_TYPE].to_str().unwrap().starts_with("text/javascript"));

        // 干扰数据：想用 .. 或编码过的 .. 跳出插件文件夹；旧的「id 在路径里」写法；主机名不是 <id>.localhost
        assert_eq!(get("plugin://demo.localhost/../secret.txt").status(), StatusCode::NOT_FOUND);
        assert_eq!(get("plugin://demo.localhost/%2E%2E/secret.txt").status(), StatusCode::NOT_FOUND);
        assert_eq!(get("plugin://demo.localhost/missing.js").status(), StatusCode::NOT_FOUND);
        assert_eq!(get("plugin://localhost/demo/a.js").status(), StatusCode::NOT_FOUND);
        assert_eq!(get("plugin://demo/a.js").status(), StatusCode::NOT_FOUND);
        assert_eq!(get("plugin://demo.localhost.evil/a.js").status(), StatusCode::NOT_FOUND);
        assert_eq!(get("plugin://x.demo.localhost/a.js").status(), StatusCode::NOT_FOUND);
        // 干扰数据：合法的 id 但不是已装的插件
        fs::create_dir_all(root.join("other")).unwrap();
        fs::write(root.join("other/a.js"), "2").unwrap();
        assert_eq!(get("plugin://other.localhost/a.js").status(), StatusCode::NOT_FOUND);

        // __data__/ 读的是插件自己的数据文件夹 data/demo/，网页不插入宿主接口脚本
        fs::create_dir_all(data.join("demo/assets")).unwrap();
        fs::create_dir_all(data.join("other")).unwrap();
        fs::write(data.join("demo/assets/图 1.png"), "png").unwrap();
        fs::write(data.join("demo/x.html"), "<head></head>").unwrap();
        fs::write(data.join("other/b.png"), "b").unwrap();
        fs::write(root.join("data/top.png"), "t").unwrap();
        let img = get("plugin://demo.localhost/__data__/assets/%E5%9B%BE%201.png");
        assert_eq!(img.body().as_ref(), b"png");
        assert_eq!(img.headers()[CONTENT_TYPE], "image/png");
        assert_eq!(get("plugin://demo.localhost/__data__/x.html").body().as_ref(), b"<head></head>");
        assert_eq!(get("plugin://demo.localhost/assets/%E5%9B%BE%201.png").status(), StatusCode::NOT_FOUND, "不带前缀读的是插件文件夹");
        // 用户自己放进来的子文件夹比 helper.files 能写的（4 段）深，照样能读
        fs::create_dir_all(data.join("demo/assets/a/b/c")).unwrap();
        fs::write(data.join("demo/assets/a/b/c/d.png"), "deep").unwrap();
        assert_eq!(get("plugin://demo.localhost/__data__/assets/a/b/c/d.png").body().as_ref(), b"deep");
        // 干扰数据：跳到别的插件的数据、data/ 本身；没装的插件
        assert_eq!(get("plugin://demo.localhost/__data__/../other/b.png").status(), StatusCode::NOT_FOUND);
        assert_eq!(get("plugin://demo.localhost/__data__/%2E%2E/top.png").status(), StatusCode::NOT_FOUND);
        // 干扰数据：前缀后面多出斜杠、带盘符，去掉前缀后剩下的成了绝对路径
        let outside = root.join("secret.txt");
        for bad in [format!("/{}", outside.display()), "//server/share/x.png".into(), "C:/Windows/win.ini".into(), "assets/con.png".into(), String::new()] {
            let uri = format!("plugin://demo.localhost/__data__/{bad}");
            assert_eq!(get(&uri).status(), StatusCode::NOT_FOUND, "{uri}");
        }
        assert_eq!(get("plugin://other.localhost/__data__/b.png").status(), StatusCode::NOT_FOUND);

        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn serve_reads_only_the_requested_range() {
        let root = std::env::temp_dir().join(format!("pluckr-proto-range-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("data.pack"), "0123456789").unwrap();
        fs::write(root.join("index.html"), "<head></head>0123456789").unwrap();
        let dir_of = |_: &str| Some(root.clone());
        let get = |file: &str, range: &str| {
            let request = Request::builder().uri(format!("plugin://demo.localhost/{file}")).header(RANGE, range);
            serve(dir_of, &root, &request.body(Vec::new()).unwrap())
        };
        let part = |range: &str| {
            let r = get("data.pack", range);
            let content_range = r.headers().get(CONTENT_RANGE).map(|v| v.to_str().unwrap().to_string());
            (r.status().as_u16(), String::from_utf8_lossy(r.body()).into_owned(), content_range)
        };
        let ok = |body: &str, range: &str| (206, body.to_string(), Some(format!("bytes {range}/10")));

        assert_eq!(part("bytes=2-5"), ok("2345", "2-5"));
        // 干扰数据：两头各差一个字节
        assert_eq!(part("bytes=3-5"), ok("345", "3-5"));
        assert_eq!(part("bytes=2-4"), ok("234", "2-4"));
        assert_eq!(part("bytes=0-0"), ok("0", "0-0"));
        assert_eq!(part("bytes=9-9"), ok("9", "9-9"));
        // 没写止、止超出末尾：到文件末尾
        assert_eq!(part("bytes=7-"), ok("789", "7-9"));
        assert_eq!(part("bytes=7-99"), ok("789", "7-9"));
        // 范围不在文件里
        assert_eq!(part("bytes=10-12"), (416, String::new(), Some("bytes */10".into())));
        assert_eq!(part("bytes=5-4"), (416, String::new(), Some("bytes */10".into())));
        // 不认的写法照常回整个文件
        for odd in ["bytes=-3", "bytes=0-1,4-5", "items=0-1", "bytes=a-b"] {
            assert_eq!(part(odd), (200, "0123456789".into(), None), "{odd}");
        }
        assert_eq!(get("missing.pack", "bytes=0-1").status(), StatusCode::NOT_FOUND);
        // 网页总是整个给（要插入宿主接口脚本）
        let html = get("index.html", "bytes=0-3");
        assert_eq!(html.status(), StatusCode::OK);
        assert!(String::from_utf8_lossy(html.body()).contains("window.helper"));

        fs::remove_dir_all(&root).unwrap();
    }
}
