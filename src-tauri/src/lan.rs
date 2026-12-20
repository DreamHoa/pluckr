//! 本机的局域网 IPv4 地址（手机互传：插件页面上的备用地址、宣告 `电脑名.local` 用的地址），和「地址变了」的系统通知。
//! - Windows 上列网卡（GetAdaptersAddresses）挑：已连接的有线或无线网卡、私有网段、地址已可用；有网关的优先，多块时取跃点数小的（路由优先的）。
//!   不用「去外网走哪块网卡」：开着 VPN 或 Clash 这类 TUN 模式时那条路走虚拟网卡（198.18.x.x），局域网里的手机连不上。
//! - 地址变了（开机后才连上 Wi-Fi、换网、睡眠唤醒、DHCP 换地址）由系统回调通知（NotifyUnicastIpAddressChange），不轮询。

use std::net::Ipv4Addr;

/// 一块网卡上的一个候选地址
#[cfg_attr(not(windows), allow(dead_code))]
struct Candidate {
    ip: Ipv4Addr,
    /// 已连接、是有线或无线网卡、地址已可用（不是还在查重的）
    usable: bool,
    gateway: bool,
    metric: u32,
}

/// 挑地址的规则（单独拿出来，开发机上也测得了）：可用、私有网段；有网关的优先，再按跃点数
#[cfg_attr(not(windows), allow(dead_code))]
fn pick(candidates: &[Candidate]) -> Option<Ipv4Addr> {
    candidates.iter().filter(|c| c.usable && c.ip.is_private()).min_by_key(|c| (!c.gateway, c.metric)).map(|c| c.ip)
}

/// 局域网地址；没连网是 None
pub fn ipv4() -> Option<Ipv4Addr> {
    #[cfg(windows)]
    {
        pick(&win::candidates())
    }
    #[cfg(not(windows))]
    {
        // 开发机上（只有开发和测试跑）：问系统去外网走哪块网卡（UDP connect 不发包）
        let socket = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
        socket.connect("8.8.8.8:80").ok()?;
        match socket.local_addr().ok()? {
            std::net::SocketAddr::V4(a) if !a.ip().is_unspecified() && !a.ip().is_loopback() => Some(*a.ip()),
            _ => None,
        }
    }
}

#[cfg(windows)]
pub use win::watch;

#[cfg(windows)]
mod win {
    use super::Candidate;
    use std::net::Ipv4Addr;
    use std::sync::OnceLock;
    use windows::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, HANDLE, NO_ERROR};
    use windows::Win32::NetworkManagement::IpHelper::{
        GetAdaptersAddresses, NotifyUnicastIpAddressChange, GAA_FLAG_INCLUDE_GATEWAYS, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER,
        GAA_FLAG_SKIP_MULTICAST, IF_TYPE_ETHERNET_CSMACD, IF_TYPE_IEEE80211, IP_ADAPTER_ADDRESSES_LH, MIB_NOTIFICATION_TYPE, MIB_UNICASTIPADDRESS_ROW,
    };
    use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    use windows::Win32::Networking::WinSock::{IpDadStatePreferred, AF_INET, SOCKADDR_IN};

    pub(super) fn candidates() -> Vec<Candidate> {
        let flags = GAA_FLAG_INCLUDE_GATEWAYS | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
        // 一般 15 KB 够用；不够时系统告诉要多大，再来一次（网卡在这期间变多就再来）
        let mut size = 15 * 1024u32;
        let mut buf: Vec<u64> = Vec::new();
        for _ in 0..3 {
            buf = vec![0u64; (size as usize).div_ceil(8)];
            let r = unsafe { GetAdaptersAddresses(AF_INET.0 as u32, flags, None, Some(buf.as_mut_ptr().cast()), &mut size) };
            if r == NO_ERROR.0 {
                break;
            }
            if r != ERROR_BUFFER_OVERFLOW.0 {
                return Vec::new();
            }
            buf.clear();
        }
        let mut out = Vec::new();
        let mut adapter = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
        if buf.is_empty() {
            return out;
        }
        unsafe {
            while let Some(a) = adapter.as_ref() {
                let up = a.OperStatus == IfOperStatusUp && (a.IfType == IF_TYPE_ETHERNET_CSMACD || a.IfType == IF_TYPE_IEEE80211);
                let gateway = !a.FirstGatewayAddress.is_null();
                let mut unicast = a.FirstUnicastAddress;
                while let Some(u) = unicast.as_ref() {
                    let sa = u.Address.lpSockaddr as *const SOCKADDR_IN;
                    if let Some(sa) = sa.as_ref()
                        && sa.sin_family == AF_INET
                    {
                        let ip = Ipv4Addr::from(u32::from_be(sa.sin_addr.S_un.S_addr));
                        out.push(Candidate { ip, usable: up && u.DadState == IpDadStatePreferred, gateway, metric: a.Ipv4Metric });
                    }
                    unicast = u.Next;
                }
                adapter = a.Next;
            }
        }
        out
    }

    static ON_CHANGE: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();

    /// 本机 IPv4 地址有变化时调 f（在新线程里，系统的回调线程不做慢事）。整个进程只注册一次，句柄留到退出
    pub fn watch(f: impl Fn() + Send + Sync + 'static) {
        if ON_CHANGE.set(Box::new(f)).is_err() {
            return;
        }
        let mut handle = HANDLE::default();
        let r = unsafe { NotifyUnicastIpAddressChange(AF_INET, Some(changed), None, false, &mut handle) };
        if r != NO_ERROR {
            crate::log!(Warn, "监听本机地址变化失败（错误码 {}）", r.0);
        }
    }

    unsafe extern "system" fn changed(_context: *const core::ffi::c_void, _row: *const MIB_UNICASTIPADDRESS_ROW, _kind: MIB_NOTIFICATION_TYPE) {
        if let Some(f) = ON_CHANGE.get() {
            let _ = std::thread::Builder::new().name("lan-changed".into()).spawn(f);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(ip: [u8; 4], usable: bool, gateway: bool, metric: u32) -> Candidate {
        Candidate { ip: Ipv4Addr::from(ip), usable, gateway, metric }
    }

    #[test]
    fn picks_the_real_lan_address() {
        // 开着 Clash TUN：虚拟网卡 198.18.0.1 有网关、跃点数最小，但不是私有网段
        let wifi = c([192, 168, 1, 8], true, true, 35);
        assert_eq!(pick(&[c([198, 18, 0, 1], true, true, 1), wifi]), Some(Ipv4Addr::new(192, 168, 1, 8)));
        // Hyper-V、WSL 的虚拟交换机：私有网段但没有网关，排在有网关的后面
        let wifi = c([192, 168, 1, 8], true, true, 35);
        assert_eq!(pick(&[c([172, 22, 0, 1], true, false, 5), wifi]), Some(Ipv4Addr::new(192, 168, 1, 8)));
        // 有线和无线都连着：取跃点数小的
        assert_eq!(pick(&[c([192, 168, 1, 8], true, true, 35), c([10, 0, 0, 5], true, true, 25)]), Some(Ipv4Addr::new(10, 0, 0, 5)));
        // 没连上的网卡、还在查重的地址、自动配置的 169.254 不要；只有没网关的局域网（直连网线）也行
        assert_eq!(pick(&[c([192, 168, 1, 8], false, true, 1), c([169, 254, 3, 4], true, false, 1)]), None);
        assert_eq!(pick(&[c([192, 168, 137, 1], true, false, 10)]), Some(Ipv4Addr::new(192, 168, 137, 1)));
        assert_eq!(pick(&[]), None);
    }
}
