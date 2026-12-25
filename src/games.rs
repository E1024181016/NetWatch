//! 遊戲連線品質：量到遊戲業者公開節點的延遲、抖動與丟包
use crate::checkup::Finding;
use crate::util::{get_json, median, par};
use crate::{os, probes};
use serde::Serialize;
use serde_json::{json, Value};
use std::net::Ipv4Addr;
use std::time::{Duration, Instant};

const COUNT: usize = 30;
const GAP: Duration = Duration::from_millis(200);
const SDR: &str = "https://api.steampowered.com/ISteamApps/GetSDRConfig/v1/?appid=730";

/// at 為主機名稱；Steam 為機房代號，位址取自官方清單
pub struct Spot { pub name: &'static str, pub at: &'static str }
pub struct Game { pub id: &'static str, pub name: &'static str, pub note: &'static str, port: Option<u16>, pub spots: &'static [Spot] }
const fn s(name: &'static str, at: &'static str) -> Spot { Spot { name, at } }
pub static GAMES: &[Game] = &[
    Game { id: "steam", name: "CS2、Dota 2（Steam）", port: None, note: "量到 Valve 官方的 Steam 中繼站，官方配對會經由這些節點連線。",
        spots: &[s("香港", "hkg"), s("東京", "tyo"), s("首爾", "seo"), s("新加坡", "sgp"), s("雪梨", "syd"), s("洛杉磯", "lax"), s("西雅圖", "sea"), s("法蘭克福", "fra")] },
    Game { id: "fortnite", name: "要塞英雄（Fortnite）", port: None, note: "量到 Epic 提供給遊戲選擇伺服器區域用的測試節點。",
        spots: &[s("亞洲", "ping-asia.ds.on.epicgames.com"), s("大洋洲", "ping-oce.ds.on.epicgames.com"), s("北美西部", "ping-naw.ds.on.epicgames.com"), s("北美中部", "ping-nac.ds.on.epicgames.com"), s("北美東部", "ping-nae.ds.on.epicgames.com"), s("歐洲", "ping-eu.ds.on.epicgames.com"), s("巴西", "ping-br.ds.on.epicgames.com")] },
    Game { id: "ffxiv", name: "Final Fantasy XIV 國際版", port: Some(54994), note: "量到各資料中心的登入伺服器，與遊戲伺服器位於同一地區。",
        spots: &[s("日本", "neolobby01.ffxiv.com"), s("大洋洲", "neolobby09.ffxiv.com"), s("北美", "neolobby02.ffxiv.com"), s("歐洲", "neolobby06.ffxiv.com")] },
    Game { id: "cloud", name: "其他遊戲（AWS 機房）", port: Some(443), note: "許多連線遊戲把伺服器放在 AWS，可用來估計到各地區的品質，但不代表特定遊戲的實際位置。",
        spots: &[s("台北", "dynamodb.ap-east-2.amazonaws.com"), s("香港", "dynamodb.ap-east-1.amazonaws.com"), s("東京", "dynamodb.ap-northeast-1.amazonaws.com"), s("首爾", "dynamodb.ap-northeast-2.amazonaws.com"), s("新加坡", "dynamodb.ap-southeast-1.amazonaws.com"), s("雪梨", "dynamodb.ap-southeast-2.amazonaws.com"), s("奧勒岡", "dynamodb.us-west-2.amazonaws.com"), s("維吉尼亞", "dynamodb.us-east-1.amazonaws.com"), s("法蘭克福", "dynamodb.eu-central-1.amazonaws.com")] },
];
pub fn game(id: &str) -> Option<&'static Game> { GAMES.iter().find(|g| g.id == id) }

