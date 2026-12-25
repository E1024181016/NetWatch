//! DNS 比較：量各家的查詢速度，以及它把常用網站分配到多遠的機房，建議適合的一組
use crate::checkup::Finding;
use crate::probes::{self, dns_query, is_bogon};
use crate::util::{median, par, random_hex};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

pub struct Known { id: &'static str, name: &'static str, icon: &'static str, ip: [&'static str; 2], dot: Option<&'static str>, note: &'static str }
const fn k(id: &'static str, name: &'static str, icon: &'static str, ip: [&'static str; 2], dot: Option<&'static str>, note: &'static str) -> Known { Known { id, name, icon, ip, dot, note } }
static KNOWN: &[Known] = &[
    k("hinet", "中華電信", "hinet", ["168.95.1.1", "168.95.192.1"], None, ""),
    k("quad101", "TWNIC Quad101", "twnic", ["101.101.101.101", "101.102.103.104"], None, ""),
    k("cloudflare", "Cloudflare", "cloudflare", ["1.1.1.1", "1.0.0.1"], Some("one.one.one.one"), ""),
    k("google", "Google", "google", ["8.8.8.8", "8.8.4.4"], Some("dns.google"), ""),
    k("quad9", "Quad9", "quad9", ["9.9.9.9", "149.112.112.112"], Some("dns.quad9.net"), "會阻擋惡意網站"),
    k("opendns", "OpenDNS", "opendns", ["208.67.222.222", "208.67.220.220"], None, "會阻擋釣魚網站"),
];
/// 使用 CDN 的常用網站；同一個網址由不同 DNS 查詢，可能分配到不同機房
const SITES: [&str; 8] = ["www.google.com", "www.facebook.com", "www.apple.com", "www.microsoft.com", "d1.awsstatic.com", "www.bing.com", "steamcdn-a.akamaihd.net", "www.cloudflare.com"];
const FRESH: [&str; 6] = ["example.com", "example.net", "example.org", "example.com", "example.net", "example.org"];

