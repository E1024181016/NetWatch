use crate::analyze::Baseline;
use crate::blocking::BLOCK_IP;
use crate::config::Service;
use crate::probes::millis;
use crate::util::{get_json, median, now, par, secs};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{ErrorKind, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Default)]
pub struct SvcRow { pub ts: i64, pub status: Option<i64>, pub err: Option<String>, pub total: Option<f64>, pub dns: Option<f64>, pub tcp: Option<f64>, pub tls: Option<f64>, pub ttfb: Option<f64> }
#[derive(Default)]
pub struct Visit { pub row: SvcRow, pub ip: Option<String>, pub headers: Vec<(String, String)>, pub responded: bool,
    /// 內容的位元組數與下載毫秒
    pub body: Option<(u64, f64)> }
/// body 為內容最多下載多少，0 代表只讀標頭
pub struct Ask<'a> { pub host: &'a str, pub port: u16, pub tls: bool, pub path: &'a str, pub body: u64 }
trait Wire: Read + Write {}
impl<T: Read + Write> Wire for T {}

#[allow(deprecated)] // 只用來量測公開網站的連線時間，不需要後量子演算法；另一套實作需額外的建置工具
static TLS: LazyLock<Arc<rustls::ClientConfig>> = LazyLock::new(|| {
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let mut c = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider())).with_safe_default_protocol_versions().unwrap().with_root_certificates(roots).with_no_client_auth();
    c.resumption = rustls::client::Resumption::disabled(); // 每次都量完整交握
    Arc::new(c)
});

