//! UDP 連線（遊戲、通話）與 TCP 的回應時間。Windows 只在事件追蹤中提供這些資料，而且需要系統管理員權限，
//! 因此由使用者按下按鈕後，另外啟動一個有權限的小幫手程序；它只送出位址、資料量與回應時間，不接受任何指令，主程式一離開就結束
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::ffi::c_void;
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows_sys::Win32::System::Diagnostics::Etw::*;
use windows_sys::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW};
use windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
use windows_sys::core::GUID;

pub const ARG: &str = "--udp-helper";
const SESSION: &str = "NetWatch UDP";
const PROVIDER: GUID = GUID::from_u128(0x7dd42a49_5329_4832_8dfd_43d979153a88);
/// 沒有人看這一頁超過這段時間就停止
const IDLE: Duration = Duration::from_secs(600);
fn wide(s: &str) -> Vec<u16> { s.encode_utf16().chain([0]).collect() }
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> { m.lock().unwrap_or_else(|e| e.into_inner()) }

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flow { pub pid: u32, pub ip: IpAddr, pub port: u16, pub total: u64, pub rate: u64 }
/// 一個 TCP 對象近期的回應時間（中位數，毫秒）
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Talk { pub pid: u32, pub ip: IpAddr, pub port: u16, pub ms: u32 }

