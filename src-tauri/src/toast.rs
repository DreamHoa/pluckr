//! 系统通知（手机互传用，只在 Windows）：收到文字弹「已复制」，收到文件弹「已收到文件」带「打开」「打开文件夹」两个按钮，出错弹一句说明。
//! 用 WinRT 的 ToastNotificationManager（和 Tauri 的通知插件同一条路）；按钮是 activationType="protocol"，点了由系统用 file:/// 地址打开，
//! 不用本软件在运行、也不用回调。失败（通知被系统关了等）只记日志，不影响收发。
//!
//! 应用标识（AUMID）用安装包的 identifier。Tauri 的安装程序不给快捷方式写 AUMID，没登记过的 AUMID 系统不显示通知，
//! 所以第一次弹之前在 HKCU\Software\Classes\AppUserModelId\<AUMID> 写上显示名（BurntToast 等的做法，不需要快捷方式、不需要管理员）。

use std::path::Path;
use std::sync::Once;

/// tauri.conf.json 的 identifier
const AUMID: &str = "io.github.dreamhoa.pluckr";

/// XML 里的特殊字符转义（放进元素内容和双引号属性都安全）
#[cfg(any(windows, test))]
fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&apos;")
}

/// 路径 → file:/// 地址：反斜杠换成斜杠，除字母数字和 `-._~/:` 外都百分号编码（空格、中文、# 等）；网络路径 `\\主机\共享` 写成 file://主机/共享
#[cfg(any(windows, test))]
fn file_url(path: &str) -> String {
    use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
    const KEEP: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'.').remove(b'_').remove(b'~').remove(b'/').remove(b':');
    let slashed = path.replace('\\', "/");
    let encoded = utf8_percent_encode(&slashed, KEEP);
    if slashed.starts_with("//") { format!("file:{encoded}") } else { format!("file:///{encoded}") }
}

#[cfg(any(windows, test))]
fn text_xml(title: &str, body: &str) -> String {
    format!("<toast><visual><binding template=\"ToastGeneric\"><text>{}</text><text>{}</text></binding></visual></toast>", esc(title), esc(body))
}

#[cfg(any(windows, test))]
fn file_xml(title: &str, name: &str, file: &str, folder: &str, open: &str, open_folder: &str) -> String {
    format!(
        "<toast><visual><binding template=\"ToastGeneric\"><text>{}</text><text>{}</text></binding></visual>\
         <actions><action content=\"{}\" activationType=\"protocol\" arguments=\"{}\"/>\
         <action content=\"{}\" activationType=\"protocol\" arguments=\"{}\"/></actions></toast>",
        esc(title),
        esc(name),
        esc(open),
        esc(&file_url(file)),
        esc(open_folder),
        esc(&file_url(folder))
    )
}

#[cfg(windows)]
pub fn text_copied(preview: &str) {
    show(&text_xml(&crate::tr!("已复制", "Copied"), preview));
}

#[cfg(windows)]
pub fn file_received(path: &Path) {
    let folder = path.parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let xml = file_xml(
        &crate::tr!("已收到文件", "File received"),
        &name,
        &path.to_string_lossy(),
        &folder,
        &crate::tr!("打开", "Open"),
        &crate::tr!("打开文件夹", "Open folder"),
    );
    show(&xml);
}

#[cfg(windows)]
pub fn failed(message: &str) {
    show(&text_xml(&crate::tr!("手机互传失败", "Phone transfer failed"), message));
}

/// 弹出一条。在单独的线程里做（WinRT 要先初始化 COM，也不让收发等它）
#[cfg(windows)]
fn show(xml: &str) {
    let xml = xml.to_string();
    let _ = std::thread::Builder::new().name("phone-toast".into()).spawn(move || {
        if let Err(e) = try_show(&xml) {
            crate::log!(Warn, "手机互传：弹通知失败：{e}");
        }
    });
}

#[cfg(windows)]
fn try_show(xml: &str) -> windows::core::Result<()> {
    use windows::core::HSTRING;
    use windows::Data::Xml::Dom::XmlDocument;
    use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
    static REGISTER: Once = Once::new();
    REGISTER.call_once(register_aumid);
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let doc = XmlDocument::new()?;
    doc.LoadXml(&HSTRING::from(xml))?;
    let toast = ToastNotification::CreateToastNotification(&doc)?;
    ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(AUMID))?.Show(&toast)
}

/// 登记应用标识的显示名（通知左上角的名字）
#[cfg(windows)]
fn register_aumid() {
    use windows::core::{w, HSTRING};
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ};
    let key = HSTRING::from(format!("Software\\Classes\\AppUserModelId\\{AUMID}"));
    let name: Vec<u16> = "Pluckr".encode_utf16().chain(std::iter::once(0)).collect();
    let r = unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &key, w!("DisplayName"), REG_SZ.0, Some(name.as_ptr().cast()), (name.len() * 2) as u32) };
    if r != ERROR_SUCCESS {
        crate::log!(Warn, "手机互传：登记通知的应用名失败（错误码 {}）", r.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_urls_encode_spaces_chinese_and_hash() {
        assert_eq!(file_url(r"C:\Users\me\Downloads\a b.jpg"), "file:///C:/Users/me/Downloads/a%20b.jpg");
        assert_eq!(file_url(r"D:\照片\#1 (a).png"), "file:///D:/%E7%85%A7%E7%89%87/%231%20%28a%29.png");
        assert_eq!(file_url(r"\\nas\share\x.txt"), "file://nas/share/x.txt");
    }

    #[test]
    fn xml_is_escaped_in_text_and_attributes() {
        let x = text_xml("已复制", "a <b> & \"c\"");
        assert!(x.contains("<text>a &lt;b&gt; &amp; &quot;c&quot;</text>"), "{x}");
        let f = file_xml("已收到文件", "a&b.txt", r"C:\x\a&b.txt", r"C:\x", "打开", "打开文件夹");
        assert!(f.contains("<text>a&amp;b.txt</text>"));
        assert!(f.contains("arguments=\"file:///C:/x/a%26b.txt\""));
        assert!(f.contains("arguments=\"file:///C:/x\""));
        assert_eq!(f.matches("activationType=\"protocol\"").count(), 2);
    }
}
