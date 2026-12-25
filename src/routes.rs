use crate::probes::{self, is_bogon};
use crate::tables::{self as T, get};
use crate::util::{now, par, DAY};
use crate::{re, os};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::net::Ipv4Addr;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
pub struct Place { pub city: Option<String>, pub cc: Option<String>, pub at: Option<[f64; 2]> }
fn city(k: &str) -> Option<Place> { get(T::CITY, k).map(|(c, cc, at)| Place { city: Some(c.into()), cc: Some(cc.into()), at: Some(at) }) }
pub fn place_of(code: &str) -> Option<Place> { city(get(T::ALIAS, code).unwrap_or(code)) }
fn only_cc(cc: &str) -> Option<Place> { Some(Place { cc: Some(cc.into()), ..Default::default() }) }
pub fn country(cc: &str) -> Option<&'static str> { get(T::COUNTRY, cc) }
impl Place {
    /// 城市優先，其次國家
    pub fn name(&self) -> Option<String> { self.city.clone().or_else(|| self.cc.as_deref().map(|c| country(c).map_or_else(|| c.to_uppercase(), str::to_string))) }
}

/// 由路由器主機名稱推測城市。只採用各家業者已知的命名格式，避免亂猜
pub fn locate(host: Option<&str>, asn: Option<u32>) -> Option<Place> {
    let h = host.unwrap_or("").to_lowercase();
    let cap = |r: &regex::Regex| r.captures(&h).map(|c| c.iter().skip(1).flatten().next().map_or(String::new(), |m| m.as_str().to_string()));
    if h.ends_with(".ntt.net") && let Some(k) = cap(re!(r"\.([a-z]{6})\d{2}\.[a-z]{2}\.")) { return get(T::CLLI, &k).and_then(city); }
    if h.ends_with(".as3491.net") && let Some(k) = cap(re!(r"\.([a-z]{3})\d+\.as3491")) { return place_of(&k); }
    if re!(r"\.twelve99(-cust)?\.net$").is_match(&h) { return cap(re!(r"^([a-z]+)-b")).and_then(|k| place_of(&k)); }
    if h.ends_with(".as6453.net") && let Some(k) = cap(re!(r"-([a-z]+)\.as6453")) { return place_of(&k); }
    if (h.ends_with(".atlas.cogentco.com") || h.ends_with(".he.net")) && let Some(k) = cap(re!(r"\.([a-z]{3})\d+\.(?:atlas|he\.)")) { return place_of(&k); }
    // OVH 骨幹，例如 be102.dfw-da2-sbb2-8k.tx.us；名稱不是真正的網域，以整體格式判斷
    if let Some(k) = cap(re!(r"^be\d+\.([a-z]{3})-[a-z0-9]+(?:-sbb\d)?-(?:nc\d|\d+k)\.[a-z]+\.(?:us|eu|ca|asia)$")) { return place_of(&k); }
    if h.ends_with(".hinet.net") {
        let short = |k: &str| city(match k { "la" => "lax", "pa" => "pao", "sj" => "sjc", "ny" => "nyc", "sg" => "sin", "hk" => "hkg", _ => "tyo" });
        if let Some(k) = cap(re!(r"(?:^|[.-])(la|pa|sj|ny|sg|hk|tk|ty)-r\d+\.|\.r\d+-(la|pa|sj|ny|sg|hk|tk|ty)\.")) { return short(&k); }
        if let Some(k) = cap(re!(r"\.(us|sg|hk|jp)\.hinet\.net$")) { return only_cc(&k); }
        if let Some(k) = cap(re!(r"(?:^|-)(la|pa|sj|ny)-gw\.")) { return short(&k); }
        // 只有台灣機房的命名格式才算台灣；hinet-ip 等客戶與互連位址不能確定位置
        return if re!(r"\.ts\.hinet|(?:^|\.)[a-z]{3}[a-z0-9]-\d{4}\.hinet").is_match(&h) { only_cc("tw") } else { None };
    }
    if !re!("vultrusercontent|amazonaws|compute").is_match(&h) {
        for t in h.split(['.', '-']) {
            if let Some(c) = re!(r"^(tpe|khh|nrt|hnd|tyo|kix|icn|hkg|sin|syd|lax|sjc|sea|fra|lhr|ams|cdg|ord|jfk|iad)\d*$").captures(t) { return place_of(&c[1]); }
        }
    }
    if matches!(asn, Some(4134 | 4812 | 4837 | 9808)) { only_cc("cn") } else { None }
}

