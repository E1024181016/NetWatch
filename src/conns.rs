//! 這台電腦上各程式目前的對外連線；只讀取系統的連線表，不看內容，也不需要系統管理員權限
use std::collections::{BTreeMap, HashMap};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use windows_sys::Win32::Foundation::{CloseHandle, ERROR_INSUFFICIENT_BUFFER, INVALID_HANDLE_VALUE};
use windows_sys::Win32::NetworkManagement::IpHelper::*;
use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6};
use windows_sys::Win32::System::Diagnostics::ToolHelp::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Conn { pub pid: u32, pub ip: IpAddr, pub port: u16, pub open: bool }
/// 同一個程式連到同一位址與連接埠的連線合併計算；open 為已連上的數量
#[derive(Clone, Debug, PartialEq)]
pub struct Peer { pub ip: IpAddr, pub port: u16, pub n: usize, pub open: usize }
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
/// 依程式名稱合併，略過只在這台電腦內的連線；連線多的在前
pub fn group(list: &[Conn], names: &HashMap<u32, String>) -> Vec<Program> {
    let mut m: BTreeMap<String, (Vec<u32>, BTreeMap<(IpAddr, u16), (usize, usize)>)> = BTreeMap::new();
    for c in list.iter().filter(|c| !c.ip.is_loopback() && !c.ip.is_unspecified()) {
        let name = names.get(&c.pid).cloned().unwrap_or_else(|| format!("程序 {}", c.pid));
        let (pids, peers) = m.entry(name).or_default();
        if !pids.contains(&c.pid) { pids.push(c.pid); }
        let p = peers.entry((c.ip, c.port)).or_default();
        p.0 += 1;
        p.1 += c.open as usize;
    }
    let mut v: Vec<Program> = m.into_iter().map(|(name, (pids, peers))| {
        let mut peers: Vec<Peer> = peers.into_iter().map(|((ip, port), (n, open))| Peer { ip, port, n, open }).collect();
        peers.sort_by_key(|p| std::cmp::Reverse(p.n));
        Program { name, pids: pids.len(), peers }
    }).collect();
    v.sort_by_key(|p| std::cmp::Reverse(p.peers.len()));
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn grouping() {
        let c = |pid, ip: &str, port, open| Conn { pid, ip: ip.parse().unwrap(), port, open };
        let names = HashMap::from([(1, "a.exe".to_string()), (2, "a.exe".to_string()), (3, "b.exe".to_string())]);
        let v = group(&[c(3, "8.8.8.8", 443, true), c(1, "1.1.1.1", 443, true), c(2, "1.1.1.1", 443, false), c(2, "9.9.9.9", 80, true), c(1, "127.0.0.1", 9, true), c(3, "::1", 9, true), c(9, "2606::1", 443, true)], &names);
        assert_eq!(v.iter().map(|p| (p.name.as_str(), p.pids, p.peers.len())).collect::<Vec<_>>(), [("a.exe", 2, 2), ("b.exe", 1, 1), ("程序 9", 1, 1)]);
        assert_eq!((v[0].peers[0].n, v[0].peers[0].open), (2, 1));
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