// ---------- 小幫手 ----------
type Key = (u32, IpAddr, u16);
struct Seen { total: u64, last: u64, rate: f64, at: Instant }
#[derive(Default)]
struct Flows(HashMap<Key, Seen>);
struct Packet { tcp: bool, send: bool, pid: u32, size: u32, dst: (IpAddr, u16), src: (IpAddr, u16) }
/// 事件內容依序為 PID、大小、目的位址、來源位址、目的連接埠、來源連接埠
fn parse(id: u16, d: &[u8]) -> Option<Packet> {
    let (tcp, send, n) = match id { 10 => (true, true, 4), 11 => (true, false, 4), 26 => (true, true, 16), 27 => (true, false, 16), 42 => (false, true, 4), 43 => (false, false, 4), 58 => (false, true, 16), 59 => (false, false, 16), _ => return None };
    if d.len() < 12 + n * 2 { return None; }
    let u = |i: usize| u32::from_le_bytes([d[i], d[i + 1], d[i + 2], d[i + 3]]);
    let ip = |i: usize| -> IpAddr {
        if n == 4 { return Ipv4Addr::new(d[i], d[i + 1], d[i + 2], d[i + 3]).into(); }
        let a = Ipv6Addr::from(<[u8; 16]>::try_from(&d[i..i + 16]).expect("長度固定"));
        a.to_ipv4_mapped().map_or(a.into(), Into::into)
    };
    let port = |i: usize| u16::from_be_bytes([d[i], d[i + 1]]);
    let p = 8 + n * 2;
    Some(Packet { tcp, send, pid: u(0), size: u(4), dst: (ip(8), port(p)), src: (ip(8 + n), port(p + 2)) })
}
/// 每條 TCP 連線從送出資料到收到下一筆資料的時間。伺服器藏在 Anycast 入口後面時，ping 只量得到入口，只能這樣估計。
/// 伺服器主動推送的資料會混入較短的值，因此取中位數；包含伺服器處理的時間
#[derive(Default)]
struct Talks { wait: HashMap<(Key, u16), i64>, got: HashMap<Key, (VecDeque<u32>, i64)> }
/// 事件時間的單位為 100 奈秒
const MS: i64 = 10_000;
/// 超過這段時間才來的資料，視為與先前送出的無關
const LATE: i64 = 3000 * MS;
impl Talks {
    fn add(&mut self, p: &Packet, at: i64) {
        if p.size == 0 { return; }
        let key = |a: (IpAddr, u16), b: (IpAddr, u16)| ((p.pid, a.0, a.1), b.1);
        if p.send {
            if p.dst.0.is_loopback() { return; }
            if self.wait.len() > 5000 { self.wait.retain(|_, t| at - *t < LATE); }
            // 分成多段送出時，從第一段開始算
            let t = self.wait.entry(key(p.dst, p.src)).or_insert(at);
            if at - *t > LATE { *t = at; }
            return;
        }
        // 收到的事件兩端哪個是對方並不固定，以送出時認得的為準
        let k = [key(p.dst, p.src), key(p.src, p.dst)].into_iter().find(|k| self.wait.contains_key(k));
        let Some((k, t)) = k.and_then(|k| Some((k.0, self.wait.remove(&k)?))) else { return };
        if !(0..LATE).contains(&(at - t)) { return; }
        let g = self.got.entry(k).or_default();
        g.0.push_back(((at - t) / MS) as u32);
        if g.0.len() > 40 { g.0.pop_front(); }
        g.1 = at;
    }
    /// 樣本太少時不列出
    fn list(&mut self, at: i64) -> Vec<Value> {
        self.got.retain(|_, g| at - g.1 < 600_000 * MS);
        self.got.iter().filter(|(_, g)| g.0.len() >= 5).map(|((pid, ip, port), g)| {
            let mut v: Vec<u32> = g.0.iter().copied().collect();
            v.sort_unstable();
            json!([pid, ip.to_string(), port, v[v.len() / 2]])
        }).collect()
    }
}
#[derive(Default)]
struct Watch { udp: Flows, tcp: Talks, last: i64 }
impl Flows {
    /// 對方一律由送出的封包認定；收到的封包兩端哪個是對方，以已知的對方判斷
    fn add(&mut self, p: Packet, now: Instant) {
        let key = |(ip, port): (IpAddr, u16)| (p.pid, ip, port);
        if p.send && self.0.len() < 5000 && !p.dst.0.is_loopback() && !p.dst.0.is_multicast() && !p.dst.0.is_unspecified() && p.dst.0 != IpAddr::V4(Ipv4Addr::BROADCAST) {
            self.0.entry(key(p.dst)).or_insert(Seen { total: 0, last: 0, rate: 0.0, at: now });
        }
        let k = if p.send || self.0.contains_key(&key(p.dst)) { key(p.dst) } else { key(p.src) };
        if let Some(s) = self.0.get_mut(&k) { s.total += p.size as u64; s.at = now; }
    }
    fn list(&mut self, now: Instant, secs: f64) -> Vec<Value> {
        self.0.retain(|_, s| now.duration_since(s.at) < Duration::from_secs(30));
        self.0.iter_mut().map(|((pid, ip, port), s)| {
            s.rate = s.rate * 0.6 + (s.total - s.last) as f64 / secs.max(0.1) * 0.4;
            s.last = s.total;
            json!([pid, ip.to_string(), port, s.total, s.rate as u64])
        }).collect()
    }
}
unsafe extern "system" fn on_event(r: *mut EVENT_RECORD) {
    unsafe {
        let r = &*r;
        if r.UserData.is_null() || r.UserContext.is_null() { return; }
        let d = std::slice::from_raw_parts(r.UserData as *const u8, r.UserDataLength as usize);
        if let Some(p) = parse(r.EventHeader.EventDescriptor.Id, d) {
            let mut w = lock(&*(r.UserContext as *const Mutex<Watch>));
            w.last = r.EventHeader.TimeStamp;
            if p.tcp { w.tcp.add(&p, r.EventHeader.TimeStamp) } else { w.udp.add(p, Instant::now()) }
        }
    }
}
fn props() -> Vec<u64> {
    let size = size_of::<EVENT_TRACE_PROPERTIES>();
    let mut b = vec![0u64; (size + 512) / 8 + 1];
    let p = unsafe { &mut *(b.as_mut_ptr() as *mut EVENT_TRACE_PROPERTIES) };
    p.Wnode.BufferSize = (size + 512) as u32;
    p.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
    p.Wnode.ClientContext = 1;
    p.BufferSize = 64;
    p.MinimumBuffers = 8;
    p.MaximumBuffers = 64;
    p.LogFileMode = EVENT_TRACE_REAL_TIME_MODE;
    p.FlushTimer = 1;
    p.LoggerNameOffset = size as u32;
    b
}
fn stop_session() { unsafe { ControlTraceW(CONTROLTRACE_HANDLE { Value: 0 }, wide(SESSION).as_ptr(), props().as_mut_ptr().cast(), EVENT_TRACE_CONTROL_STOP); } }
fn start_session(watch: &'static Mutex<Watch>) -> Result<(), String> {
    let ok = |step: &str, r: u32| if r == 0 { Ok(()) } else { Err(format!("{step}失敗（錯誤 {r}）")) };
    // 上次若被強制結束，同名的追蹤會留在系統裡
    stop_session();
    let mut name = wide(SESSION);
    unsafe {
        let mut h = CONTROLTRACE_HANDLE { Value: 0 };
        ok("啟動事件追蹤", StartTraceW(&mut h, name.as_ptr(), props().as_mut_ptr().cast()))?;
        ok("訂閱網路事件", EnableTraceEx2(h, &PROVIDER, EVENT_CONTROL_CODE_ENABLE_PROVIDER, TRACE_LEVEL_INFORMATION as u8, 0x30, 0, 0, std::ptr::null()))?;
        let mut f: EVENT_TRACE_LOGFILEW = std::mem::zeroed();
        f.LoggerName = name.as_mut_ptr();
        f.Anonymous1.ProcessTraceMode = PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
        f.Anonymous2.EventRecordCallback = Some(on_event);
        f.Context = watch as *const Mutex<Watch> as *mut c_void;
        let t = OpenTraceW(&mut f);
        if t.Value == u64::MAX { return Err(format!("讀取事件追蹤失敗（錯誤 {}）", GetLastError())); }
        std::thread::spawn(move || ProcessTrace(&t, 1, std::ptr::null(), std::ptr::null()));
    }
    Ok(())
}
/// 以系統管理員權限執行的部分：不讀寫檔案、不對外連線，只把統計送回本機的主程式
pub fn helper(port: u16, token: &str) {
    let Ok(mut s) = TcpStream::connect((Ipv4Addr::LOCALHOST, port)) else { return };
    let _ = s.set_read_timeout(Some(Duration::from_secs(1)));
    if writeln!(s, "{token}").is_err() { return; }
    let watch: &'static Mutex<Watch> = Box::leak(Box::default());
    if let Err(e) = start_session(watch) { let _ = writeln!(s, "E{e}"); stop_session(); return; }
    let mut at = Instant::now();
    loop {
        // 主程式結束或關閉連線時立刻離開；沒有資料時每秒逾時一次，正好當作計時
        match s.read(&mut [0u8; 1]) { Err(e) if matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock) => {} _ => break }
        let now = Instant::now();
        let l = { let mut w = lock(watch); let last = w.last; json!([w.udp.list(now, now.duration_since(at).as_secs_f64()), w.tcp.list(last)]) };
        at = now;
        if writeln!(s, "{l}").is_err() { break; }
    }
    stop_session();
}