const DOMAIN_ORG: &[(&str, &str)] = &[(".hinet.net", "中華電信"), (".ntt.net", "NTT"), (".as3491.net", "PCCW Global"), (".twelve99.net", "Arelion"), (".twelve99-cust.net", "Arelion"), (".as6453.net", "Tata"), (".vultrusercontent.com", "Vultr"), (".cogentco.com", "Cogent"), (".amazonaws.com", "AWS"), (".chief.net.tw", "是方電訊")];
const NAME_ORG: &[(&str, &str)] = &[("GOOGLE-CLOUD", "Google Cloud"), ("VERISIGN", "Verisign"), ("VRSN", "Verisign"), ("QUAD9", "Quad9"), ("CISCO-UMBRELLA", "OpenDNS"), ("OPENDNS", "OpenDNS"), ("K-ROOT", "RIPE NCC"), ("M-ROOT", "WIDE"), ("FACEBOOK", "Meta"), ("NETFLIX", "Netflix"), ("AS-SSI", "Netflix"), ("ROBLOX", "Roblox"), ("AKAMAI", "Akamai"), ("FASTLY", "Fastly"), ("TELEGRAM", "Telegram"), ("SPETW", "蝦皮"), ("GITHUB", "GitHub"), ("VALVE", "Steam"), ("ANTHROPIC", "Anthropic")];
const CLOUD: &[&str] = &["Vultr", "AWS", "阿里雲", "Google", "Cloudflare", "Microsoft", "Verisign", "Quad9", "OpenDNS", "RIPE NCC", "WIDE", "TWNIC"];
fn org_of_asn(asn: Option<u32>) -> Option<&'static str> { asn.and_then(|a| T::ORG.iter().find(|x| x.0 == a).map(|x| x.1)) }
pub fn org_of(asn: Option<u32>, as_name: Option<&str>, host: Option<&str>) -> Option<String> {
    if let Some(o) = org_of_asn(asn) { return Some(o.into()); }
    if let Some(x) = host.and_then(|h| DOMAIN_ORG.iter().find(|x| h.ends_with(x.0))) { return Some(x.1.into()); }
    let n = as_name.filter(|n| !n.is_empty())?;
    let up = n.to_uppercase();
    if let Some(x) = NAME_ORG.iter().find(|x| up.starts_with(x.0)) { return Some(x.1.into()); }
    if re!(r"(?i)^(LINE|LY)\b").is_match(n) { return Some("LINE".into()); }
    Some(n.split(" - ").next().unwrap_or(n).split(", ").next().unwrap_or(n).into())
}

