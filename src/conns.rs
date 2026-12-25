//! 這台電腦上各程式目前的對外連線；只讀取系統的連線表，不看內容，也不需要系統管理員權限
use std::collections::{BTreeMap, HashMap};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use crate::udp::{Flow, Talk};
use windows_sys::Win32::Foundation::{CloseHandle, ERROR_INSUFFICIENT_BUFFER, INVALID_HANDLE_VALUE};
use windows_sys::Win32::NetworkManagement::IpHelper::*;
use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6};
use windows_sys::Win32::System::Diagnostics::ToolHelp::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Conn { pub pid: u32, pub ip: IpAddr, pub port: u16, pub open: bool }
pub fn public(ip: &IpAddr) -> bool {
    match ip { IpAddr::V4(a) => crate::routes::is_public(&a.to_string()), IpAddr::V6(a) => a.segments()[0] & 0xe000 == 0x2000 }
}
/// 同一個程式連到同一位址與連接埠的連線合併計算；open 為已連上的數量
#[derive(Clone, Debug, PartialEq)]
pub struct Peer { pub ip: IpAddr, pub port: u16, pub n: usize, pub open: usize, pub udp: Option<Load>, /** 程式送出後到收到回應的時間（毫秒） */ pub reply: Option<u32> }
/// UDP 的累計與每秒資料量（位元組）
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Load { pub total: u64, pub rate: u64 }
#[derive(Clone, Debug, PartialEq)]
pub struct Program { pub name: String, pub pids: usize, pub peers: Vec<Peer> }