/// 全新連線量測四個階段。403/404/429 代表伺服器有在運作（多半是擋自動程式），只有 5xx 與連線失敗算異常
pub fn visit(host: &str, path: &str, limit: Duration, v4_only: bool) -> Visit { open(&Ask { host, port: 443, tls: true, path, body: 0 }, limit, v4_only) }
pub fn open(q: &Ask, limit: Duration, v4_only: bool) -> Visit {
    let (host, port, path) = (q.host, q.port, q.path);
    let t0 = Instant::now();
    let mut v = Visit::default();
    let left = || limit.saturating_sub(t0.elapsed()).max(Duration::from_millis(1));
    macro_rules! fail { ($stage:expr, $kind:expr) => {{ v.row.err = Some(format!("{}{}", $stage, $kind)); return v; }}; }
    let why = |e: &std::io::Error| match e.kind() {
        ErrorKind::TimedOut | ErrorKind::WouldBlock => "逾時".into(),
        ErrorKind::ConnectionReset => "失敗（連線被重設）".into(), ErrorKind::ConnectionRefused => "失敗（遭拒絕）".into(), ErrorKind::ConnectionAborted | ErrorKind::UnexpectedEof => "失敗（連線中斷）".into(),
        _ => e.raw_os_error().map_or("失敗".to_string(), |c| format!("失敗（{c}）")),
    };

    // 系統解析沒有逾時設定，放到另一個執行緒等待
    let (tx, rx) = std::sync::mpsc::channel();
    let h = host.to_string();
    std::thread::spawn(move || { let _ = tx.send((h.as_str(), port).to_socket_addrs().map(|x| x.collect::<Vec<_>>())); });
    let mut addrs: Vec<SocketAddr> = match rx.recv_timeout(left()) { Ok(Ok(a)) => a, Ok(Err(_)) => fail!("DNS 解析", "失敗"), Err(_) => fail!("DNS 解析", "逾時") };
    addrs.sort_by_key(|a| a.is_ipv6());
    if v4_only { addrs.retain(|a| a.is_ipv4()); }
    if addrs.iter().any(|a| a.ip() == IpAddr::V4(BLOCK_IP)) { v.ip = Some(BLOCK_IP.to_string()); fail!("網域遭 DNS 封鎖", ""); }
    v.row.dns = Some(millis(t0));
    addrs.truncate(4);
    v.ip = addrs.first().map(|a| a.ip().to_string());
    let t = Instant::now();
    let (n, mut sock, mut last) = (addrs.len(), None, None);
    for (i, a) in addrs.iter().enumerate() {
        // 前面的位址不通時，留時間給後面的
        let wait = if i + 1 == n { left() } else { left().min(secs(3)) };
        match TcpStream::connect_timeout(a, wait) { Ok(s) => { v.ip = Some(a.ip().to_string()); sock = Some(s); break; } Err(e) => last = Some(e) }
        if t0.elapsed() >= limit { break; }
    }
    let Some(mut sock) = sock else { fail!("建立連線", last.map_or("失敗".to_string(), |e| why(&e))) };
    v.row.tcp = Some(millis(t));
    let _ = sock.set_nodelay(true);
    let Ok(ctl) = sock.try_clone() else { fail!("建立連線", "失敗") };
    let mut tls;
    let mut s: Box<dyn Wire + '_> = if q.tls {
        let t = Instant::now();
        let Some(c) = rustls::pki_types::ServerName::try_from(host.to_string()).ok().and_then(|n| rustls::ClientConnection::new(TLS.clone(), n).ok()) else { fail!("加密交握", "失敗") };
        tls = c;
        while tls.is_handshaking() {
            if t0.elapsed() >= limit { fail!("加密交握", "逾時") }
            let _ = sock.set_read_timeout(Some(left()));
            let _ = sock.set_write_timeout(Some(left()));
            if let Err(e) = tls.complete_io(&mut sock) { if e.kind() == ErrorKind::InvalidData { fail!("加密交握", "失敗（憑證或通訊協定有誤）") } fail!("加密交握", why(&e)) }
        }
        v.row.tls = Some(millis(t));
        Box::new(rustls::Stream::new(&mut tls, &mut sock))
    } else { Box::new(&mut sock) };
    let t = Instant::now();
    let _ = ctl.set_write_timeout(Some(left()));
    // 內容不需要解讀，與瀏覽器一樣接受壓縮，下載量才接近實際情形
    let more = if q.body > 0 { "Accept-Encoding: gzip, deflate, br\r\nAccept-Language: zh-TW,zh;q=0.9,en;q=0.8\r\n" } else { "" };
    let site = if port == if q.tls { 443 } else { 80 } { host.to_string() } else { format!("{host}:{port}") };
    if let Err(e) = write!(s, "GET {path} HTTP/1.1\r\nHost: {site}\r\nUser-Agent: Mozilla/5.0 (Windows NT 10.0; Win64; x64) NetWatch/2.0\r\nAccept: text/html,*/*\r\n{more}Connection: close\r\n\r\n").and_then(|_| s.flush()) { fail!("等待回應", why(&e)) }
    let (mut buf, mut b) = (vec![], [0u8; 4096]);
    let end = loop {
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") { break i; }
        if buf.len() > 128 << 10 { fail!("等待回應", "失敗（標頭過長）") }
        if t0.elapsed() >= limit { fail!("等待回應", "逾時") }
        let _ = ctl.set_read_timeout(Some(left()));
        match s.read(&mut b) {
            Ok(0) => fail!("等待回應", "失敗（連線中斷）"),
            Ok(n) => { if buf.is_empty() { v.row.ttfb = Some(millis(t)); } buf.extend(&b[..n]); }
            Err(e) => fail!("等待回應", why(&e)),
        }
    };
    let head = String::from_utf8_lossy(&buf[..end]).into_owned();
    let mut lines = head.split("\r\n");
    let Some(status) = lines.next().and_then(|l| l.split(' ').nth(1)?.parse::<i64>().ok()) else { fail!("等待回應", "失敗（回應格式有誤）") };
    v.headers = lines.filter_map(|l| l.split_once(':')).map(|(k, x)| (k.to_lowercase(), x.trim().to_string())).collect();
    v.responded = true;
    v.row.status = Some(status);
    if q.body > 0 && !(300..400).contains(&status) {
        let head = |k: &str| v.headers.iter().find(|h| h.0 == k).map(|h| h.1.as_str());
        let chunked = head("transfer-encoding").is_some_and(|x| x.to_lowercase().contains("chunked"));
        let size = head("content-length").and_then(|x| x.parse::<u64>().ok()).filter(|_| !chunked);
        let (t, mut n, mut b) = (Instant::now(), (buf.len() - end - 4) as u64, [0u8; 16384]);
        let mut tail = buf[end + 4..].to_vec();
        // 有些伺服器傳完後不會立刻關閉連線，因此依長度或結尾標記判斷
        while n < q.body && size.is_none_or(|s| n < s) && !(chunked && tail.ends_with(b"0\r\n\r\n")) {
            if t0.elapsed() >= limit { fail!("下載網頁", "逾時") }
            let _ = ctl.set_read_timeout(Some(left()));
            match s.read(&mut b) {
                Ok(0) => break,
                Ok(k) => { n += k as u64; tail.extend(&b[..k]); let cut = tail.len().saturating_sub(5); tail.drain(..cut); }
                Err(e) if e.kind() == ErrorKind::UnexpectedEof && size.is_none() => break,
                Err(e) => fail!("下載網頁", why(&e)),
            }
        }
        v.body = Some((n, millis(t)));
    }
    if status >= 500 { v.row.err = Some(format!("伺服器錯誤 {status}")); } else { v.row.total = Some(millis(t0)); }
    v
}

