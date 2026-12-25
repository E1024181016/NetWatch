//! 網速測試：連到 Cloudflare 的公開測速服務，同時量滿載時的延遲
use crate::probes;
use crate::util::{median, secs};
use std::io::{Error, Read};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const HOST: &str = "speed.cloudflare.com";
const WORKERS: usize = 6;
const CHUNK: u64 = 25_000_000; // 單次要求太大會被拒絕

#[derive(Clone, Copy, PartialEq)]
pub enum Way { Down, Up }
pub struct Limit { pub secs: f64, pub bytes: u64 }
pub struct Outcome { pub bps: f64, pub ms: Option<f64>, pub bytes: u64 }

/// 上傳用的內容；喊停時以錯誤中斷要求
struct Feed<'a> { left: u64, sent: &'a AtomicU64, stop: &'a AtomicBool, block: &'a [u8] }
impl Read for Feed<'_> {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
        if self.stop.load(Relaxed) { return Err(Error::other("stop")); }
        let n = b.len().min(self.block.len()).min(self.left as usize);
        b[..n].copy_from_slice(&self.block[..n]);
        self.left -= n as u64;
        self.sent.fetch_add(n as u64, Relaxed);
        Ok(n)
    }
}
/// 捨棄開頭加速的四分之一，以其餘時間的平均為準
pub fn rate(samples: &[(f64, u64)]) -> f64 {
    let Some(&(end, total)) = samples.last() else { return 0.0 };
    let (t0, b0) = samples.iter().find(|s| s.0 >= end * 0.25).copied().filter(|s| s.0 < end).unwrap_or((0.0, 0));
    if end > t0 { (total - b0) as f64 * 8.0 / (end - t0) } else { 0.0 }
}
fn agent(ip: &str) -> Result<ureq::Agent, String> {
    let a = std::net::SocketAddr::new(ip.parse().map_err(|_| "位址有誤")?, 443);
    Ok(ureq::AgentBuilder::new().timeout_connect(secs(5)).timeout_read(secs(4)).timeout_write(secs(4)).resolver(move |_: &str| Ok(vec![a])).build())
}
/// 測速點的機場代碼
pub fn colo(ip: &str) -> Result<Option<String>, String> {
    let r = agent(ip)?.get(&format!("https://{HOST}/__down?bytes=0")).call().map_err(reason)?;
    Ok(r.header("cf-ray").and_then(|x| x.rsplit('-').next()).filter(|x| x.len() == 3).map(str::to_lowercase))
}
fn reason(e: ureq::Error) -> String {
    match e { ureq::Error::Status(403 | 429, _) => "測速服務暫時不接受更多測試，請過幾分鐘再試".into(), e => format!("測速服務：{}", crate::util::http_error(e)) }
}
/// tick 每 0.25 秒收到目前速度（bit/秒）與已用流量
pub fn run(ip: &str, way: Way, limit: &Limit, cancel: &AtomicBool, tick: impl Fn(f64, u64)) -> Result<Outcome, String> {
    let (bytes, stop, alive, error) = (AtomicU64::new(0), AtomicBool::new(false), AtomicU64::new(WORKERS as u64), Mutex::new(None));
    let mut block = vec![0u8; 65_536];
    let _ = getrandom::fill(&mut block);
    let agent = agent(ip)?;
    let work = || {
        let (mut buf, mut fails) = (vec![0u8; 65_536], 0);
        while !stop.load(Relaxed) {
            let r = if way == Way::Down {
                agent.get(&format!("https://{HOST}/__down?bytes={CHUNK}")).call().map(|r| {
                    let mut s = r.into_reader();
                    while !stop.load(Relaxed) { match s.read(&mut buf) { Ok(n) if n > 0 => { bytes.fetch_add(n as u64, Relaxed); } _ => break } }
                })
            } else {
                agent.post(&format!("https://{HOST}/__up")).set("content-type", "application/octet-stream").set("content-length", &CHUNK.to_string()).send(Feed { left: CHUNK, sent: &bytes, stop: &stop, block: &block }).map(drop)
            };
            match r {
                Err(_) if stop.load(Relaxed) => break,
                Err(e) => { let end = matches!(e, ureq::Error::Status(..)); *crate::util::lock(&error) = Some(reason(e)); fails += 1; if end || fails >= 3 { break; } }
                Ok(()) => fails = 0,
            }
        }
        alive.fetch_sub(1, Relaxed);
    };
    let (samples, pings) = std::thread::scope(|s| {
        for _ in 0..WORKERS { s.spawn(work); }
        let p = s.spawn(|| {
            let mut v = vec![];
            std::thread::sleep(Duration::from_millis(800)); // 等流量上來
            while !stop.load(Relaxed) { v.push(probes::tcp_connect(ip, 443)); std::thread::sleep(Duration::from_millis(200)); }
            v
        });
        let (t, mut samples) = (Instant::now(), vec![(0.0, 0)]);
        loop {
            std::thread::sleep(Duration::from_millis(250));
            let x = (t.elapsed().as_secs_f64(), bytes.load(Relaxed));
            samples.push(x);
            let old = samples[samples.len().saturating_sub(5)];
            tick((x.1 - old.1) as f64 * 8.0 / (x.0 - old.0), x.1);
            if x.0 >= limit.secs || x.1 >= limit.bytes || cancel.load(Relaxed) || alive.load(Relaxed) == 0 { break; }
        }
        stop.store(true, Relaxed);
        (samples, p.join().unwrap_or_default())
    });
    if cancel.load(Relaxed) { return Err("已停止測試".into()); }
    let (total, bps) = (bytes.load(Relaxed), rate(&samples));
    // 中途被拒絕時，已量到的時間太短就不採用
    if total < 200_000 || samples.last().is_none_or(|s| s.0 < 1.0) { return Err(crate::util::lock(&error).take().unwrap_or_else(|| "幾乎沒有傳輸資料，請確認網路連線".into())); }
    Ok(Outcome { bps, ms: median(pings), bytes: total })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rate_skips_ramp() {
        let v: Vec<(f64, u64)> = (0..=8).map(|i| (i as f64, if i < 2 { 0 } else { (i - 2) as u64 * 1_000_000 })).collect();
        assert_eq!(rate(&v), 8e6);
        assert_eq!(rate(&[]), 0.0);
        assert_eq!(rate(&[(0.0, 0), (1.0, 1_000_000)]), 8e6);
    }
}