// ---------- 主程式 ----------
#[derive(Clone, Copy, PartialEq, Default, Debug)]
enum State { #[default] Off, Asking, On }
#[derive(Default)]
struct Shared { state: State, error: Option<String>, flows: Vec<Flow>, talks: Vec<Talk>, polled: Option<Instant>, stop: bool }
#[derive(Clone, Default)]
pub struct Udp(Arc<Mutex<Shared>>);

type Line = (Vec<(u32, IpAddr, u16, u64, u64)>, Vec<(u32, IpAddr, u16, u32)>);
fn read(l: &str) -> (Vec<Flow>, Vec<Talk>) {
    let (f, t) = serde_json::from_str::<Line>(l).unwrap_or_default();
    (f.into_iter().map(|(pid, ip, port, total, rate)| Flow { pid, ip, port, total, rate }).collect(), t.into_iter().map(|(pid, ip, port, ms)| Talk { pid, ip, port, ms }).collect())
}
/// 會跳出 Windows 的權限確認，使用者回答後才返回
fn launch(args: &str) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let (verb, file, args) = (wide("runas"), wide(&exe.to_string_lossy()), wide(args));
    unsafe {
        CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
        let mut i: SHELLEXECUTEINFOW = std::mem::zeroed();
        i.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
        i.fMask = SEE_MASK_NOASYNC;
        i.hwnd = GetForegroundWindow();
        i.lpVerb = verb.as_ptr();
        i.lpFile = file.as_ptr();
        i.lpParameters = args.as_ptr();
        if ShellExecuteExW(&mut i) != 0 { return Ok(()); }
        Err(match GetLastError() { ERROR_CANCELLED => "沒有同意權限，因此無法顯示 UDP 連線。".into(), e => format!("無法取得權限（錯誤 {e}）。") })
    }
}
impl Udp {
    pub fn view(&self) -> (Value, Vec<Flow>, Vec<Talk>) {
        let mut s = lock(&self.0);
        s.polled = Some(Instant::now());
        (json!({ "state": match s.state { State::Off => "off", State::Asking => "asking", State::On => "on" }, "error": s.error }), s.flows.clone(), s.talks.clone())
    }
    pub fn stop(&self) { lock(&self.0).stop = true; }
    pub fn start(&self) { self.start_with(launch) }
    fn start_with(&self, launch: impl FnOnce(&str) -> Result<(), String> + Send + 'static) {
        {
            let mut s = lock(&self.0);
            if s.state != State::Off { return; }
            *s = Shared { state: State::Asking, polled: Some(Instant::now()), ..Default::default() };
        }
        let me = self.clone();
        std::thread::spawn(move || {
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| me.session(launch))).unwrap_or_else(|_| Err("UDP 監測發生錯誤。".into()));
            *lock(&me.0) = Shared { error: r.err(), ..Default::default() };
        });
    }
    fn done(&self) -> bool { let s = lock(&self.0); s.stop || s.polled.is_none_or(|t| t.elapsed() > IDLE) }
    fn session(&self, launch: impl FnOnce(&str) -> Result<(), String>) -> Result<(), String> {
        let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(|e| e.to_string())?;
        let mut b = [0u8; 16];
        getrandom::fill(&mut b).map_err(|e| e.to_string())?;
        let token: String = b.iter().map(|x| format!("{x:02x}")).collect();
        launch(&format!("{ARG} {} {token}", l.local_addr().map_err(|e| e.to_string())?.port()))?;
        l.set_nonblocking(true).map_err(|e| e.to_string())?;
        let end = Instant::now() + Duration::from_secs(20);
        // 只接受帶有正確代碼的連線
        let mut r = loop {
            if Instant::now() > end { return Err("UDP 監測沒有啟動，可能被防毒軟體擋下。".into()); }
            let Ok((c, _)) = l.accept() else { std::thread::sleep(Duration::from_millis(50)); continue };
            let _ = (c.set_nonblocking(false), c.set_read_timeout(Some(Duration::from_secs(2))));
            let mut r = BufReader::new(c);
            let mut first = vec![];
            let _ = r.by_ref().take(64).read_until(b'\n', &mut first);
            if first.strip_suffix(b"\n") == Some(token.as_bytes()) { break r; }
        };
        lock(&self.0).state = State::On;
        let mut line = vec![];
        while !self.done() {
            match r.read_until(b'\n', &mut line) {
                Ok(0) => return Err("UDP 監測已中斷。".into()),
                Ok(_) if line.ends_with(b"\n") => {
                    let t = String::from_utf8_lossy(&line).trim().to_string();
                    line.clear();
                    if let Some(e) = t.strip_prefix('E') { return Err(format!("{e}。")); }
                    let (flows, talks) = read(&t);
                    let mut s = lock(&self.0);
                    (s.flows, s.talks) = (flows, talks);
                }
                Err(e) if !matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock) => return Err("UDP 監測已中斷。".into()),
                _ => {}
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn raw(pid: u32, size: u32, dst: [u8; 4], src: [u8; 4], dp: u16, sp: u16) -> Vec<u8> {
        [&pid.to_le_bytes()[..], &size.to_le_bytes(), &dst, &src, &dp.to_be_bytes(), &sp.to_be_bytes(), &[0; 8]].concat()
    }
    #[test]
    fn flows() {
        let (me, them, t) = ([192, 168, 1, 5], [51, 254, 107, 154], Instant::now());
        let mut f = Flows::default();
        f.add(parse(43, &raw(7, 999, me, [9, 9, 9, 9], 5000, 53)).unwrap(), t);
        assert!(f.0.is_empty(), "沒送過資料的來源不列入");
        f.add(parse(42, &raw(7, 100, them, me, 42702, 5000)).unwrap(), t);
        // 收到的封包不論兩端如何排列，都算在同一個對方
        f.add(parse(43, &raw(7, 300, me, them, 5000, 42702)).unwrap(), t);
        f.add(parse(43, &raw(7, 600, them, me, 42702, 5000)).unwrap(), t);
        f.add(parse(42, &raw(7, 50, [239, 255, 255, 250], me, 1900, 5000)).unwrap(), t);
        f.add(parse(42, &raw(7, 50, [127, 0, 0, 1], me, 1900, 5000)).unwrap(), t);
        assert_eq!(read(&json!([f.list(t, 1.0), []]).to_string()).0, [Flow { pid: 7, ip: IpAddr::from(them), port: 42702, total: 1000, rate: 400 }]);
        assert!(f.list(t + Duration::from_secs(31), 1.0).is_empty());
        assert!(parse(42, &[0; 10]).is_none() && parse(12, &raw(1, 1, me, me, 1, 1)).is_none());
        let six = [&7u32.to_le_bytes()[..], &9u32.to_le_bytes(), &[0x24; 16], &[0x20; 16], &443u16.to_be_bytes(), &9u16.to_be_bytes(), &[0; 8]].concat();
        assert_eq!(parse(58, &six).unwrap().dst, (IpAddr::from([0x24u8; 16]), 443));
    }
    #[test]
    fn talks() {
        let (me, them, mut t) = ([192, 168, 1, 5], [34, 149, 74, 63], Talks::default());
        let mut go = |id: u16, ms: i64, dst: [u8; 4], src: [u8; 4], dp: u16, sp: u16| t.add(&parse(id, &raw(7, 60, dst, src, dp, sp)).unwrap(), ms * MS);
        for i in 0..6 {
            let at = i * 10_000;
            go(10, at, them, me, 5672, 5000);
            go(10, at + 5, them, me, 5672, 5000);
            // 其中一次剛好遇到伺服器主動推送
            let r = at + if i == 2 { 40 } else { 208 + i };
            if i % 2 == 0 { go(11, r, me, them, 5000, 5672) } else { go(11, r, them, me, 5672, 5000) }
            go(11, r + 1, me, them, 5000, 5672);
        }
        go(10, 70_000, them, me, 5672, 5000);
        go(11, 79_000, me, them, 5000, 5672);
        let line = json!([[], t.list(80_000 * MS)]).to_string();
        assert_eq!(read(&line).1, [Talk { pid: 7, ip: IpAddr::from(them), port: 5672, ms: 211 }]);
        assert!(t.list(900_000 * MS).is_empty());
    }
    fn until(u: &Udp, f: impl Fn(&Value, &[Flow]) -> bool) -> (Value, Vec<Flow>) {
        for _ in 0..100 { let (v, x, _) = u.view(); if f(&v, &x) { return (v, x); } std::thread::sleep(Duration::from_millis(50)); }
        panic!("逾時：{:?}", u.view());
    }
    #[test]
    fn session() {
        let fake = |lines: &'static str| move |a: &str| {
            let a: Vec<String> = a.split(' ').map(Into::into).collect();
            std::thread::spawn(move || {
                let mut bad = TcpStream::connect(("127.0.0.1", a[1].parse().unwrap())).unwrap();
                bad.write_all(b"wrong\n[[[1,\"6.6.6.6\",1,1,1]],[]]\n").unwrap();
                let mut c = TcpStream::connect(("127.0.0.1", a[1].parse().unwrap())).unwrap();
                write!(c, "{}\n{lines}", a[2]).unwrap();
                let _ = c.read(&mut [0; 1]);
            });
            Ok(())
        };
        let u = Udp::default();
        u.start_with(fake("[[[7,\"51.254.107.154\",42702,1000,400]],[]]\n"));
        assert_eq!(until(&u, |_, f| !f.is_empty()).1[0].ip.to_string(), "51.254.107.154");
        u.stop();
        assert_eq!(until(&u, |v, _| v["state"] == "off").0["error"], Value::Null);
        u.start_with(fake("E啟動事件追蹤失敗（錯誤 5）\n"));
        assert_eq!(until(&u, |v, _| v["error"].is_string()).0["error"], "啟動事件追蹤失敗（錯誤 5）。");
        u.start_with(|_| Err("取消".into()));
        assert_eq!(until(&u, |v, _| v["error"] == "取消").0["state"], "off");
    }
}