#[derive(Clone, Debug, Serialize, Default)]
pub struct SvcEval { pub ms: Option<f64>, pub baseline: Option<f64>, pub state: &'static str, #[serde(skip_serializing_if = "Option::is_none")] pub reason: Option<String> }
/// rows：由新到舊
pub fn evaluate_service(rows: &[SvcRow], baseline: &Baseline) -> SvcEval {
    if rows.is_empty() { return SvcEval { state: "learning", ..Default::default() }; }
    let (ms, base) = (median(rows.iter().take(5).map(|r| r.total)), baseline.ready());
    let out = |state, reason| SvcEval { ms, baseline: base, state, reason };
    if rows.len() >= 3 && rows[..3].iter().all(|r| r.err.is_some()) { return out("down", rows[0].err.clone()); }
    let n = rows.len().min(10);
    let bad = rows[..n].iter().filter(|r| r.err.is_some()).count();
    if bad >= 3 { return out("degraded", Some(format!("最近 {n} 次有 {bad} 次失敗"))); }
    if let (Some(b), Some(m)) = (base, ms) && m > b * 3.0 && m > b + 1000.0 { return out("degraded", Some(format!("回應 {:.1} 秒，平時 {:.1} 秒", m / 1000.0, b / 1000.0))); }
    out("ok", None)
}

// ---------- 官方公告：統一成 {level: none|minor|major, items: []} ----------
#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
pub struct Notice { pub level: String, pub items: Vec<String>, #[serde(skip_serializing_if = "Option::is_none")] pub error: Option<String>, #[serde(default)] pub at: i64 }
type R = Result<Notice, String>;
fn bad_format() -> String { "格式已變更".into() }
fn arr(v: &Value) -> &[Value] { v.as_array().map_or(&[], |a| a) }
fn st<'a>(v: &'a Value, k: &str) -> &'a str { v[k].as_str().unwrap_or("") }
fn notice(level: &str, mut items: Vec<String>) -> R { items.truncate(5); Ok(Notice { level: level.into(), items, ..Default::default() }) }
pub fn parse_statuspage(j: &Value) -> R {
    let level = match j["status"]["indicator"].as_str().ok_or_else(bad_format)? { "none" | "maintenance" => "none", "major" | "critical" => "major", _ => "minor" };
    let mut items: Vec<String> = arr(&j["incidents"]).iter().filter(|i| !["resolved", "postmortem"].contains(&st(i, "status"))).map(|i| st(i, "name").into()).collect();
    if items.is_empty() && level != "none" { items.extend(arr(&j["components"]).iter().filter(|c| c["group"] != json!(true) && !["operational", "under_maintenance"].contains(&st(c, "status"))).map(|c| st(c, "name").to_string())); }
    notice(level, items)
}
pub fn parse_meta(j: &Value, orgs: &[String]) -> R {
    let mine: Vec<_> = arr(j).iter().filter(|o| orgs.iter().any(|x| x == st(o, "id"))).collect();
    if mine.is_empty() { return Err(bad_format()); }
    let mut bad = vec![];
    for o in mine { for s in arr(&o["services"]) {
        let (x, low) = (st(s, "status"), st(s, "status").to_lowercase());
        if x.is_empty() || low.contains("no known issues") || low.contains("resolved") { continue; }
        bad.push((low.contains("high") || low.contains("major"), if st(s, "name") == "Platform Status" { format!("{}（{x}）", st(o, "name")) } else { format!("{}：{}（{x}）", st(o, "name"), st(s, "name")) }));
    } }
    notice(if bad.is_empty() { "none" } else if bad.iter().any(|b| b.0) { "major" } else { "minor" }, bad.into_iter().map(|b| b.1).collect())
}
pub fn parse_google(j: &Value, product: &str) -> R {
    let open: Vec<_> = j.as_array().ok_or_else(bad_format)?.iter().filter(|i| i["end"].as_str().is_none_or(str::is_empty) && (st(i, "service_name") == product || arr(&i["affected_products"]).iter().any(|p| st(p, "title") == product))).collect();
    let level = if open.is_empty() { "none" } else if open.iter().any(|i| st(i, "status_impact") == "SERVICE_OUTAGE") { "major" } else { "minor" };
    notice(level, open.iter().map(|i| crate::re!(r"[*#\n]+").replace_all(st(i, "external_desc"), " ").trim().chars().take(140).collect()).collect())
}
pub fn fetch_official(services: &[Service]) -> BTreeMap<String, Notice> {
    let url = |s: &Service| s.official.as_ref().map(|o| match o.kind.as_str() { "meta" => "https://metastatus.com/data/orgs.json".to_string(), "google" => "https://www.google.com/appsstatus/dashboard/incidents.json".into(), _ => format!("{}/api/v2/summary.json", o.url) });
    let mut urls: Vec<String> = services.iter().filter_map(url).collect();
    urls.sort(); urls.dedup();
    let got: BTreeMap<_, _> = urls.iter().cloned().zip(par(&urls, |u| get_json(u, 15))).collect();
    services.iter().filter_map(|s| {
        let o = s.official.as_ref()?;
        let r = got[&url(s)?].clone().and_then(|j| match o.kind.as_str() { "meta" => parse_meta(&j, &o.orgs), "google" => parse_google(&j, &o.product), _ => parse_statuspage(&j) });
        let mut n = r.unwrap_or_else(|e| Notice { level: "unknown".into(), error: Some(e), ..Default::default() });
        n.at = now();
        Some((s.id.clone(), n))
    }).collect()
}

/// 實測為主、官方為輔
pub fn combine(probe: &str, official: Option<&str>) -> (&'static str, &'static str) {
    match (probe, official) {
        ("down", Some("major" | "minor")) => ("down", "障礙，官方已通報"),
        ("down", _) => ("down", "從這裡連不上"),
        (_, Some("major")) => ("degraded", "官方通報障礙"),
        ("degraded", _) => ("degraded", "連線不穩或變慢"),
        (_, Some("minor")) => ("partial", "官方通報局部問題"),
        ("learning", _) => ("learning", "首次量測中"),
        _ => ("ok", "可連線"),
    }
}
pub struct Seen { pub id: String, pub name: String, pub probe: SvcEval, pub official: Option<Notice>, pub state: &'static str, pub label: &'static str }
/// 半數以上同時連不上，是自己的網路問題，不逐一通報服務障礙
pub fn local_fault(l: &[Seen]) -> bool { l.len() >= 4 && l.iter().filter(|s| s.probe.state == "down").count() * 2 > l.len() }
pub type Alert = (&'static str, String, String);
pub fn diff_alerts(prev: &BTreeMap<String, String>, list: &[Seen]) -> (Vec<Alert>, BTreeMap<String, String>) {
    let (mut next, mut alerts) = (prev.clone(), vec![]);
    if local_fault(list) { return (alerts, next); }
    for s in list {
        let bad = s.state == "down" || (s.state == "degraded" && s.official.as_ref().is_some_and(|o| o.level == "major"));
        let well = ["ok", "partial"].contains(&s.state); // 仍不穩定時不宣稱恢復
        if bad && prev.get(&s.id).map(String::as_str) != Some(s.state) {
            let d = [s.probe.reason.as_ref().map(|r| format!("實測：{r}")), s.official.as_ref().filter(|o| !o.items.is_empty()).map(|o| format!("官方：{}", o.items.join("；")))].into_iter().flatten().collect::<Vec<_>>().join("。");
            alerts.push((if s.state == "down" { "critical" } else { "serious" }, format!("{}：{}", s.name, s.label), d));
        }
        if well && prev.contains_key(&s.id) { alerts.push(("good", format!("{} 已恢復", s.name), if s.state == "ok" { String::new() } else { s.label.into() })); }
        if bad { next.insert(s.id.clone(), s.state.into()); } else if well { next.remove(&s.id); }
    }
    (alerts, next)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn service() {
        let (ok, bad) = (SvcRow { total: Some(200.), ..Default::default() }, SvcRow { err: Some("建立連線逾時".into()), ..Default::default() });
        let b = Baseline { n: 50, value: Some(200.), loss: 0. };
        let s = |k: &str| evaluate_service(&k.chars().map(|c| if c == 'o' { ok.clone() } else { bad.clone() }).collect::<Vec<_>>(), &b).state;
        assert_eq!([s("ooo"), s("xxo"), s("xxxo"), s("oxoxox")], ["ok", "ok", "down", "degraded"]);
        assert_eq!(evaluate_service(&vec![SvcRow { total: Some(3000.), ..Default::default() }; 5], &b).state, "degraded");
    }
    #[test]
    fn official() {
        let n = |l: &str, i: &[&str]| Ok(Notice { level: l.into(), items: i.iter().map(|x| x.to_string()).collect(), ..Default::default() });
        let inc = json!([{"name": "API errors", "status": "investigating"}, {"name": "old", "status": "resolved"}]);
        assert_eq!(parse_statuspage(&json!({"status": {"indicator": "critical"}, "incidents": inc})), n("major", &["API errors"]));
        assert_eq!(parse_statuspage(&json!({"status": {"indicator": "none"}})), n("none", &[]));
        assert!(parse_statuspage(&json!({})).is_err());
        let m = |s: &str| json!([{"id": "messenger", "name": "Messenger Platform", "services": [{"name": "Platform Status", "status": s}]}]);
        assert_eq!(parse_meta(&m("No known issues"), &["messenger".into()]), n("none", &[]));
        assert_eq!(parse_meta(&m("High disruptions"), &["messenger".into()]), n("major", &["Messenger Platform（High disruptions）"]));
        assert!(parse_meta(&m("x"), &["gone".into()]).is_err());
        let g = json!([{"service_name": "Gmail", "status_impact": "SERVICE_OUTAGE", "external_desc": "down"}, {"service_name": "Gmail", "end": "x", "status_impact": "SERVICE_OUTAGE"}]);
        assert_eq!(parse_google(&g, "Gmail"), n("major", &["down"]));
        assert_eq!(parse_google(&g, "Google Drive"), n("none", &[]));
    }
    fn svc(id: &str, state: &'static str, level: Option<&str>) -> Seen {
        let (s, l) = combine(state, level);
        Seen { id: id.into(), name: id.into(), probe: SvcEval { state, ..Default::default() }, official: level.map(|l| Notice { level: l.into(), ..Default::default() }), state: s, label: l }
    }
    #[test]
    fn merged() {
        assert_eq!(svc("a", "down", None).label, "從這裡連不上");
        assert_eq!(svc("a", "down", Some("major")).label, "障礙，官方已通報");
        assert_eq!(svc("a", "ok", Some("major")).state, "degraded");
        assert_eq!(svc("a", "ok", Some("minor")).state, "partial");
        assert_eq!(svc("a", "ok", Some("unknown")).state, "ok");
    }
    #[test]
    fn alerts() {
        let run = |prev: &BTreeMap<String, String>, first: Seen| { let mut l = vec![first]; l.extend(["b", "c", "d", "e"].map(|i| svc(i, "ok", None))); diff_alerts(prev, &l) };
        let none = BTreeMap::new();
        let (a, next) = run(&none, svc("fb", "down", None));
        assert_eq!(a.len(), 1);
        for s in ["down", "learning", "degraded"] { assert_eq!(run(&next, svc("fb", s, None)).0.len(), 0, "{s}"); }
        assert!(run(&next, svc("fb", "ok", None)).0[0].1.contains("已恢復"));
        assert_eq!(diff_alerts(&none, &["a", "b", "c", "d"].map(|i| svc(i, "down", None))).0.len(), 0, "自己斷網不洗版");
        assert_eq!(run(&none, svc("cf", "ok", Some("minor"))).0.len(), 0);
    }
}
