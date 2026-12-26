//! Windows 網路 API：取代 ping.exe、route.exe、netsh.exe
use std::ffi::c_void;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, ERROR_INSUFFICIENT_BUFFER, INVALID_HANDLE_VALUE};
use windows_sys::Win32::NetworkManagement::IpHelper::*;
use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6, AF_UNSPEC, SOCKADDR_IN, SOCKADDR_IN6};

pub const MOBILE: bool = false;
pub use crate::voice::{say, stop as hush, try_say, voices};
pub fn metered() -> bool { false }
pub fn online() -> bool { true }
pub fn wait_active() {}
pub fn pause(d: std::time::Duration) { std::thread::sleep(d); }

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Echo {
    pub ip: Ipv4Addr,
    pub ms: u32,
    /// 目的地本身的回應；否則是中途節點
    pub end: bool,
}
/// 送出一個 ICMP 回應要求；逾時回傳 None。
/// 逾時至少 1 秒：Windows 在更短的設定下，會把每個控制代碼的第一個遠端回應當成逾時
pub fn echo(ip: Ipv4Addr, ttl: u8, timeout: u32) -> Option<Echo> {
    unsafe {
        let timeout = timeout.max(1000);
        let h = IcmpCreateFile();
        if h == INVALID_HANDLE_VALUE { return None; }
        let data = [0x61u8; 32];
        let opt = IP_OPTION_INFORMATION { Ttl: ttl, Tos: 0, Flags: 0, OptionsSize: 0, OptionsData: null_mut() };
        let mut buf = [0u64; 32]; // 對齊並容納回應、資料與 ICMP 錯誤
        let n = IcmpSendEcho(h, u32::from_ne_bytes(ip.octets()), data.as_ptr() as *const c_void, 32, &opt, buf.as_mut_ptr() as *mut c_void, 256, timeout);
        IcmpCloseHandle(h);
        if n == 0 { return None; }
        let r = &*(buf.as_ptr() as *const ICMP_ECHO_REPLY);
        let from = Ipv4Addr::from(r.Address.to_ne_bytes());
        if from.is_unspecified() || r.Status == IP_REQ_TIMED_OUT { return None; }
        Some(Echo { ip: from, ms: r.RoundTripTime.max(1), end: r.Status == IP_SUCCESS })
    }
}

pub fn default_gateway() -> Option<Ipv4Addr> {
    unsafe {
        let mut size = 0u32;
        if GetIpForwardTable(null_mut(), &mut size, 0) != ERROR_INSUFFICIENT_BUFFER { return None; }
        size += 1024;
        let mut buf = vec![0u32; size as usize / 4 + 1];
        let t = buf.as_mut_ptr() as *mut MIB_IPFORWARDTABLE;
        if GetIpForwardTable(t, &mut size, 0) != 0 { return None; }
        let rows = std::slice::from_raw_parts((*t).table.as_ptr(), (*t).dwNumEntries as usize);
        rows.iter().filter(|r| r.dwForwardDest == 0 && r.dwForwardMask == 0 && r.dwForwardNextHop != 0)
            .min_by_key(|r| r.dwForwardMetric1).map(|r| Ipv4Addr::from(r.dwForwardNextHop.to_ne_bytes()))
    }
}

/// 系統設定的 DNS，依介面優先順序
pub fn system_resolvers() -> Vec<String> {
    unsafe {
        let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_UNICAST;
        let mut size = 32_768u32;
        let mut buf: Vec<u64>;
        loop {
            buf = vec![0u64; size as usize / 8 + 1];
            match GetAdaptersAddresses(AF_UNSPEC as u32, flags, null(), buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH, &mut size) {
                0 => break,
                ERROR_BUFFER_OVERFLOW => continue,
                _ => return vec![],
            }
        }
        let (mut out, mut p) = (Vec::<(u32, String)>::new(), buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH);
        while !p.is_null() {
            let a = &*p;
            let mut d = if a.OperStatus == 1 { a.FirstDnsServerAddress } else { null_mut() };
            while !d.is_null() {
                let sa = (*d).Address.lpSockaddr;
                if !sa.is_null() {
                    if (*sa).sa_family == AF_INET {
                        let ip = Ipv4Addr::from((*(sa as *const SOCKADDR_IN)).sin_addr.S_un.S_addr.to_ne_bytes());
                        out.push((a.Ipv4Metric, ip.to_string()));
                    } else if (*sa).sa_family == AF_INET6 {
                        let s = &*(sa as *const SOCKADDR_IN6);
                        let (ip, scope) = (Ipv6Addr::from(s.sin6_addr.u.Byte), s.Anonymous.sin6_scope_id);
                        // fec0:0:0:ffff:: 是 Windows 填的預設值，不是真的伺服器
                        if ip.segments()[..4] != [0xfec0, 0, 0, 0xffff] { out.push((a.Ipv6Metric, if scope != 0 { format!("{ip}%{scope}") } else { ip.to_string() })); }
                    }
                }
                d = (*d).Next;
            }
            p = a.Next;
        }
        out.sort_by_key(|x| x.0);
        let mut seen = vec![];
        for (_, ip) in out { if !seen.contains(&ip) { seen.push(ip); } }
        seen
    }
}

pub struct Counters { pub name: String, pub rx: u64, pub tx: u64 }
/// 對外連線所用網路介面的累計位元組
pub fn read_counters() -> Option<Counters> {
    unsafe {
        let mut row: MIB_IF_ROW2 = std::mem::zeroed();
        if GetBestInterface(u32::from_ne_bytes([1, 1, 1, 1]), &mut row.InterfaceIndex) != 0 || GetIfEntry2(&mut row) != 0 { return None; }
        let n = row.Alias.iter().position(|c| *c == 0).unwrap_or(row.Alias.len());
        Some(Counters { name: String::from_utf16_lossy(&row.Alias[..n]), rx: row.InOctets, tx: row.OutOctets })
    }
}
