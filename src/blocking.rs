use crate::config::{Platform, Resolver};
use crate::probes::{dns_query, Reply};
use crate::util::{get_text, par, random_hex};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::net::Ipv4Addr;

/// TWNIC DNS RPZ 的封鎖頁位址：解析到這裡就代表網域被停止解析
pub const BLOCK_IP: Ipv4Addr = Ipv4Addr::new(182, 173, 0, 181);
const LIST_URL: &str = "https://opdadm.moi.gov.tw/api/v1/no-auth/resource/api/dataset/29E8E643-88ED-4952-B21E-BD42A3B7108C/resource/D25B430C-5290-4FD4-B009-D142BDBD1042/download";

/// 接受網址或網域，回傳 ASCII 網域
pub fn clean_domain(input: &str) -> Option<String> {
    let s = input.trim();
    if s.is_empty() || s.len() > 2000 { return None; }
    let u = if crate::re!(r"(?i)^[a-z][a-z0-9+.-]*://").is_match(s) { s.to_string() } else { format!("http://{s}") };
    let h = url::Url::parse(&u).ok()?.host_str()?.trim_end_matches('.').to_lowercase();
    (h.len() <= 253 && crate::re!(r"^([a-z0-9_]([a-z0-9_-]{0,61}[a-z0-9_])?\.)+[a-z][a-z0-9-]*[a-z0-9]$").is_match(&h)).then_some(h)
}
pub fn classify(r: &Reply) -> &'static str {
    if r.ans.a.contains(&BLOCK_IP) { return "blocked"; }
    match r.status.as_str() { "NOERROR" => if r.ans.a.is_empty() { "empty" } else { "ok" }, "NXDOMAIN" => "nx", _ => "fail" }
}
#[derive(Serialize, Clone)]
pub struct Row { pub name: String, pub icon: Option<String>, pub ip: String, pub group: String, pub result: &'static str, pub a: Vec<String> }
pub fn judge(rows: &[Row]) -> (&'static str, String) {
    let n = |g: &str, k: &str| rows.iter().filter(|r| r.group == g && r.result == k).count();
    let total = |g: &str| rows.iter().filter(|r| r.group == g).count();
    let (blocked, alive) = (n("tw", "blocked"), total("tw") - n("tw", "fail"));
    if blocked > 0 { return ("blocked", if blocked == alive { "台灣的 DNS 封鎖了這個網域".into() } else { format!("台灣 {alive} 台 DNS 中有 {blocked} 台封鎖這個網域") }); }
    if alive == 0 || n("global", "fail") == total("global") { return ("unknown", "DNS 沒有回應，無法判斷".into()); }
    let (g, t) = (n("global", "ok"), n("tw", "ok"));
    if g > 0 && t == 0 { return ("differs", "國外查得到、台灣查不到，但沒有導向已知的封鎖位址，原因不明".into()); }
    if g == 0 && t == 0 { return ("none", if n("global", "nx") + n("tw", "nx") > 0 { "這個網域不存在，國內外都查不到" } else { "沒有被封鎖。這個網域本身沒有 IPv4 位址，國內外結果一致" }.into()); }
    ("ok", "沒有被封鎖，國內外都查得到".into())
}
type Query<'a> = &'a (dyn Fn(&str, &str) -> Reply + Sync);
pub fn check_domain(domain: &str, resolvers: &[Resolver], q: Query) -> Vec<Row> {
    par(resolvers, |r| { let ip = r.ip.clone().unwrap_or_default(); let x = q(&ip, domain); Row { name: r.name.clone(), icon: r.icon.clone(), group: r.group.clone(), result: classify(&x), a: x.a().into_iter().take(3).collect(), ip } })
}
pub struct Checked { pub p: Platform, pub by: Vec<String>, pub answered: usize, pub total: usize }
/// 主網域與隨機子網域都查：整個網域被封時，連不存在的子網域也會導向封鎖位址
pub fn check_platforms(ps: &[Platform], resolvers: &[Resolver], q: Query) -> Vec<Checked> {
    ps.iter().map(|p| {
        let names = [p.domain.clone(), format!("nw{}.{}", random_hex(5), p.domain)];
        let asks: Vec<_> = resolvers.iter().flat_map(|r| names.iter().map(move |n| (r, n))).collect();
        let res = par(&asks, |(r, n)| classify(&q(r.ip.as_deref().unwrap_or(""), n)));
        let per: Vec<_> = resolvers.iter().zip(res.chunks(2)).collect();
        Checked { p: p.clone(), by: per.iter().filter(|(_, x)| x.contains(&"blocked")).map(|(r, _)| r.name.clone()).collect(), answered: per.iter().filter(|(_, x)| x.iter().any(|k| *k != "fail")).count(), total: per.len() }
    }).collect()
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
pub struct Block { pub since: i64, pub clean: i64 }
/// 封鎖立即通知；解除需連續兩回合都乾淨，因為同一位址背後的多台伺服器不會同時更新
pub fn update_blocks(prev: &BTreeMap<String, Block>, round: &[Checked], now: i64) -> (BTreeMap<String, Block>, Vec<crate::services::Alert>) {
    let (mut next, mut alerts) = (prev.clone(), vec![]);
    for c in round {
        let (d, was) = (&c.p.domain, prev.get(&c.p.domain));
        if !c.by.is_empty() {
            if was.is_none() { alerts.push(("critical", format!("共用平台遭 DNS 封鎖：{}", c.p.name), format!("{d} 在{}被導向封鎖位址，使用這個平台的網站與 App 可能打不開。", c.by.join("、")))); }
            next.insert(d.clone(), Block { since: was.map_or(now, |w| w.since), clean: 0 });
        } else if let Some(w) = was && c.answered == c.total {
            if w.clean >= 1 { next.remove(d); alerts.push(("good", format!("DNS 封鎖已解除：{}", c.p.name), format!("{d} 恢復正常解析，偵測到的封鎖時間約 {} 分鐘。", ((now - w.since) as f64 / 60e3).round().max(1.0)))); }
            else { next.insert(d.clone(), Block { clean: 1, ..w.clone() }); }
        }
    }
    (next, alerts)
}

// ---------- 警政署公開清單 ----------
#[derive(Clone, Debug)]
pub struct Listed { pub ym: String, pub domain: String, pub kind: String }
pub fn parse_list(csv: &str) -> Result<Vec<Listed>, String> {
    let mut lines = csv.trim_start_matches('\u{feff}').lines();
    if !crate::re!(r#"^"?民國年月"?,"?網域"?,"?網站性質"?"#).is_match(lines.next().unwrap_or("")) { return Err("清單格式已變更".into()); }
    let rows: Vec<_> = lines.filter_map(|l| {
        let mut f = l.split(',').map(|x| x.trim_matches('"').trim());
        let (ym, d, k) = (f.next()?, f.next()?, f.next().unwrap_or(""));
        (ym.len() == 5 && ym.bytes().all(|b| b.is_ascii_digit()) && !d.is_empty()).then(|| Listed { ym: ym.into(), domain: d.to_lowercase(), kind: k.into() })
    }).collect();
    if rows.len() < 1000 { return Err("清單內容異常".into()); }
    Ok(rows)
}
pub fn list_stats(rows: &[Listed], ps: &[Platform]) -> serde_json::Value {
    let mut months = BTreeMap::<&str, usize>::new();
    for r in rows { *months.entry(&r.ym).or_default() += 1; }
    let have: HashSet<&str> = rows.iter().map(|r| r.domain.as_str()).collect();
    let (first, last) = (months.first_key_value(), months.last_key_value());
    serde_json::json!({ "total": rows.len(), "last": last.map(|x| x.0), "lastCount": last.map(|x| x.1), "first": first.map(|x| x.0), "shared": ps.iter().map(|p| p.domain.as_str()).filter(|d| have.contains(d)).collect::<Vec<_>>() })
}
pub fn fetch_list() -> Result<Vec<Listed>, String> { parse_list(&get_text(LIST_URL, 90)?) }
/// a.b.example.com → 自己與各層上層網域
pub fn parents(d: &str) -> Vec<String> { let p: Vec<_> = d.split('.').collect(); (0..p.len().saturating_sub(1)).map(|i| p[i..].join(".")).collect() }
pub fn ask(ip: &str, name: &str) -> Reply { dns_query(ip, name) }

#[cfg(test)]
mod tests {
    use super::*;
    use crate::probes::Answer;
    fn rep(s: &str, a: &[&str]) -> Reply { Reply { status: s.into(), ms: None, ans: Answer { a: a.iter().map(|x| x.parse().unwrap()).collect(), ..Default::default() } } }
    /// h、q 為台灣，c 為國外；b 封鎖、n 不存在、t 逾時、o 正常、e 空
    fn by(m: &str) -> impl Fn(&str, &str) -> Reply + Sync {
        let m = m.to_string();
        move |ip, _| match m.chars().nth("hqc".find(ip).unwrap()).unwrap() { 'b' => rep("NOERROR", &["182.173.0.181"]), 'n' => rep("NXDOMAIN", &[]), 't' => rep("TIMEOUT", &[]), 'e' => rep("NOERROR", &[]), _ => rep("NOERROR", &["1.2.3.4"]) }
    }
    fn rs() -> Vec<Resolver> { [("H", "h", "tw"), ("Q", "q", "tw"), ("C", "c", "global")].map(|(n, i, g)| Resolver { name: n.into(), ip: Some(i.into()), group: g.into(), ..Default::default() }).into() }
    fn plat(d: &str) -> Vec<Platform> { vec![Platform { name: "P".into(), domain: d.into(), icon: None }] }
    #[test]
    fn domains() {
        assert_eq!(clean_domain(" https://User@Www.Example.com:8080/a?b=1 ").as_deref(), Some("www.example.com"));
        assert_eq!(clean_domain("測試.tw").as_deref(), Some("xn--g6w251d.tw"));
        for x in ["", "localhost", "192.168.1.1", "a b.com", "-a.com", &("x".repeat(64) + ".com"), "[::1]"] { assert_eq!(clean_domain(x), None, "{x}"); }
        assert_eq!(parents("a.b.com"), ["a.b.com", "b.com"]);
    }
    #[test]
    fn single() {
        for (m, want) in [("bbo", "blocked"), ("boo", "blocked"), ("ooo", "ok"), ("nno", "differs"), ("nnn", "none"), ("tto", "unknown")] { assert_eq!(judge(&check_domain("x.com", &rs(), &by(m))).0, want, "{m}"); }
    }
    #[test]
    fn platforms() {
        let (p, r) = (plat("cloudfront.net"), &rs()[..2]);
        let run = |m| check_platforms(&p, r, &by(m));
        let (bad, clean, off) = (run("beo"), run("eeo"), run("tto"));
        assert_eq!(bad[0].by, ["H"]);
        let none = BTreeMap::new();
        assert_eq!(update_blocks(&none, &clean, 0).1.len(), 0);
        let (s, a) = update_blocks(&none, &bad, 0);
        assert_eq!(a.len(), 1);
        assert_eq!(update_blocks(&s, &bad, 1).1.len(), 0);
        assert!(!update_blocks(&update_blocks(&s, &off, 1).0, &off, 2).0.is_empty(), "斷網不算解除");
        let (s, a) = update_blocks(&s, &clean, 60_000);
        assert_eq!(a.len(), 0);
        let (s, a) = update_blocks(&s, &clean, 94 * 60_000);
        assert!(a[0].2.contains("94 分鐘") && s.is_empty());
        let sub = check_platforms(&plat("pages.dev"), &rs()[..1], &|_, n| if n == "bad.pages.dev" { rep("NOERROR", &["182.173.0.181"]) } else { rep("NXDOMAIN", &[]) });
        assert!(sub[0].by.is_empty());
    }
    #[test]
    fn list() {
        let mut csv = "\u{feff}民國年月,網域,網站性質,法律依據,聲請單位\r\n".to_string();
        for i in 0..1000 { csv += &format!("11412,a{i}.com,金融保險,x,y\r\n"); }
        csv += "11512,cloudfront.net,資訊服務,x,y\r\n";
        let s = list_stats(&parse_list(&csv).unwrap(), &plat("cloudfront.net"));
        assert_eq!(s, serde_json::json!({"total": 1001, "last": "11512", "lastCount": 1, "first": "11412", "shared": ["cloudfront.net"]}));
        assert!(parse_list("<html>").is_err() && parse_list(&csv[..200]).is_err());
    }
}
