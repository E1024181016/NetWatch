//! Android 的網路量測。閘道、DNS、流量計數由系統 API 經 Java 提供
use crate::{log, util::{lock, now}};
use std::net::Ipv4Addr;
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const MOBILE: bool = true;
#[derive(Clone, Default)]
pub struct Net { pub id: String, pub name: String, pub gateway: Option<Ipv4Addr>, pub dns: Vec<String>, pub metered: bool }
static NET: Mutex<Option<Net>> = Mutex::new(None);
/// 畫面開啟中才照一般頻率監測；背景改由系統鬧鐘定時檢查
static ACTIVE: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());
pub static BACKGROUND: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub static COUNTERS: OnceLock<fn() -> Option<(u64, u64)>> = OnceLock::new();

/// 交給系統的文字轉語音；回傳錯誤說明，成功時為空字串
pub static SPEAK: OnceLock<fn(&str, u32, i32) -> String> = OnceLock::new();
pub fn try_say(text: &str, v: &crate::settings::Voice) -> Result<(), String> { let e = SPEAK.get().map_or("語音尚未準備好".into(), |f| f(text, v.volume, v.rate)); if e.is_empty() { Ok(()) } else { Err(e) } }
pub fn say(text: &str, v: &crate::settings::Voice) { let (t, v) = (text.to_string(), v.clone()); std::thread::spawn(move || if let Err(e) = try_say(&t, &v) { log!("語音播報失敗：{e}") }); }
pub fn hush() { if let Some(f) = SPEAK.get() { f("", 0, 0); } }
/// 手機的語音由系統設定選擇
pub fn voices() -> Vec<(String, String)> { vec![] }

pub fn set_net(n: Option<Net>) { *lock(&NET) = n; }
pub fn net() -> Option<Net> { lock(&NET).clone() }
pub fn online() -> bool { lock(&NET).is_some() }
/// 行動數據等計量網路
pub fn metered() -> bool { lock(&NET).as_ref().is_some_and(|n| n.metered) }
pub fn set_active(on: bool) { *lock(&ACTIVE.0) = on; ACTIVE.1.notify_all(); }
pub fn active() -> bool { *lock(&ACTIVE.0) }
pub fn wait_active() { let mut g = lock(&ACTIVE.0); while !*g { g = ACTIVE.1.wait(g).unwrap_or_else(|e| e.into_inner()); } }
/// 睡眠期間不計時的時鐘會讓工作延遲，因此以實際時間判斷是否到期
pub fn pause(d: Duration) {
    let (from, len) = (now(), d.as_millis() as i64);
    loop {
        wait_active();
        let past = now() - from;
        if past >= len || past < 0 { return; }
        std::thread::sleep(Duration::from_millis((len - past).min(1000) as u64));
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Echo { pub ip: Ipv4Addr, pub ms: u32, pub end: bool }
struct Sock(i32);
impl Drop for Sock { fn drop(&mut self) { unsafe { libc::close(self.0); } } }
fn sockaddr(ip: Ipv4Addr) -> libc::sockaddr_in {
    let mut a: libc::sockaddr_in = unsafe { std::mem::zeroed() };
    a.sin_family = libc::AF_INET as _;
    a.sin_addr.s_addr = u32::from_ne_bytes(ip.octets());
    a
}
/// 送出一個 ICMP 回應要求；中途節點的回應由錯誤佇列取得，不需要 root
pub fn echo(ip: Ipv4Addr, ttl: u8, timeout: u32) -> Option<Echo> {
    unsafe {
        let s = Sock(libc::socket(libc::AF_INET, libc::SOCK_DGRAM | libc::SOCK_CLOEXEC, libc::IPPROTO_ICMP));
        if s.0 < 0 { return None; }
        let opt = |name, v: i32| libc::setsockopt(s.0, libc::IPPROTO_IP, name, &v as *const i32 as _, 4) == 0;
        if !opt(libc::IP_TTL, ttl as i32) || !opt(libc::IP_RECVERR, 1) { return None; }
        let to = sockaddr(ip);
        let mut p = [0x61u8; 40];
        p[..8].copy_from_slice(&[8, 0, 0, 0, 0, 0, 0, 1]); // 識別碼與檢查碼由核心填入
        let t0 = Instant::now();
        if libc::sendto(s.0, p.as_ptr() as _, p.len(), 0, &to as *const _ as _, size_of_val(&to) as _) < 0 { return None; }
        loop {
            let left = (timeout as i64) - t0.elapsed().as_millis() as i64;
            if left <= 0 { return None; }
            let mut f = libc::pollfd { fd: s.0, events: libc::POLLIN, revents: 0 };
            let n = libc::poll(&mut f, 1, left as i32);
            if n < 0 && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted { continue; }
            if n <= 0 { return None; }
            let ms = (t0.elapsed().as_millis() as u32).max(1);
            if f.revents & libc::POLLERR != 0 {
                if let Some(from) = read_error(s.0) { return from.map(|from| Echo { ip: from, ms, end: false }); }
                continue;
            }
            let (mut b, mut from) = ([0u8; 128], sockaddr(Ipv4Addr::UNSPECIFIED));
            let mut len = size_of_val(&from) as libc::socklen_t;
            let n = libc::recvfrom(s.0, b.as_mut_ptr() as _, b.len(), libc::MSG_DONTWAIT, &mut from as *mut _ as _, &mut len);
            if n >= 8 && b[0] == 0 { return Some(Echo { ip: Ipv4Addr::from(from.sin_addr.s_addr.to_ne_bytes()), ms, end: true }); }
        }
    }
}
/// 外層 None：佇列沒有內容；內層 None：本機產生的錯誤，沒有節點位址
unsafe fn read_error(fd: i32) -> Option<Option<Ipv4Addr>> {
    unsafe {
        let (mut data, mut ctl) = ([0u8; 128], [0u64; 64]);
        let mut iov = libc::iovec { iov_base: data.as_mut_ptr() as _, iov_len: data.len() };
        let mut m: libc::msghdr = std::mem::zeroed();
        (m.msg_iov, m.msg_iovlen, m.msg_control, m.msg_controllen) = (&mut iov, 1, ctl.as_mut_ptr() as _, 512 as _);
        if libc::recvmsg(fd, &mut m, libc::MSG_ERRQUEUE | libc::MSG_DONTWAIT) < 0 { return None; }
        let mut c = libc::CMSG_FIRSTHDR(&m);
        while !c.is_null() {
            if (*c).cmsg_level == libc::IPPROTO_IP && (*c).cmsg_type == libc::IP_RECVERR {
                // sock_extended_err 共 16 位元組，第 5 個位元組為來源（2 = ICMP），其後接節點位址
                let e = libc::CMSG_DATA(c);
                if *e.add(4) != 2 { return Some(None); }
                let a = std::ptr::read_unaligned(e.add(16) as *const libc::sockaddr_in);
                return Some((a.sin_family == libc::AF_INET as libc::sa_family_t).then(|| Ipv4Addr::from(a.sin_addr.s_addr.to_ne_bytes())));
            }
            c = libc::CMSG_NXTHDR(&m, c);
        }
        Some(None)
    }
}
pub fn default_gateway() -> Option<Ipv4Addr> { net()?.gateway }
pub fn system_resolvers() -> Vec<String> { net().map_or(vec![], |n| n.dns) }
pub struct Counters { pub name: String, pub rx: u64, pub tx: u64 }
pub fn read_counters() -> Option<Counters> { let (rx, tx) = COUNTERS.get()?()?; Some(Counters { name: "手機".into(), rx, tx }) }