/// hit 為有快取的查詢；miss 為第一次查的網址；cdn 為連到常用網站的平均時間
#[derive(Clone, Debug, Default)]
pub struct Score { pub hit: Option<f64>, pub miss: Option<f64>, pub cdn: Option<f64>, pub sent: usize, pub lost: usize, pub rewritten: bool }
impl Score {
    fn loss(&self) -> f64 { self.lost as f64 / self.sent.max(1) as f64 }
    /// 開啟一個新網站時與 DNS 有關的等候：一次查詢，加上建立連線與加密的兩趟來回。沒有回應時會等約 1 秒重送
    pub fn cost(&self) -> Option<f64> {
        let hit = self.hit.filter(|_| self.loss() < 0.5)?;
        Some(hit * 0.8 + self.miss.unwrap_or(hit) * 0.2 + self.cdn? * 2.0 + self.loss() * 1000.0)
    }
}
#[derive(Clone, Debug, Default, Serialize)]
pub struct Row {
    pub id: String, pub name: String, pub icon: Option<&'static str>, pub ip: String, pub ip2: Option<&'static str>, pub dot: Option<&'static str>, pub note: &'static str, pub current: bool,
    pub hit: Option<f64>, pub miss: Option<f64>, pub cdn: Option<f64>, pub loss: f64, pub cost: Option<f64>, pub level: &'static str, pub label: &'static str,
    #[serde(skip)] pub score: Score,
}
/// 差距在這個範圍內感覺不出來，也可能只是量測誤差
const SAME: f64 = 15.0;
/// 依預估等候排序並標示程度
pub fn order(mut rows: Vec<Row>) -> Vec<Row> {
    for r in &mut rows { let s = &r.score; (r.hit, r.miss, r.cdn, r.loss, r.cost) = (s.hit, s.miss, s.cdn, s.loss(), s.cost()); }
    rows.sort_by(|a, b| a.cost.unwrap_or(f64::MAX).total_cmp(&b.cost.unwrap_or(f64::MAX)));
    let best = rows.iter().filter(|r| !r.score.rewritten).find_map(|r| r.cost);
    for r in &mut rows {
        (r.level, r.label) = match (r.cost, best) {
            (None, _) => ("critical", "沒有回應"),
            _ if r.score.rewritten => ("warning", "會改寫查詢結果"),
            (Some(c), Some(b)) if c > b + 100.0 => ("serious", "明顯較慢"),
            (Some(c), Some(b)) if c > b + 40.0 => ("warning", "較慢"),
            _ => ("good", "適合"),
        };
    }
    rows
}
fn out(level: &'static str, title: String, detail: String) -> Finding { Finding { level, title, detail } }
/// rows 需已排序
pub fn judge(rows: &[Row]) -> Finding {
    // 只建議能填進設定的公共 DNS；差不多時維持原本的
    let Some(best) = rows.iter().find(|r| r.ip2.is_some() && r.cost.is_some() && !r.score.rewritten) else {
        return out("critical", "所有 DNS 都沒有回應".into(), "可能是網路中斷，或這個網路會擋下外部的 DNS。可以做一次網路體檢確認。".into());
    };
    let use_it = format!("建議改用 {}（{}、{}）。", best.name, best.ip, best.ip2.unwrap_or(""));
    let Some(cur) = rows.iter().find(|r| r.current) else {
        return out("good", format!("最快的是 {}", best.name), "讀不到目前使用的 DNS，無法比較是否需要更換。".into());
    };
    let (Some(c), Some(b)) = (cur.cost, best.cost) else { return out("critical", "目前使用的 DNS 沒有回應".into(), format!("這會讓網站打不開或等很久。{use_it}")) };
    if cur.score.rewritten { return out("warning", "目前的 DNS 會改寫查詢結果".into(), format!("查詢不存在的網址時，它仍回覆一個位址，可能把你導到其他頁面。{use_it}")); }
    let gain = c - b;
    if gain <= SAME { return out("good", "目前的 DNS 已經很適合，不用更換".into(), if gain <= 1.0 { "它是這次量測最快的，或與最快的沒有差別。".into() } else { format!("與最快的 {} 只差約 {} ms，換了也感覺不出來。", best.name, gain.round()) }); }
    let far = (cur.cdn.unwrap_or(0.0) - best.cdn.unwrap_or(0.0)) * 2.0;
    let lossy = (cur.loss - best.loss) * 1000.0;
    let why = if lossy > gain / 2.0 { format!("目前的 DNS 有 {}% 的查詢沒有回應。", (cur.loss * 100.0).round()) }
        else if far > gain / 2.0 { format!("目前的 DNS 會把部分網站分配到較遠的機房，連線平均要 {} ms，{} 是 {} ms。", cur.cdn.unwrap_or(0.0).round(), best.name, best.cdn.unwrap_or(0.0).round()) }
        else { format!("目前的 DNS 查詢較慢，{} 每次開新網站約可少等 {} ms。", best.name, gain.round()) };
    out("warning", format!("改用 {} 會比較快", best.name), format!("{why}{use_it}"))
}

struct Raw { hits: Vec<Option<f64>>, miss: Vec<Option<f64>>, /// 大型網站會輪流分配機房，因此保留每次查到的位址
    ips: Vec<Vec<String>>, rewritten: bool }
fn ask(ip: &str) -> Raw {
    // 第一次查詢讓對方放進快取，並取得它分配的位址
    let first = par(&SITES, |s| dns_query(ip, s));
    let valid = |r: &probes::Reply| r.status == "NOERROR" || r.status == "NXDOMAIN";
    let pick = |r: &probes::Reply| r.a().into_iter().find(|i| !is_bogon(i));
    let mut ips: Vec<Vec<String>> = first.iter().map(|r| pick(r).into_iter().collect()).collect();
    if !first.iter().any(valid) { return Raw { hits: vec![None; SITES.len()], miss: vec![], ips, rewritten: false }; }
    // 逐一查詢，避免同時送出互相影響
    let mut hits = vec![];
    for _ in 0..2 { for (s, l) in SITES.iter().zip(&mut ips) { let r = dns_query(ip, s); l.extend(pick(&r)); hits.push(r.ms.filter(|_| valid(&r))); } }
    let (mut miss, mut rewritten) = (vec![], false);
    for z in FRESH { let r = dns_query(ip, &format!("nw-{}.{z}", random_hex(6))); rewritten |= !r.ans.a.is_empty(); miss.push(r.ms.filter(|_| valid(&r))); }
    Raw { hits, miss, ips, rewritten }
}
/// system 為目前使用的 DNS，第一個優先
pub fn run(system: &[String], step: impl Fn(&str)) -> Value {
    let mut rows: Vec<Row> = KNOWN.iter().map(|x| Row { id: x.id.into(), name: x.name.into(), icon: Some(x.icon), ip: x.ip[0].into(), ip2: Some(x.ip[1]), dot: x.dot, note: x.note, ..Default::default() }).collect();
    if let Some(s) = system.first() {
        match KNOWN.iter().position(|x| x.ip.contains(&s.as_str())) {
            Some(i) => rows[i].current = true,
            None => rows.push(Row { id: "system".into(), name: if is_bogon(s) || s.starts_with("fe80") { "路由器" } else { "目前的 DNS" }.into(), ip: s.clone(), current: true, ..Default::default() }),
        }
    }
    step("查詢各家 DNS");
    let raw = par(&rows, |r| ask(&r.ip));
    step("連線到分配的機房");
    // 同一個位址只量一次，各家才能用相同的數字比較
    let all: Vec<&String> = raw.iter().flat_map(|r| r.ips.iter().flatten()).collect::<HashSet<_>>().into_iter().collect();
    let near: HashMap<&String, Option<f64>> = all.iter().copied().zip(par(&all, |ip| (0..3).filter_map(|_| probes::tcp_connect(ip, 443)).reduce(f64::min))).collect();
    // 只比較每一家都查得到的網站，避免少了較遠的網站反而看起來比較快
    let live: Vec<usize> = (0..raw.len()).filter(|i| raw[*i].ips.iter().filter(|l| !l.is_empty()).count() * 2 > SITES.len()).collect();
    let site = |i: usize, s: usize| { let v: Vec<f64> = raw[i].ips[s].iter().filter_map(|ip| near[ip]).collect(); (!v.is_empty()).then(|| v.iter().sum::<f64>() / v.len() as f64) };
    let both: Vec<usize> = (0..SITES.len()).filter(|s| live.iter().all(|i| site(*i, *s).is_some())).collect();
    for (i, (row, r)) in rows.iter_mut().zip(&raw).enumerate() {
        let v: Vec<f64> = if live.contains(&i) { both.iter().filter_map(|s| site(i, *s)).collect() } else { vec![] };
        let tries = || r.hits.iter().chain(&r.miss);
        row.score = Score { hit: median(r.hits.iter().copied()), miss: median(r.miss.iter().copied()), cdn: (!v.is_empty()).then(|| v.iter().sum::<f64>() / v.len() as f64), sent: tries().count(), lost: tries().filter(|x| x.is_none()).count(), rewritten: r.rewritten };
    }
    let rows = order(rows);
    json!({ "result": judge(&rows), "rows": rows, "sites": both.len() })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn row(name: &str, current: bool, public: bool, s: Score) -> Row { Row { id: name.into(), name: name.into(), ip: "192.0.2.1".into(), ip2: public.then_some("192.0.2.2"), current, score: s, ..Default::default() } }
    fn s(hit: f64, cdn: f64) -> Score { Score { hit: Some(hit), miss: Some(hit), cdn: Some(cdn), sent: 20, lost: 0, rewritten: false } }
    #[test]
    fn advice() {
        let j = |c: Score, b: Score| { let r = order(vec![row("路由器", true, false, c), row("甲", false, true, b)]); (judge(&r), r) };
        assert!(j(s(5.0, 8.0), s(4.0, 7.0)).0.title.contains("不用更換"));
        assert!(j(s(3.0, 6.0), s(4.0, 9.0)).0.level == "good");
        let (f, r) = j(s(4.0, 50.0), s(6.0, 7.0));
        assert!(f.title.contains("甲") && f.detail.contains("較遠的機房") && f.detail.contains("192.0.2.2") && r[0].name == "甲" && r[1].level == "warning");
        assert!(j(s(120.0, 7.0), s(5.0, 7.0)).0.detail.contains("查詢較慢"));
        assert!(j(Score { lost: 4, ..s(4.0, 7.0) }, s(5.0, 7.0)).0.detail.contains("20%"));
        assert_eq!(j(Score { sent: 8, lost: 8, ..Default::default() }, s(5.0, 7.0)).0.level, "critical");
        assert!(j(Score { rewritten: true, ..s(1.0, 1.0) }, s(5.0, 7.0)).0.title.contains("改寫"));
    }
    #[test]
    fn edge_cases() {
        // 會改寫結果的 DNS 再快也不建議
        let r = order(vec![row("甲", false, true, Score { rewritten: true, ..s(1.0, 1.0) }), row("乙", true, true, s(5.0, 7.0))]);
        assert!(judge(&r).level == "good" && r[0].level == "warning");
        assert_eq!(judge(&order(vec![row("甲", false, true, Score::default())])).title, "所有 DNS 都沒有回應");
        assert!(judge(&order(vec![row("甲", false, true, s(5.0, 7.0))])).detail.contains("讀不到"));
        assert_eq!(KNOWN.iter().flat_map(|k| k.ip).collect::<HashSet<_>>().len(), KNOWN.len() * 2);
    }
}