// ---------- 量測 ----------
/// 直接 ping 節點兩次取較快者；很多路由器不回應
pub fn ping_ms(ip: &str) -> Option<u32> {
    let ip: Ipv4Addr = ip.parse().ok()?;
    (0..2).filter_map(|_| os::echo(ip, 128, 1000).filter(|e| e.end).map(|e| e.ms)).min()
}
#[derive(Clone, Debug)]
pub struct Trace { pub hops: Vec<(u8, String)>, pub reached: bool }
/// 由近到遠分批探測，碰到目的地就停；之後幾輪只補沒回應的節點。
/// 一次對同一位址送太多封包會被沿途或目的地限流，連一般 ping 都會暫時不通
pub fn trace(ip: &str, max: u8, passes: u32) -> Trace {
    let Ok(to) = ip.parse::<Ipv4Addr>() else { return Trace { hops: vec![], reached: false } };
    trace_with(max, passes, |n| os::echo(to, n, 1000))
}
const BATCH: u8 = 6;
fn trace_with(max: u8, passes: u32, probe: impl Fn(u8) -> Option<os::Echo> + Sync) -> Trace {
    let (mut by, mut end, mut hit) = (BTreeMap::<u8, os::Echo>::new(), max, false);
    for pass in 0..passes {
        let mut from = 1;
        while from <= end {
            let to = end.min(from + BATCH - 1);
            let ttls: Vec<u8> = (from..=to).filter(|n| !by.contains_key(n)).collect();
            for (n, h) in par(&ttls, |n| (*n, probe(*n))) {
                let Some(h) = h else { continue };
                if h.end { end = end.min(n); hit = true; }
                by.insert(n, h);
            }
            from = to + 1;
            // 連續兩批都沒有回應，後面多半也不會有
            if pass == 0 && !hit && from > by.keys().last().copied().unwrap_or(0) + BATCH * 2 { break; }
        }
        if !hit { end = end.min(by.keys().last().copied().unwrap_or(0) + 3); } // 目的地不回應時，不必再試後面的節點
    }
    by.retain(|n, _| *n <= end);
    Trace { reached: by.values().any(|h| h.end), hops: by.into_iter().map(|(n, h)| (n, h.ip.to_string())).collect() }
}
/// 逐跳延遲（最多 20 跳）；各跳探測三次取最小
pub fn traceroute(ip: &str) -> Vec<(u8, Option<u32>, Option<String>)> {
    let Ok(to) = ip.parse::<Ipv4Addr>() else { return vec![] };
    let ttls: Vec<u8> = (1..=20).collect();
    let mut out = vec![];
    for (n, hs) in par(&ttls, |n| (*n, (0..3).filter_map(|_| os::echo(to, *n, 700)).collect::<Vec<_>>())) {
        out.push((n, hs.iter().map(|h| h.ms).min(), hs.first().map(|h| h.ip.to_string())));
        if hs.iter().any(|h| h.end) { break; }
    }
    out
}

/// 快取的是查詢結果，名稱與地點每次重新判讀，改善規則後立即生效
#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct HopInfo { pub asn: Option<u32>, pub host: Option<String>, pub org: Option<String>, pub ts: i64 }
#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct Hop { pub ttl: u8, pub ip: String, pub org: Option<String>, pub city: Option<String>, pub cc: Option<String>, pub at: Option<[f64; 2]>, pub host: Option<String> }
/// 查詢節點的 ASN（Team Cymru DNS）與反查主機名稱；只查公開位址。逾時回傳 None，不寫入快取
pub fn lookup_hop(ip: &str) -> Option<HopInfo> {
    let rev = ip.split('.').rev().collect::<Vec<_>>().join(".");
    let ask = [(format!("{rev}.origin.asn.cymru.com"), probes::TXT), (format!("{rev}.in-addr.arpa"), probes::PTR)];
    let mut r = par(&ask, |(n, t)| probes::lookup(n, *t));
    let (ptr, origin) = (r.pop()??, r.pop()??);
    // 同一網段可能由多個 ASN 宣告，取第一個
    let asn: Option<u32> = origin.txt.first().and_then(|t| t.split('|').next()?.split_whitespace().next()?.parse().ok());
    let host = ptr.ptr.into_iter().next();
    let name = match asn { Some(a) if org_of_asn(asn).is_none() => probes::lookup(&format!("AS{a}.asn.cymru.com"), probes::TXT).and_then(|x| Some(x.txt.first()?.split('|').nth(4)?.trim().to_string())), _ => None };
    Some(HopInfo { asn, org: org_of(asn, name.as_deref(), host.as_deref()), host, ts: now() })
}
/// 使用者輸入的追蹤目的地：IPv4、網域或網址，回傳整理後的位址或網域
pub fn clean_target(input: &str) -> Result<String, &'static str> {
    const BAD: &str = "請輸入正確的 IP 或網域，例如 8.8.8.8 或 example.com";
    let s = input.trim();
    if s.trim_matches(['[', ']']).parse::<std::net::Ipv6Addr>().is_ok() || s.contains("://[") || s.starts_with('[') { return Err("目前只支援 IPv4 位址"); }
    // 自行取出主機部分；網址解析器會把「8.8」補成 8.0.0.8，容易追錯對象
    let host = s.split_once("://").map_or(s, |x| x.1).split(['/', '?', '#']).next().unwrap_or("");
    let host = host.split_once(':').map_or(host, |x| x.0);
    if let Ok(ip) = host.parse::<std::net::Ipv4Addr>() {
        let first = ip.octets()[0];
        return if first == 0 || first >= 224 || ip.is_loopback() { Err("這個位址無法追蹤") } else { Ok(ip.to_string()) };
    }
    crate::blocking::clean_domain(s).ok_or(BAD)
}
pub fn is_public(ip: &str) -> bool { !is_bogon(ip) }