/// 官方清單每個機房有多個中繼站，保留前三個
pub fn parse_relays(j: &Value) -> Result<Value, String> {
    let m: serde_json::Map<String, Value> = j["pops"].as_object().ok_or("格式已變更")?.iter()
        .map(|(k, p)| (k.clone(), json!(p["relays"].as_array().into_iter().flatten().filter_map(|r| r["ipv4"].as_str()).filter(|i| i.parse::<Ipv4Addr>().is_ok()).take(3).collect::<Vec<_>>())))
        .filter(|(_, v)| v.as_array().is_some_and(|a| !a.is_empty())).collect();
    if m.is_empty() { Err("格式已變更".into()) } else { Ok(m.into()) }
}
pub fn fetch_relays() -> Result<Value, String> { parse_relays(&get_json(SDR, 20)?) }

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Quality { pub ms: Option<f64>, pub jitter: Option<f64>, pub sent: usize, pub lost: usize }
/// 抖動為相鄰兩次延遲差距的平均；中間有丟包時不跨過去比
pub fn quality(v: &[Option<f64>]) -> Quality {
    let d: Vec<f64> = v.windows(2).filter_map(|w| Some((w[1]? - w[0]?).abs())).collect();
    Quality { ms: median(v.iter().copied()), jitter: (!d.is_empty()).then(|| d.iter().sum::<f64>() / d.len() as f64), sent: v.len(), lost: v.iter().filter(|x| x.is_none()).count() }
}
fn echo(ip: Ipv4Addr) -> Option<f64> { os::echo(ip, 128, 1000).filter(|e| e.end).map(|e| e.ms as f64) }
/// 固定間隔送出，與遊戲持續傳送小封包的情形相近
fn sample(n: usize, f: impl Fn() -> Option<f64>) -> Vec<Option<f64>> {
    (0..n).map(|i| { let t = Instant::now(); let r = f(); if i + 1 < n { std::thread::sleep(GAP.saturating_sub(t.elapsed())); } r }).collect()
}

/// 0 最好；門檻為一般連線遊戲的經驗值
pub fn rank(q: &Quality) -> usize {
    let (Some(ms), j) = (q.ms, q.jitter.unwrap_or(0.0)) else { return 4 };
    let loss = q.lost as f64 / q.sent.max(1) as f64;
    if ms <= 50.0 && j <= 8.0 && q.lost == 0 { 0 } else if ms <= 100.0 && j <= 20.0 && loss <= 0.04 { 1 } else if ms <= 180.0 && j <= 40.0 && loss <= 0.1 { 2 } else { 3 }
}
const LEVEL: [(&str, &str); 5] = [("good", "很適合"), ("good", "順暢"), ("warning", "會有延遲感"), ("serious", "不建議"), ("critical", "沒有回應")];

#[derive(Clone, Debug, Serialize)]
pub struct Row { pub name: String, pub level: &'static str, pub label: &'static str, pub ms: Option<f64>, pub jitter: Option<f64>, pub loss: f64 }
fn shaky(q: &Quality) -> bool { q.ms.is_some() && (q.jitter.unwrap_or(0.0) > 15.0 || q.lost * 10 > q.sent) }
/// gateway：到路由器的品質，用來分辨是不是家裡的無線網路不穩
pub fn judge(l: &[(String, Quality)], gateway: Option<&Quality>) -> Finding {
    let out = |level, title: String, detail: String| Finding { level, title, detail };
    let live: Vec<_> = l.iter().filter(|x| x.1.ms.is_some()).collect();
    let Some((name, q)) = live.iter().min_by(|a, b| rank(&a.1).cmp(&rank(&b.1)).then(a.1.ms.unwrap_or(0.0).total_cmp(&b.1.ms.unwrap_or(0.0)))) else {
        return out("critical", "伺服器都沒有回應".into(), "可能是網路中斷，或這個網路會擋下 ping。可以做一次網路體檢確認。".into());
    };
    let (ms, j, loss) = (q.ms.unwrap_or(0.0).round(), q.jitter.unwrap_or(0.0), (q.lost as f64 / q.sent.max(1) as f64 * 100.0).round());
    let r = rank(q);
    let mut d = format!("延遲 {ms} ms，抖動 {j:.1} ms，丟包 {loss}%。{}", ["射擊、格鬥等講求反應的遊戲也沒問題。", "一般連線遊戲沒問題，講求反應的遊戲可能略有差距。", "回合制或休閒遊戲可以玩，射擊與格鬥遊戲會感覺到延遲。", "連線遊戲容易瞬移或斷線。"][r]);
    if live.iter().filter(|x| shaky(&x.1)).count() * 2 > live.len() {
        d += if gateway.is_some_and(|g| g.jitter.unwrap_or(0.0) > 8.0 || g.ms.unwrap_or(0.0) > 30.0) { "多數伺服器都不穩，而且到路由器這段就在波動，多半是 Wi-Fi 干擾，建議改接網路線。" } else { "多數伺服器都不穩，問題可能在自己的線路，請先停止下載或上傳後再測一次。" };
    }
    out(LEVEL[r].0, if r == 3 { "目前不適合連線對戰".into() } else { format!("建議選{name}：{}", LEVEL[r].1) }, d)
}

