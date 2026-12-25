use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const DAY: i64 = 86_400_000;
pub const UA: &str = "NetWatch/2.0 (local connectivity monitor)";

/// 只編譯一次的正規表示式
#[macro_export]
macro_rules! re {
    ($s:expr) => {{
        static R: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new($s).unwrap());
        &*R
    }};
}

static LOG: Mutex<Option<std::fs::File>> = Mutex::new(None);
#[macro_export]
macro_rules! log { ($($a:tt)*) => { $crate::util::write_log(&format!($($a)*)) }; }
pub fn write_log(s: &str) {
    use std::io::Write;
    let l = format!("{} {s}", chrono::Local::now().format("%Y/%m/%d %H:%M:%S"));
    eprintln!("{l}");
    if let Some(f) = lock(&LOG).as_mut() { let _ = writeln!(f, "{l}"); }
}
/// 接續寫入，重新啟動後仍查得到先前的錯誤；超過 1 MB 時換新檔並保留前一份
pub fn open_log(p: &std::path::Path) {
    if std::fs::metadata(p).is_ok_and(|m| m.len() > 1 << 20) { let _ = std::fs::rename(p, p.with_extension("old.log")); }
    *lock(&LOG) = std::fs::OpenOptions::new().create(true).append(true).open(p).ok();
}

pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}
pub fn secs(s: u64) -> Duration {
    Duration::from_secs(s)
}
/// 某個工作出錯時不連帶讓其他工作失效
pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
pub fn median(xs: impl IntoIterator<Item = Option<f64>>) -> Option<f64> {
    let mut v: Vec<f64> = xs.into_iter().flatten().collect();
    v.sort_by(f64::total_cmp);
    v.get(v.len() / 2).copied()
}
/// 同時執行並依原順序回傳結果
pub fn par<'a, T: Sync, R: Send>(xs: &'a [T], f: impl Fn(&'a T) -> R + Sync) -> Vec<R> {
    std::thread::scope(|s| {
        let hs: Vec<_> = xs.iter().map(|x| { let f = &f; s.spawn(move || f(x)) }).collect();
        hs.into_iter().map(|h| h.join().unwrap_or_else(|e| std::panic::resume_unwind(e))).collect()
    })
}
pub fn random_hex(n: usize) -> String {
    let mut b = vec![0u8; n];
    let _ = getrandom::fill(&mut b);
    b.iter().map(|x| format!("{x:02x}")).collect()
}
pub fn random_u16() -> u16 {
    let mut b = [0u8; 2];
    let _ = getrandom::fill(&mut b);
    u16::from_ne_bytes(b)
}

fn agent() -> &'static ureq::Agent {
    static A: std::sync::LazyLock<ureq::Agent> = std::sync::LazyLock::new(|| ureq::AgentBuilder::new().timeout_connect(secs(15)).max_idle_connections(0).build());
    &A
}
pub fn http_error(e: ureq::Error) -> String {
    match e {
        ureq::Error::Status(c, _) => format!("HTTP {c}"),
        ureq::Error::Transport(t) => {
            let s = t.to_string();
            if s.contains("timed out") || s.contains("10060") { "連線逾時".into() } else { t.message().map_or_else(|| t.kind().to_string(), |m| format!("{}：{m}", t.kind())) }
        }
    }
}
pub fn get_text(url: &str, timeout: u64) -> Result<String, String> { get_bytes(url, timeout).map(|b| String::from_utf8_lossy(&b).into_owned()) }
pub fn get_bytes(url: &str, timeout: u64) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let r = agent().get(url).set("user-agent", UA).timeout(secs(timeout)).call().map_err(http_error)?;
    // into_string 上限 10 MB，警政署清單約 12 MB
    let mut b = Vec::new();
    r.into_reader().take(64 << 20).read_to_end(&mut b).map_err(|e| if e.kind() == std::io::ErrorKind::TimedOut { "連線逾時".into() } else { e.to_string() })?;
    Ok(b)
}
pub fn get_json(url: &str, timeout: u64) -> Result<serde_json::Value, String> {
    serde_json::from_str(&get_text(url, timeout)?).map_err(|_| "格式已變更".into())
}
pub fn post_json(url: &str, body: &serde_json::Value) -> Result<(), String> {
    agent().post(url).set("user-agent", UA).set("content-type", "application/json").timeout(secs(10)).send_string(&body.to_string()).map(drop).map_err(http_error)
}