// ---------- 摘要與改道判斷 ----------
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct SegPlace { pub name: String, pub cc: Option<String>, pub at: Option<[f64; 2]> }
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Segment { pub org: String, pub places: Vec<SegPlace> }
fn add_uniq(v: &mut Vec<String>, x: String) { if !v.contains(&x) { v.push(x); } }
/// 依電信商合併成段，並取出用來比對的特徵（轉接電信商與境外國家）
pub fn summarize(hops: &[Hop]) -> (Vec<Segment>, Vec<String>) {
    let mut seg: Vec<Segment> = vec![];
    for h in hops {
        let Some(org) = &h.org else { continue };
        if seg.last().is_none_or(|s| &s.org != org) { seg.push(Segment { org: org.clone(), places: vec![] }); }
        let s = seg.last_mut().unwrap();
        let p = h.city.clone().or_else(|| h.cc.as_deref().and_then(country).map(Into::into));
        if let Some(p) = p && s.places.last().is_none_or(|l| l.name != p) { s.places.push(SegPlace { name: p, cc: h.cc.clone(), at: h.at }); }
    }
    let isp = seg.first().map(|s| s.org.clone());
    let mut sig = vec![];
    for s in &seg { if Some(&s.org) != isp.as_ref() && !CLOUD.contains(&s.org.as_str()) { add_uniq(&mut sig, format!("c:{}", s.org)); } }
    for c in hops.iter().filter_map(|h| h.cc.as_deref()).filter(|c| *c != "tw") { add_uniq(&mut sig, format!("n:{c}")); }
    (seg, sig)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Pending { pub sig: Vec<String>, pub novel: Vec<String>, pub at: i64 }
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Change { pub at: i64, pub from: Vec<String>, pub to: Vec<String>,
    /// 首次發現的時間與前後路徑；2.10.0 以前的紀錄沒有
    #[serde(default)] pub first: i64, #[serde(default)] pub before: Vec<Segment>, #[serde(default)] pub after: Vec<Segment> }
#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct RouteState { pub known: Vec<String>, pub rounds: i64, pub pending: Option<Pending>, pub since: i64, pub changes: Vec<Change>, pub multi: bool }
const LEARN: i64 = 3;
/// 節點不回應很常見，所以「少了某段」不算改道；必須同時出現新特徵並失去舊特徵，且連續兩次。
/// 24 小時內改變超過 3 次視為負載平衡的多重路徑，合併後不再通報。
pub fn update_route(prev: Option<&RouteState>, sig: &[String], now: i64) -> (RouteState, Option<Change>) {
    let mut st = prev.cloned().unwrap_or(RouteState { since: now, ..Default::default() });
    if sig.is_empty() { return (st, None); }
    st.rounds += 1;
    let novel: Vec<String> = sig.iter().filter(|x| !st.known.contains(x)).cloned().collect();
    let merge = |a: &[String]| { let mut v = a.to_vec(); for x in sig { add_uniq(&mut v, x.clone()); } v };
    if novel.is_empty() { st.pending = None; return (st, None); }
    if st.rounds <= LEARN { st.known = merge(&st.known); return (st, None); }
    let Some(p) = st.pending.take().filter(|p| novel.iter().any(|x| p.novel.contains(x))) else {
        st.pending = Some(Pending { sig: sig.to_vec(), novel, at: now });
        return (st, None);
    };
    let to = merge(&p.sig);
    if st.known.iter().all(|x| to.contains(x)) { st.known = merge(&st.known); return (st, None); }
    if st.changes.iter().filter(|c| now - c.at < DAY).count() >= 3 { st.known = merge(&st.known); st.multi = true; return (st, None); }
    let c = Change { at: now, from: std::mem::replace(&mut st.known, to.clone()), to, first: p.at, before: vec![], after: vec![] };
    st.changes.insert(0, c.clone());
    st.changes.truncate(20);
    st.since = now;
    st.multi = false;
    (st, Some(c))
}
pub fn describe(sig: &[String]) -> String {
    let pick = |k: &str| sig.iter().filter_map(|x| x.strip_prefix(k)).collect::<Vec<_>>();
    let (c, n) = (pick("c:"), pick("n:"));
    let mut s = if c.is_empty() { "未見轉接電信商".to_string() } else { c.join("、") };
    if !n.is_empty() { s += &format!("，經{}", n.iter().map(|x| country(x).unwrap_or(x)).collect::<Vec<_>>().join("、")); }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    fn at(h: Option<&str>, a: Option<u32>) -> Option<String> { locate(h, a).and_then(|p| p.city.or(p.cc)) }
    #[test]
    fn trace_is_gentle() {
        use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
        let run = |len: u8, dead: &'static [u8], answers: bool| {
            let n = AtomicU32::new(0);
            let t = trace_with(30, 4, |ttl| {
                n.fetch_add(1, Relaxed);
                if ttl >= len { answers.then_some(os::Echo { ip: Ipv4Addr::new(9, 9, 9, 9), ms: 1, end: true }) }
                else { (!dead.contains(&ttl)).then_some(os::Echo { ip: Ipv4Addr::new(1, 1, 1, ttl), ms: 1, end: false }) }
            });
            (t.reached, t.hops.iter().map(|h| h.0).collect::<Vec<_>>(), n.into_inner())
        };
        assert_eq!(run(3, &[], true), (true, vec![1, 2, 3], 6));
        assert_eq!(run(13, &[4, 5, 7], true), (true, vec![1, 2, 3, 6, 8, 9, 10, 11, 12, 13], 27));
        let (reached, hops, n) = run(9, &[], false);
        assert_eq!((reached, hops.len(), n), (false, 8, 33)); // 首輪 24 次，之後三輪各補 3 個
        assert_eq!(run(1, &[], false).1.len(), 0);
    }
    #[test]
    fn targets() {
        for (x, y) in [(" 8.8.8.8 ", "8.8.8.8"), ("https://1.1.1.1/dns?x=1", "1.1.1.1"), ("9.9.9.9:443", "9.9.9.9"), ("192.168.1.1", "192.168.1.1"), ("https://Example.com/a", "example.com")] { assert_eq!(clean_target(x).as_deref(), Ok(y), "{x}"); }
        for x in ["", "8.8", "1234", "8.8.8.256", "0.0.0.0", "127.0.0.1", "224.0.0.1", "255.255.255.255", "2001:4860:4860::8888", "[::1]", "http://[::1]/", "a b", "8.8.8.8;calc", "-x"] { assert!(clean_target(x).is_err(), "{x}"); }
    }
    #[test]
    fn hostnames() {
        for (h, want) in [("be102.dfw-da2-sbb2-8k.tx.us", "達拉斯"), ("be107.was-nva1-sbb1-nc5.va.us", "華盛頓"), ("be112.par-th2-sbb1-nc5.fr.eu", "巴黎"), ("be104.pdx-pdx02-sbb1-8k.oregon.us", "波特蘭"), ("be103.bhs-g1-nc5.qc.ca", "蒙特婁"), ("ae-11.a03.tokyjp05.jp.bb.gin.ntt.net", "東京"), ("ce-3-5-3.a01.tokyjp09.jp.ce.gin.ntt.net", "東京"), ("ae-6.r24.sngpsi07.sg.bb.gin.ntt.net", "新加坡"), ("ae-19.a01.chwahk03.hk.bb.gin.ntt.net", "香港"),
            ("Hu0-0-0-20.br03.seo03.as3491.net", "首爾"), ("Vultr-Holdings.TE-0-0-0-24.br03.seo03.as3491.net", "首爾"), ("BE47.br07.sin02.as3491.net", "新加坡"), ("if-bundle-7-2.qcore1.hk2-hongkong.as6453.net", "香港"),
            ("sjo-b23-link.ip.twelve99.net", "聖荷西"), ("kanc-bb2-link.ip.twelve99.net", "堪薩斯城"), ("ewr-bb2-link.ip.twelve99.net", "紐約"), ("ffm-b5-link.ip.twelve99.net", "法蘭克福"),
            ("202-39-91-105.la-r42.us.hinet.net", "洛杉磯"), ("202-39-84-25.r32-la.us.hinet.net", "洛杉磯"), ("pa-r32.us.hinet.net", "帕羅奧圖"), ("220-128-6-165.sg-r42.sg.hinet.net", "新加坡"), ("220-128-1-153.tpdb-4511.hinet.net", "tw"),
            ("msn-pa-gw.hinet.net", "帕羅奧圖"), ("220-128-27-153.skc1-4111.hinet.net", "tw"), ("h254.s98.ts.hinet.net", "tw"), ("po3.owr03.tpe03.ntwk.msn.net", "台北")] { assert_eq!(at(Some(h), None).as_deref(), Some(want), "{h}"); }
        for h in ["211-22-33-165.hinet-ip.hinet.net", "45.32.98.222.vultrusercontent.com", "constantcompany-ic-375791.ip.twelve99-cust.net", "63-220-199-177.static.as3491.net", ""] { assert_eq!(at(Some(h), None), None, "{h}"); }
        assert_eq!(at(None, Some(4134)).as_deref(), Some("cn"));
        assert_eq!(org_of(Some(32934), Some("FACEBOOK - Facebook, Inc., US"), None).as_deref(), Some("Meta"));
    }
    fn s(x: &[&str]) -> Vec<String> { x.iter().map(|s| s.to_string()).collect() }
    #[test]
    fn summary() {
        let h = |org: Option<&str>, cc: Option<&str>, city: Option<&str>| Hop { org: org.map(Into::into), cc: cc.map(Into::into), city: city.map(Into::into), ..Default::default() };
        let (seg, sig) = summarize(&[h(Some("中華電信"), Some("tw"), None), h(None, None, None), h(Some("中華電信"), Some("us"), Some("洛杉磯")), h(Some("Arelion"), Some("us"), Some("聖荷西")), h(Some("Arelion"), Some("gb"), Some("倫敦")), h(Some("Vultr"), None, None)]);
        assert_eq!(sig, s(&["c:Arelion", "n:us", "n:gb"]));
        assert_eq!(seg.iter().map(|x| x.org.as_str()).collect::<Vec<_>>(), ["中華電信", "Arelion", "Vultr"]);
        assert_eq!(seg[0].places.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), ["台灣", "洛杉磯"]);
    }
    fn run(seq: &[&[&str]]) -> (RouteState, Vec<Change>) {
        let (mut st, mut ch) = (None, vec![]);
        for (i, x) in seq.iter().enumerate() { let (n, c) = update_route(st.as_ref(), &s(x), 1_000_000_000_000 + i as i64 * 900_000); st = Some(n); ch.extend(c); }
        (st.unwrap(), ch)
    }
    const A: &[&str] = &["c:NTT", "n:jp"];
    const B: &[&str] = &["c:PCCW", "n:hk"];
    #[test]
    fn reroute() {
        assert_eq!(run(&[A, A, A, B]).1.len(), 0);
        assert_eq!(run(&[A, A, A, B, A, B, A]).1.len(), 0);
        let ch = run(&[A, A, A, A, B, B, B]).1;
        assert_eq!((ch.len(), &ch[0].to, &ch[0].from), (1, &s(B), &s(A)));
        assert_eq!(run(&[A, A, A, A, B, B, A, A]).1.len(), 2, "恢復原路由也要通報");
        assert_eq!(run(&[A, A, A, &["n:jp"], &["n:jp"], &[], A]).1.len(), 0);
        assert_eq!(run(&[&["n:sg"], &["n:sg"], &["n:sg"], &["n:sg", "c:Tata"], &["n:sg", "c:Tata"]]).1.len(), 0);
        let mut q = vec![A, A, A];
        for i in 0..10 { q.extend(if i % 2 == 1 { [A, A] } else { [B, B] }); }
        let (st, ch) = run(&q);
        assert!(ch.len() == 3 && st.multi, "反覆切換視為多重路徑");
    }
}