/// 讀取期間連線可能增加，空間不足時放大重試
fn table(family: u16) -> Vec<u64> {
    let mut size = 0u32;
    for _ in 0..5 {
        let mut buf = vec![0u64; size as usize / 8 + 1];
        let r = unsafe { GetExtendedTcpTable(buf.as_mut_ptr().cast(), &mut size, 0, family as u32, TCP_TABLE_OWNER_PID_CONNECTIONS, 0) };
        if r == 0 { return buf; }
        if r != ERROR_INSUFFICIENT_BUFFER { break; }
        size += 4096;
    }
    vec![0]
}
/// 5 為已連線，3 為正在連線；其餘是正在關閉或等待中的連線
fn state(s: u32) -> Option<bool> { match s { 5 => Some(true), 3 => Some(false), _ => None } }
fn port(p: u32) -> u16 { u16::from_be(p as u16) }
pub fn list() -> Vec<Conn> {
    let (a, b) = (table(AF_INET), table(AF_INET6));
    let mut v = vec![];
    unsafe {
        let t = a.as_ptr() as *const MIB_TCPTABLE_OWNER_PID;
        for r in std::slice::from_raw_parts(std::ptr::addr_of!((*t).table).cast::<MIB_TCPROW_OWNER_PID>(), (*t).dwNumEntries as usize) {
            if let Some(open) = state(r.dwState) { v.push(Conn { pid: r.dwOwningPid, ip: Ipv4Addr::from(r.dwRemoteAddr.to_ne_bytes()).into(), port: port(r.dwRemotePort), open }); }
        }
        let t = b.as_ptr() as *const MIB_TCP6TABLE_OWNER_PID;
        for r in std::slice::from_raw_parts(std::ptr::addr_of!((*t).table).cast::<MIB_TCP6ROW_OWNER_PID>(), (*t).dwNumEntries as usize) {
            let ip = Ipv6Addr::from(r.ucRemoteAddr);
            if let Some(open) = state(r.dwState) { v.push(Conn { pid: r.dwOwningPid, ip: ip.to_ipv4_mapped().map_or(ip.into(), Into::into), port: port(r.dwRemotePort), open }); }
        }
    }
    v
}
pub fn names() -> HashMap<u32, String> {
    let mut m = HashMap::new();
    unsafe {
        let h = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if h == INVALID_HANDLE_VALUE { return m; }
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut ok = Process32FirstW(h, &mut e);
        while ok != 0 {
            let n = e.szExeFile.iter().position(|c| *c == 0).unwrap_or(e.szExeFile.len());
            m.insert(e.th32ProcessID, String::from_utf16_lossy(&e.szExeFile[..n]));
            ok = Process32NextW(h, &mut e);
        }
        CloseHandle(h);
    }
    m
}
type Peers = BTreeMap<(bool, IpAddr, u16), (usize, usize, Load)>;
/// 依程式名稱合併，略過只在這台電腦內的連線。UDP 對外資料量大的在前（遊戲、通話），其次是連線多的
pub fn group(list: &[Conn], flows: &[Flow], talks: &[Talk], names: &HashMap<u32, String>) -> Vec<Program> {
    let mut m: BTreeMap<String, (Vec<u32>, Peers)> = BTreeMap::new();
    let reply = |pids: &[u32], ip: IpAddr, port: u16| talks.iter().filter(|t| t.ip == ip && t.port == port && pids.contains(&t.pid)).map(|t| t.ms).max();
    let all = list.iter().map(|c| (*c, None)).chain(flows.iter().map(|f| (Conn { pid: f.pid, ip: f.ip, port: f.port, open: true }, Some(Load { total: f.total, rate: f.rate }))));
    for (c, load) in all.filter(|(c, _)| !c.ip.is_loopback() && !c.ip.is_unspecified()) {
        let name = names.get(&c.pid).cloned().unwrap_or_else(|| format!("程序 {}", c.pid));
        let (pids, peers) = m.entry(name).or_default();
        if !pids.contains(&c.pid) { pids.push(c.pid); }
        let p = peers.entry((load.is_some(), c.ip, c.port)).or_default();
        p.0 += 1;
        p.1 += c.open as usize;
        if let Some(l) = load { p.2.total += l.total; p.2.rate += l.rate; }
    }
    let mut v: Vec<Program> = m.into_iter().map(|(name, (pids, peers))| {
        let mut peers: Vec<Peer> = peers.into_iter().map(|((udp, ip, port), (n, open, load))| Peer { ip, port, n, open, udp: udp.then_some(load), reply: if udp { None } else { reply(&pids, ip, port) } }).collect();
        peers.sort_by_key(|p| std::cmp::Reverse((p.udp.map(|l| l.total), p.n)));
        Program { name, pids: pids.len(), peers }
    }).collect();
    let load = |p: &Program| p.peers.iter().filter(|x| public(&x.ip)).filter_map(|x| x.udp).map(|l| l.total).sum::<u64>();
    v.sort_by_key(|p| std::cmp::Reverse((load(p), p.peers.len())));
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn grouping() {
        let c = |pid, ip: &str, port, open| Conn { pid, ip: ip.parse().unwrap(), port, open };
        let names = HashMap::from([(1, "a.exe".to_string()), (2, "a.exe".to_string()), (3, "b.exe".to_string())]);
        let v = group(&[c(3, "8.8.8.8", 443, true), c(1, "1.1.1.1", 443, true), c(2, "1.1.1.1", 443, false), c(2, "9.9.9.9", 80, true), c(1, "127.0.0.1", 9, true), c(3, "::1", 9, true), c(9, "2606::1", 443, true)], &[], &[Talk { pid: 2, ip: "1.1.1.1".parse().unwrap(), port: 443, ms: 210 }], &names);
        assert_eq!(v.iter().map(|p| (p.name.as_str(), p.pids, p.peers.len())).collect::<Vec<_>>(), [("a.exe", 2, 2), ("b.exe", 1, 1), ("程序 9", 1, 1)]);
        assert_eq!((v[0].peers[0].n, v[0].peers[0].open), (2, 1));
        assert_eq!((v[0].peers[0].reply, v[0].peers[1].reply), (Some(210), None));
        // 遊戲只有一條 UDP 也排在最前面；區域網路的資料量不影響程式順序
        let f = |pid, ip: &str, total| Flow { pid, ip: ip.parse().unwrap(), port: 443, total, rate: 5 };
        let v = group(&[c(1, "1.1.1.1", 443, true), c(1, "9.9.9.9", 80, true), c(3, "8.8.8.8", 443, true)], &[f(3, "8.8.8.8", 70), f(1, "192.168.1.9", 9000)], &[], &names);
        assert_eq!((v[0].name.as_str(), v[0].peers.len()), ("b.exe", 2));
        assert_eq!((v[0].peers[0].udp, v[0].peers[1].udp), (Some(Load { total: 70, rate: 5 }), None));
    }
    #[test]
    fn finds_own_connection() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = l.local_addr().unwrap();
        let _c = std::net::TcpStream::connect(at).unwrap();
        let me = std::process::id();
        assert!(list().contains(&Conn { pid: me, ip: at.ip(), port: at.port(), open: true }));
        assert!(names()[&me].to_lowercase().ends_with(".exe"));
    }
}
