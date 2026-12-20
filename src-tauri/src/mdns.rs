//! 在局域网里宣告电脑名（手机互传用，只在 Windows）：系统自带的 DNS-SD（DnsServiceRegister，Windows 10 1809 起有），不装 Bonjour。
//! 登记服务 `<名>._pluckr._tcp.local`（主机 `<名>.local`、端口、IPv4），安卓 App 用 NSD 找 `_pluckr._tcp`；
//! 主机名同时让 `<名>.local` 能解析（安卓 12 起的系统解析器认 mDNS）。
//! 失败只记日志（插件页面照样显示 IP，手机可以手动填）。

use std::net::Ipv4Addr;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Duration;
use windows::core::PCWSTR;
use windows::Win32::NetworkManagement::Dns::{
    DnsServiceConstructInstance, DnsServiceDeRegister, DnsServiceFreeInstance, DnsServiceRegister, DNS_SERVICE_INSTANCE, DNS_SERVICE_REGISTER_REQUEST,
};

/// winerror.h 的 DNS_REQUEST_PENDING：登记、撤销都是异步的，先回这个，结果稍后在回调里
const DNS_REQUEST_PENDING: u32 = 9506;
/// DNS_QUERY_REQUEST_VERSION1
const REQUEST_VERSION1: u32 = 1;
const SERVICE: &str = "_pluckr._tcp.local";
/// 等登记、撤销的回调最多多久
const WAIT: Duration = Duration::from_secs(3);

/// 回调里带回来的上下文：这一次（登记或撤销）的完成通知。每次调用各用各的，迟到的登记回调不会被当成撤销完成。
/// 所有权交给回调（Box::into_raw，回调里 Box::from_raw 收回、发完放掉）：等的一方收到通知就会往下走、放掉自己的东西，
/// 要是通道归等的一方，回调线程可能还在 send 里就被释放了
type Done = Sender<u32>;

unsafe extern "system" fn done(status: u32, context: *const core::ffi::c_void, instance: *const DNS_SERVICE_INSTANCE) {
    crate::log!(Debug, "手机互传：电脑名宣告回调，状态 {status}");
    unsafe {
        // 系统传回的实例要自己释放（微软文档 DNS_SERVICE_REGISTER_COMPLETE）
        if !instance.is_null() {
            DnsServiceFreeInstance(instance as *mut _);
        }
        if !context.is_null() {
            let tx = Box::from_raw(context as *mut Done);
            let _ = tx.send(status);
        }
    }
}

/// 一份交给回调的完成通知：（传给系统的指针，等结果的一头）
fn completion() -> (*mut core::ffi::c_void, Receiver<u32>) {
    let (tx, rx) = channel();
    (Box::into_raw(Box::new(tx)) as *mut _, rx)
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// 一次宣告；丢掉它就撤销
pub struct Announcement(Option<Registered>);

/// 系统异步用到的东西：请求和里面的实例，要活到撤销的回调来过
struct Registered {
    request: Box<DNS_SERVICE_REGISTER_REQUEST>,
    /// 登记的回调来过、说成功了；false = 等了 3 秒没回音（不知道系统还用不用这些，撤销时不碰）
    confirmed: bool,
}

// 里面的指针只在创建和撤销时用，不跨线程同时访问
unsafe impl Send for Announcement {}

/// 宣告，等系统回话（一般几毫秒）。没有 IP、系统不支持、登记失败返回 None（只记日志；插件页面照样显示 IP，手机可以手动填），
/// 调用方在地址再有变化时重试
pub fn announce(name: &str, ip: Option<Ipv4Addr>, port: u16) -> Option<Announcement> {
    let Some(ip) = ip else {
        crate::log!(Info, "手机互传：没有局域网地址，不宣告电脑名");
        return None;
    };
    let (instance_name, host) = (wide(&format!("{name}.{SERVICE}")), wide(&format!("{name}.local")));
    // IP4_ADDRESS：四个字节按 a.b.c.d 顺序放在内存里
    let ip4 = u32::from_ne_bytes(ip.octets());
    unsafe {
        let instance = DnsServiceConstructInstance(
            PCWSTR(instance_name.as_ptr()),
            PCWSTR(host.as_ptr()),
            Some(&ip4),
            None,
            port,
            0,
            0,
            0,
            std::ptr::null(),
            std::ptr::null(),
        );
        if instance.is_null() {
            crate::log!(Warn, "手机互传：电脑名宣告失败：建不出服务实例");
            return None;
        }
        let (context, registered) = completion();
        let request = Box::new(DNS_SERVICE_REGISTER_REQUEST {
            Version: REQUEST_VERSION1,
            pServiceInstance: instance,
            pRegisterCompletionCallback: Some(done),
            pQueryContext: context,
            ..Default::default()
        });
        let code = DnsServiceRegister(&*request, None);
        if code != DNS_REQUEST_PENDING {
            // 没受理就不会有回调：上下文自己收回
            drop(Box::from_raw(context as *mut Done));
            crate::log!(Warn, "手机互传：电脑名宣告失败（错误码 {code}）");
            DnsServiceFreeInstance(instance);
            return None;
        }
        match registered.recv_timeout(WAIT) {
            Ok(0) => {
                crate::log!(Info, "手机互传：宣告电脑名 {name}.local（{ip}:{port}）");
                Some(Announcement(Some(Registered { request, confirmed: true })))
            }
            Ok(status) => {
                crate::log!(Warn, "手机互传：电脑名宣告失败（状态 {status}），本机地址再有变化时重试");
                DnsServiceFreeInstance(instance);
                None
            }
            Err(_) => {
                crate::log!(Warn, "手机互传：电脑名宣告一直没有回音");
                Some(Announcement(Some(Registered { request, confirmed: false })))
            }
        }
    }
}

impl Drop for Announcement {
    fn drop(&mut self) {
        let Some(r) = self.0.take() else { return };
        // 登记没回过音的不撤销、不放：漏一小块内存，总比放掉系统还在用的东西强
        if !r.confirmed {
            crate::log!(Warn, "手机互传：电脑名宣告一直没有回音，不撤销");
            std::mem::forget(r);
            return;
        }
        let (context, rx) = completion();
        let request = Box::new(DNS_SERVICE_REGISTER_REQUEST { pQueryContext: context, ..*r.request });
        if unsafe { DnsServiceDeRegister(&*request, None) } != DNS_REQUEST_PENDING {
            drop(unsafe { Box::from_raw(context as *mut Done) });
        } else if rx.recv_timeout(WAIT).is_err() {
            crate::log!(Warn, "手机互传：撤销电脑名宣告没有回音");
            std::mem::forget((r, request));
            return;
        }
        unsafe { DnsServiceFreeInstance(r.request.pServiceInstance) };
        crate::log!(Info, "手机互传：已撤销电脑名宣告");
    }
}
