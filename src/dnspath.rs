use crate::config::Resolver;
use crate::probes::{dns_ask, lookup, TXT};
use crate::re;
use crate::routes::{place_of, Place, Segment};
use crate::util::{lock, now, DAY};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use std::sync::Mutex;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
pub struct Site { pub code: Option<String>, pub city: Option<String>, pub cc: Option<String>, pub at: Option<[f64; 2]> }
impl Site { pub fn place(&self) -> Place { Place { city: self.city.clone(), cc: self.cc.clone(), at: self.at } } }

/// 由機房代號找出城市，例如 tpe03、ns1.tw-tpe.k.ripe.net、nnn1-jptyo-1b、res725.qsin6
pub fn site_of(raw: &str) -> Site {
    let (s, code) = (raw.to_lowercase(), Some(raw.to_string()));
    if s.contains("twix") || s.contains("tpix") { return Site { code, cc: Some("tw".into()), ..Default::default() }; } // 台灣的網際網路交換中心
    for part in s.split(|c: char| !c.is_ascii_alphanumeric()) {
        let t = part.trim_end_matches(|c: char| c.is_ascii_digit());
        if !t.bytes().all(|b| b.is_ascii_lowercase()) { continue; }
        let p = match t.len() { 3 => place_of(t), 4 if t.starts_with('q') => place_of(&t[1..]), 5 => place_of(&t[2..]).filter(|p| p.cc.as_deref() == Some(&t[..2])), _ => None };
        if let Some(p) = p { return Site { code, city: p.city, cc: p.cc, at: p.at }; }
    }
    Site { code, ..Default::default() }
}
pub fn find_range(table: &str, ip: &str) -> Option<String> {
    let num = |s: &str| s.parse::<std::net::Ipv4Addr>().ok().map(u32::from);
    let n = num(ip)?;
    re!(r"(\d+\.\d+\.\d+\.\d+)/(\d+) ([a-z]{3})\b").captures_iter(table).find(|c| {
        let bits: u32 = c[2].parse().unwrap_or(0);
        (1..=32).contains(&bits) && num(&c[1]).is_some_and(|x| x >> (32 - bits) == n >> (32 - bits))
    }).map(|c| c[3].to_string())
}
static GOOGLE: Mutex<(i64, String)> = Mutex::new((0, String::new()));
/// 業者沒有提供時回傳 None
pub fn find_site(r: &Resolver) -> Option<Site> {
    let ip = r.ip.as_deref()?;
    let txt = |name: &str, class| dns_ask(ip, name, TXT, class, class == 1).ans.txt;
    match r.locate.as_deref() {
        Some("google") => {
            // 回應另含使用者的網段（edns0-client-subnet），只取 Google 自己的位址
            let me = txt("o-o.myaddr.l.google.com", 1).into_iter().find(|x| re!(r"^\d+\.\d+\.\d+\.\d+$").is_match(x))?;
            let mut g = lock(&GOOGLE);
            if now() - g.0 > DAY && let Some(a) = lookup("locations.publicdns.goog", TXT).filter(|a| !a.txt.is_empty()) { *g = (now(), a.txt.join(" ")); }
            find_range(&g.1, &me).map(|c| site_of(&c))
        }
        Some("opendns") => txt("debug.opendns.com", 1).iter().find_map(|x| x.strip_prefix("server ").map(site_of)),
        _ => {
            let mut raw = None;
            for n in ["id.server", "hostname.bind"] {
                let s = txt(n, 3).first().filter(|x| !x.is_empty()).map(|x| site_of(x));
                if s.as_ref().is_some_and(|s| s.cc.is_some()) { return s; }
                raw = raw.or(s);
            }
            raw
        }
    }
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Cables { pub via: Option<String>, pub basis: Option<&'static str>, pub ok: Vec<String>, pub cut: Vec<String> }
/// 推估離開台灣時可能走的海纜：直接連接台灣與第一個境外地點的系統。
/// 一般使用者端無法得知實際走哪一條，所以只列出可能性，並把有斷纜通報的分開。
pub fn possible_cables(segments: &[Segment], place: Option<&str>, dest: Option<&str>, cables: &[Value], cut: &HashSet<String>) -> Cables {
    let seen = segments.iter().flat_map(|s| &s.places).filter_map(|p| p.cc.as_deref()).find(|c| *c != "tw");
    let mut r = Cables { via: None, basis: None, ok: vec![], cut: vec![] };
    let Some(cc) = seen.or(place).or(dest) else { return r };
    r.via = Some(cc.into());
    if cc == "tw" { r.basis = Some("site"); return r; }
    r.basis = Some(if seen.is_some() { "trace" } else if place.is_some() { "site" } else { "dest" });
    let region = if ["de", "gb", "fr", "nl", "se", "dk", "it", "es"].contains(&cc) { "eu" } else { cc };
    for c in cables {
        let id = c["id"].as_str().unwrap_or("");
        // CSCN 是金門到廈門，不經過本島
        if c["tw"] != true || c["planned"] == true || id == "cross-straits-cable-network-cscn" || !c["regions"].as_array().is_some_and(|a| a.iter().any(|x| x == region)) { continue; }
        if cut.contains(id) { &mut r.cut } else { &mut r.ok }.push(id.into());
    }
    r
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct SiteState { pub site: Option<Site>, pub pending: Option<String>, pub changes: Vec<i64> }
/// 服務機房換到別的國家：需連續兩次才確認，24 小時內超過 3 次不再通報
pub fn update_site(prev: Option<&SiteState>, site: Option<Site>, now: i64) -> (SiteState, Option<(Site, Site)>) {
    let mut st = prev.cloned().unwrap_or_default();
    let Some(site) = site.filter(|s| s.cc.is_some()) else { return (st, None) };
    let Some(old) = st.site.clone().filter(|o| o.cc != site.cc) else { st.site = Some(site); st.pending = None; return (st, None) };
    if st.pending != site.cc { st.pending = site.cc; return (st, None); }
    let quiet = st.changes.iter().filter(|t| now - **t < DAY).count() >= 3;
    st.changes.insert(0, now);
    st.changes.truncate(10);
    st.site = Some(site.clone());
    st.pending = None;
    (st, (!quiet).then_some((old, site)))
}

/// CDN 會在回應標頭或主機名稱註明是哪個機房服務；沒有註明就回傳 None，不猜測
pub fn edge_site(headers: &[(String, String)], host: Option<&str>) -> Option<Site> {
    let h = |k: &str, r: &regex::Regex| headers.iter().find(|x| x.0 == k).and_then(|x| r.captures(&x.1)).map(|c| c[1].to_string());
    h("cf-ray", re!(r"-([A-Z]{3})$")).or_else(|| h("x-amz-cf-pop", re!(r"^([A-Z]{3})\d"))).or_else(|| h("x-served-by", re!(r"-([A-Z]{3})$")))
        .or_else(|| re!(r"-([a-z]{3})\d+\.(?:facebook\.com|fbcdn\.net|whatsapp\.net)$").captures(host?).map(|c| c[1].to_uppercase())).map(|c| site_of(&c))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::routes::SegPlace;
    use serde_json::json;
    #[test]
    fn codes() {
        let s = |x: &str| { let r = site_of(x); (r.city.unwrap_or_default(), r.cc.unwrap_or_default()) };
        for (x, c, cc) in [("tpe03", "台北", "tw"), ("ns1.tw-tpe.k.ripe.net", "台北", "tw"), ("M-KHH-1", "高雄", "tw"), ("nnn1-jptyo-1b", "東京", "jp"), ("res725.qsin6", "新加坡", "sg"), ("r4.nrt", "東京", "jp"), ("1.twix.dns.tw", "", "tw"), ("unknown", "", "")] { assert_eq!(s(x), (c.into(), cc.into()), "{x}"); }
        let t = "173.194.170.0/24 grq 173.194.171.0/25 tpe 173.194.171.128/26 del";
        assert_eq!([find_range(t, "173.194.171.24"), find_range(t, "173.194.171.130"), find_range(t, "9.9.9.9")], [Some("tpe".into()), Some("del".into()), None]);
    }
    #[test]
    fn cables() {
        let c = [json!({"id": "a", "tw": true, "regions": ["jp", "us"]}), json!({"id": "b", "tw": true, "regions": ["jp"]}), json!({"id": "p", "tw": true, "planned": true, "regions": ["jp"]}), json!({"id": "x", "regions": ["jp"]}), json!({"id": "s", "tw": true, "regions": ["sg"]})];
        let cut = HashSet::from(["b".to_string()]);
        let seg = |cc: &str| ["tw", cc].map(|c| Segment { org: "o".into(), places: vec![SegPlace { name: c.into(), cc: Some(c.into()), at: None }] });
        let r = possible_cables(&seg("jp"), Some("sg"), None, &c, &cut);
        assert_eq!(r, Cables { via: Some("jp".into()), basis: Some("trace"), ok: vec!["a".into()], cut: vec!["b".into()] });
        let r = possible_cables(&[], Some("sg"), None, &c, &cut);
        assert_eq!((r.basis, r.ok), (Some("site"), vec!["s".to_string()]));
        assert_eq!(possible_cables(&[], Some("tw"), None, &c, &cut).via.as_deref(), Some("tw"));
        assert_eq!(possible_cables(&[], None, None, &c, &cut).via, None);
        assert_eq!(possible_cables(&[], None, Some("us"), &c, &cut).basis, Some("dest"));
    }
    #[test]
    fn site_change() {
        let s = |c: &str| Some(Site { cc: Some(c.into()), ..Default::default() });
        let (a, c) = update_site(None, s("tw"), 0);
        assert!(c.is_none());
        let (b, c) = update_site(Some(&a), s("jp"), 1);
        assert!(c.is_none() && b.site == s("tw"));
        assert!(update_site(Some(&update_site(Some(&b), s("tw"), 2).0), s("jp"), 3).1.is_none());
        let (b, _) = update_site(Some(&b), None, 2);
        assert_eq!(update_site(Some(&b), s("jp"), 3).1, s("tw").zip(s("jp")));
    }
    #[test]
    fn edges() {
        let e = |k: &str, v: &str, h: Option<&str>| edge_site(&[(k.into(), v.into())], h).map(|s| s.city.unwrap_or_default());
        assert_eq!(e("cf-ray", "a6f050e0cad76bb4-SJC", None).as_deref(), Some("聖荷西"));
        assert_eq!(e("x-amz-cf-pop", "TPE51-P1", None).as_deref(), Some("台北"));
        assert_eq!(e("x-served-by", "cache-nrt-rjtf7700052-NRT", None).as_deref(), Some("東京"));
        assert_eq!(e("", "", Some("edge-star-mini-shv-01-tpe1.facebook.com")).as_deref(), Some("台北"));
        assert_eq!(e("x-served-by", "t4_p", Some("prod.ftl4.netflix.com")), None);
        assert_eq!(e("cf-ray", "x-ZZZ", None).as_deref(), Some(""));
    }
}
