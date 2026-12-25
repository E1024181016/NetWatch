//! 網速測試：連到各地業者公開的測速點，同時量滿載時的延遲
use crate::probes;
use crate::util::{median, secs};
use std::io::{Error, Read};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const WORKERS: usize = 6;

/// 測速點。up 為空代表只提供下載；都是業者公開供測速使用的檔案
pub struct Node { pub id: &'static str, pub name: &'static str, pub org: &'static str, pub group: &'static str, pub host: &'static str, down: &'static str, up: &'static str }
const fn n(id: &'static str, name: &'static str, org: &'static str, group: &'static str, host: &'static str, down: &'static str, up: &'static str) -> Node { Node { id, name, org, group, host, down, up } }
const VULTR: &str = "/vultr.com.100MB.bin";
const LIBRE: (&str, &str) = ("/backend/garbage.php?ckSize=20", "/backend/empty.php");
pub static NODES: &[Node] = &[
    n("auto", "自動選擇最近的節點", "Cloudflare", "最近", "speed.cloudflare.com", "/__down?bytes=20000000", "/__up"),
    n("hinet", "台灣", "中華電信", "台灣", "http.speed.hinet.net", "/test_100m.zip", ""),
    n("tyo", "東京", "DataPacket", "東亞", "tyo.download.datapacket.com", "/100mb.bin", ""),
    n("osk", "大阪", "Vultr", "東亞", "osk-jp-ping.vultr.com", VULTR, ""),
    n("sel", "首爾", "Vultr", "東亞", "sel-kor-ping.vultr.com", VULTR, ""),
    n("hkg", "香港", "DataPacket", "東亞", "hkg.download.datapacket.com", "/100mb.bin", ""),
    n("sin", "新加坡", "DataPacket", "東南亞與南亞", "sin.download.datapacket.com", "/100mb.bin", ""),
    n("bom", "孟買", "Vultr", "東南亞與南亞", "bom-in-ping.vultr.com", VULTR, ""),
    n("syd", "雪梨", "Vultr", "大洋洲", "syd-au-ping.vultr.com", VULTR, ""),
    n("lax", "洛杉磯", "Clouvider", "美洲", "la.speedtest.clouvider.net", LIBRE.0, LIBRE.1),
    n("nyc", "紐約", "Clouvider", "美洲", "nyc.speedtest.clouvider.net", LIBRE.0, LIBRE.1),
    n("tor", "多倫多", "Vultr", "美洲", "tor-ca-ping.vultr.com", VULTR, ""),
    n("sao", "聖保羅", "Vultr", "美洲", "sao-br-ping.vultr.com", VULTR, ""),
    n("lon", "倫敦", "Clouvider", "歐洲與非洲", "lon.speedtest.clouvider.net", LIBRE.0, LIBRE.1),
    n("fra", "法蘭克福", "DataPacket", "歐洲與非洲", "fra.download.datapacket.com", "/100mb.bin", ""),
    n("jnb", "約翰尼斯堡", "Vultr", "歐洲與非洲", "jnb-za-ping.vultr.com", VULTR, ""),
];
pub fn node(id: &str) -> Option<&'static Node> { NODES.iter().find(|n| n.id == id) }
impl Node {
    pub fn uploads(&self) -> bool { !self.up.is_empty() }
    /// 單次上傳的大小；LibreSpeed 節點超過約 4 MB 會拒收
    fn chunk(&self) -> u64 { if self.up == LIBRE.1 { 4_000_000 } else { 20_000_000 } }
}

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
    let r = agent(ip)?.get(&format!("https://{}/__down?bytes=0", NODES[0].host)).call().map_err(reason)?;
    Ok(r.header("cf-ray").and_then(|x| x.rsplit('-').next()).filter(|x| x.len() == 3).map(str::to_lowercase))
}
fn refused(wait: Option<u64>) -> String {
    format!("這個測速點因測試量較大而暫停服務，{}可以先選其他節點", wait.map_or("請稍後再試，也".into(), |s| format!("約 {} 分鐘後恢復，", s.div_ceil(60))))
}
fn reason(e: ureq::Error) -> String {
    match e { ureq::Error::Status(403 | 429, r) => refused(r.header("retry-after").and_then(|x| x.parse().ok())), e => format!("測速服務：{}", crate::util::http_error(e)) }
}
/// tick 每 0.25 秒收到目前速度（bit/秒）與已用流量
pub fn run(node: &Node, ip: &str, way: Way, limit: &Limit, cancel: &AtomicBool, tick: impl Fn(f64, u64)) -> Result<Outcome, String> {
    let (bytes, stop, alive, error) = (AtomicU64::new(0), AtomicBool::new(false), AtomicU64::new(WORKERS as u64), Mutex::new(None));
    let mut block = vec![0u8; 65_536];
    let _ = getrandom::fill(&mut block);
    let agent = agent(ip)?;
    let work = || {
        let (mut buf, mut fails) = (vec![0u8; 65_536], 0);
        while !stop.load(Relaxed) {
            let r = if way == Way::Down {
                agent.get(&format!("https://{}{}", node.host, node.down)).call().map(|r| {
                    let mut s = r.into_reader();
                    while !stop.load(Relaxed) { match s.read(&mut buf) { Ok(n) if n > 0 => { bytes.fetch_add(n as u64, Relaxed); } _ => break } }
                })
            } else {
                agent.post(&format!("https://{}{}", node.host, node.up)).set("content-type", "application/octet-stream").set("content-length", &node.chunk().to_string()).send(Feed { left: node.chunk(), sent: &bytes, stop: &stop, block: &block }).map(drop)
            };
            match r {
                Err(_) if stop.load(Relaxed) => break,
                Err(e) => { let end = matches!(e, ureq::Error::Status(..)); *crate::util::lock(&error) = Some(reason(e)); fails += 1; if end || fails >= 3 { break; } }
                Ok(()) => fails = 0,
            }
        }
        alive.fetch_sub(1, Relaxed);
    };
    let (samples, cut, pings) = std::thread::scope(|s| {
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
        let cut = alive.load(Relaxed) == 0;
        stop.store(true, Relaxed);
        (samples, cut, p.join().unwrap_or_default())
    });
    if cancel.load(Relaxed) { return Err("已停止測試".into()); }
    let (total, bps) = (bytes.load(Relaxed), rate(&samples));
    // 中途被拒絕時，已量到的時間太短就不採用
    if total < 200_000 || samples.last().is_none_or(|s| s.0 < 1.0 || (cut && s.0 < 3.0)) { return Err(crate::util::lock(&error).take().unwrap_or_else(|| "幾乎沒有傳輸資料，請確認網路連線".into())); }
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
        assert!(refused(Some(2485)).contains("約 42 分鐘") && refused(None).contains("稍後"));
        assert_eq!((node("lax").unwrap().chunk(), node("auto").unwrap().chunk()), (4_000_000, 20_000_000));
        assert_eq!(rate(&[(0.0, 0), (1.0, 1_000_000)]), 8e6);
    }
}