/// relays：Steam 各機房的中繼站位址
pub fn run(g: &Game, relays: &Value) -> Value {
    let gateway = std::thread::spawn(|| os::default_gateway().map(|ip| quality(&sample(COUNT, || echo(ip)))));
    let l = par(g.spots, |s| {
        let ips: Vec<Ipv4Addr> = if g.id == "steam" { relays[s.at].as_array().into_iter().flatten().filter_map(|x| x.as_str()?.parse().ok()).collect() } else { probes::resolve_host(s.at).and_then(|i| i.parse().ok()).into_iter().collect() };
        let q = match (ips.iter().find(|ip| echo(**ip).is_some() || echo(**ip).is_some()), ips.first(), g.port) {
            (Some(ip), ..) => quality(&sample(COUNT, || echo(*ip))),
            // 不回應 ping 的網路改量連線時間
            (None, Some(ip), Some(p)) => quality(&sample(10, || probes::tcp_connect(&ip.to_string(), p).filter(|m| *m < 1000.0))),
            _ => Quality::default(),
        };
        (s.name.to_string(), q)
    });
    let gw = gateway.join().ok().flatten();
    let mut rows: Vec<Row> = l.iter().map(|(n, q)| { let (level, label) = LEVEL[rank(q)]; Row { name: n.clone(), level, label, ms: q.ms, jitter: q.jitter, loss: q.lost as f64 / q.sent.max(1) as f64 } }).collect();
    rows.sort_by(|a, b| a.ms.unwrap_or(f64::MAX).total_cmp(&b.ms.unwrap_or(f64::MAX)));
    json!({ "game": g.id, "name": g.name, "rows": rows, "result": judge(&l, gw.as_ref()) })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn q(ms: f64, j: f64, lost: usize) -> Quality { Quality { ms: Some(ms), jitter: Some(j), sent: 30, lost } }
    #[test]
    fn jitter_and_loss() {
        let r = quality(&[Some(10.0), Some(14.0), None, Some(30.0), Some(28.0)]);
        assert_eq!(r, Quality { ms: Some(28.0), jitter: Some(3.0), sent: 5, lost: 1 });
        assert_eq!(quality(&[None, None]), Quality { sent: 2, lost: 2, ..Default::default() });
    }
    #[test]
    fn ranks() {
        assert_eq!([q(30.0, 2.0, 0), q(30.0, 2.0, 1), q(150.0, 2.0, 0), q(30.0, 60.0, 0), q(30.0, 2.0, 5), Quality::default()].map(|x| rank(&x)), [0, 1, 2, 3, 3, 4]);
    }
    #[test]
    fn verdicts() {
        let l = |v: Vec<Quality>| v.into_iter().enumerate().map(|(i, x)| (["甲", "乙", "丙"][i].to_string(), x)).collect::<Vec<_>>();
        assert!(judge(&l(vec![q(80.0, 1.0, 0), q(30.0, 1.0, 0)]), None).title.contains("乙"));
        // 較近但不穩的伺服器不推薦
        assert!(judge(&l(vec![q(80.0, 1.0, 0), q(30.0, 50.0, 0)]), None).title.contains("甲"));
        let bad = l(vec![q(60.0, 30.0, 0), q(70.0, 30.0, 0)]);
        assert!(judge(&bad, Some(&q(10.0, 20.0, 0))).detail.contains("Wi-Fi") && !judge(&bad, Some(&q(1.0, 0.5, 0))).detail.contains("Wi-Fi"));
        assert_eq!(judge(&l(vec![Quality::default()]), None).level, "critical");
    }
    #[test]
    fn relay_list() {
        let v = parse_relays(&json!({ "pops": { "tyo": { "relays": [{ "ipv4": "1.2.3.4" }, { "ipv4": "x" }] }, "pek": {} } })).unwrap();
        assert_eq!(v, json!({ "tyo": ["1.2.3.4"] }));
        assert!(parse_relays(&json!({})).is_err());
        assert_eq!(GAMES.iter().map(|g| g.id).collect::<std::collections::HashSet<_>>().len(), GAMES.len());
    }
}
