//! 網頁開啟診斷：依瀏覽器開啟網頁的順序量每一段的時間，指出慢在哪裡
use crate::checkup::Finding;
use crate::services::{open, Ask, Visit};
use crate::util::median;
use serde_json::{json, Value};
use std::net::Ipv4Addr;
use std::time::{Duration, Instant};
use url::Url;

const MAX_HOPS: usize = 6;
const LIMIT: Duration = Duration::from_secs(15);
/// 只下載網頁本身，且設上限，避免誤貼大型檔案的網址
const BODY: u64 = 5_000_000;

/// 沒寫通訊協定時先試 https，第二個值代表可改試 http
pub fn parse(s: &str) -> Result<(Url, bool), &'static str> {
    const BAD: &str = "請輸入正確的網址，例如 example.com 或 https://example.com/page";
    let s = s.trim();
    if s.is_empty() || s.len() > 2000 { return Err(BAD); }
    let bare = !s.contains("://");
    let mut u = Url::parse(&if bare { format!("https://{s}") } else { s.into() }).map_err(|_| BAD)?;
    allowed(&u)?;
    let _ = (u.set_username(""), u.set_password(None));
    u.set_fragment(None);
    Ok((u, bare))
}
fn allowed(u: &Url) -> Result<(), &'static str> {
    if !matches!(u.scheme(), "http" | "https") { return Err("只支援 http 與 https 網址"); }
    match u.host() {
        Some(url::Host::Domain(d)) if d.contains('.') && !d.ends_with(".localhost") => Ok(()),
        Some(url::Host::Ipv4(i)) if !i.is_loopback() && !i.is_unspecified() && !i.is_multicast() && !i.is_broadcast() => Ok(()),
        Some(url::Host::Ipv6(_)) => Err("目前只支援 IPv4 位址"),
        _ => Err("請輸入正確的網址，例如 example.com 或 https://example.com/page"),
    }
}
fn private(u: &Url) -> bool { matches!(u.host(), Some(url::Host::Ipv4(i)) if crate::probes::is_bogon(&i.to_string())) }
/// 顯示用的網址；參數可能含登入資訊，不顯示也不儲存
pub fn shown(u: &Url) -> String {
    let port = u.port().map_or(String::new(), |p| format!(":{p}"));
    let path = if u.path() == "/" { "" } else { u.path() };
    format!("{}{}{port}{path}", if u.scheme() == "http" { "http://" } else { "" }, u.host_str().unwrap_or(""))
}
fn ask(u: &Url) -> Visit {
    let path = u.query().map_or(u.path().to_string(), |q| format!("{}?{q}", u.path()));
    open(&Ask { host: u.host_str().unwrap_or(""), port: u.port_or_known_default().unwrap_or(443), tls: u.scheme() == "https", path: &path, body: BODY }, LIMIT, false)
}
fn spent(v: &Visit) -> f64 { [v.row.dns, v.row.tcp, v.row.tls, v.row.ttfb, v.body.map(|b| b.1)].into_iter().flatten().sum() }

/// 各階段毫秒；body 為 (位元組, 毫秒)
#[derive(Clone, Debug, Default)]
pub struct Stages { pub redirects: usize, pub redirect_ms: f64, pub dns: f64, pub tcp: f64, pub tls: f64, pub ttfb: f64, pub body: f64, pub bytes: u64, pub capped: bool, pub status: i64 }
impl Stages { pub fn total(&self) -> f64 { self.redirect_ms + self.dns + self.tcp + self.tls + self.ttfb + self.body } }

fn sec(ms: f64) -> String { if ms < 1000.0 { format!("{} 毫秒", ms.round()) } else { format!("{:.1} 秒", ms / 1000.0) } }
fn out(level: &'static str, title: &str, detail: String) -> Finding { Finding { level, title: title.into(), detail } }

pub fn judge(s: &Stages) -> Finding {
    let t = s.total();
    match s.status {
        404 | 410 => return out("warning", "網站正常，但找不到這個網頁", format!("主機在 {}內回應，表示連線沒有問題。請確認網址是否正確或已經移除。", sec(t))),
        401 | 403 | 429 => return out("good", "連線正常，網站拒絕自動檢測", format!("主機在 {}內回應，只是不接受程式讀取網頁內容，用瀏覽器通常可以開啟。若瀏覽器也看到拒絕畫面，是網站的限制，不是線路問題。", sec(t))),
        _ => {}
    }
    if t < 1000.0 { return out("good", "開啟速度正常", format!("網頁本身在 {}內載入完成。如果看起來仍然慢，多半是網頁裡的圖片、影片、廣告或程式較多。", sec(t))); }
    // 等待時間扣掉一趟來回，才是網站處理的時間
    let think = (s.ttfb - s.tcp).max(0.0);
    let kbps = s.bytes as f64 * 8.0 / s.body.max(1.0);
    let causes = [
        (s.redirect_ms - 300.0, "慢在轉址", format!("開啟前被轉了 {} 次網址，共花 {}。直接使用最後的網址會比較快。", s.redirects, sec(s.redirect_ms))),
        (s.dns - 100.0, "慢在 DNS 查詢", format!("查詢網址就花了 {}。如果其他網站也這樣，可以把 DNS 改成 1.1.1.1 或 8.8.8.8；第一次開啟冷門網站時偶爾較慢屬正常。", sec(s.dns))),
        (s.tcp + s.tls - 200.0, "慢在連線距離", format!("與主機往返一趟要 {}，建立連線與加密共花 {}。主機可能在國外，或前往那裡的線路正在壅塞。", sec(s.tcp), sec(s.tcp + s.tls))),
        (think - 300.0, "慢在網站本身", format!("連上主機後，網站花了約 {}才開始回應，換網路通常不會改善。", sec(think))),
        // 內容不多時速度由往返次數決定，換算成網速沒有意義
        (s.body - 300.0, "慢在下載網頁內容", if s.bytes < 1_000_000 { format!("網頁只有 {} KB，卻花了 {}才傳完，多半是主機較遠需要多次往返，或網站邊產生邊傳送。", s.bytes / 1000, sec(s.body)) } else { format!("下載 {:.1} MB 花了 {}，平均每秒 {:.1} Mbit。可以測一次網速，確認是線路還是網站的限制。", s.bytes as f64 / 1e6, sec(s.body), kbps / 1000.0) }),
    ];
    let level = if t < 3000.0 { "warning" } else { "serious" };
    let (over, title, detail) = causes.into_iter().max_by(|a, b| a.0.total_cmp(&b.0)).unwrap();
    if over <= 0.0 { return out("good", "開啟速度普通", format!("網頁本身花了 {}，每一段都沒有特別慢。", sec(t))); }
    out(level, title, format!("{detail}網頁本身共花 {}。", sec(t)))
}
/// home：自己的網路是否斷線；err 以階段名稱開頭
pub fn explain(err: &str, offline: bool, lan: bool) -> Finding {
    if offline { return out("critical", "目前沒有網路連線", "其他網站也連不上，請先處理自己的網路，可以做一次網路體檢。".into()); }
    let end = if lan { "請確認設備已開機，且位址與連接埠正確。" } else { "目前其他網站正常，問題多半在這個網站或前往它的線路，可以稍後再試。" };
    if err.contains("封鎖") { out("critical", "這個網址遭 DNS 封鎖", "解析到台灣的封鎖頁位址，沒有連到真正的網站。可以到「DNS」分頁查詢封鎖情形。".into()) }
    else if err.starts_with("DNS") { out("critical", "查不到這個網址的位址", if err.contains("逾時") { "DNS 伺服器沒有回應，可以稍後再試，或改用 1.1.1.1、8.8.8.8。".into() } else { "請確認網址有沒有打錯；如果網址正確，可能是網域已失效或設定有誤。".into() }) }
    else if err.starts_with("建立連線") { out("critical", "連不上網站主機", format!("{err}。{end}")) }
    else if err.contains("憑證") { out("critical", "無法建立安全連線", format!("網站的憑證無效或加密方式過舊，瀏覽器也可能顯示警告。{}", if lan { "區網設備常使用自簽憑證，屬正常情形，可改用 http:// 開頭的網址檢測。" } else { "請先不要在這個網站輸入密碼或付款資料。" })) }
    else if err.starts_with("加密交握") { out("critical", "無法建立安全連線", format!("{err}。{end}")) }
    else if err.starts_with("伺服器錯誤") { out("critical", "網站伺服器出錯", format!("連線正常，但網站回報{}，只能等網站修復。", err.replace("伺服器錯誤", "錯誤代碼"))) }
    else { out("critical", "網站沒有正常回應", format!("{err}。{end}")) }
}

/// step 收到目前進度。同一頁量三次取中位數，避免單次波動；DNS 只有第一次是真的查詢
pub fn run(input: &Url, bare: bool, offline: impl Fn() -> bool, step: impl Fn(&str)) -> Value {
    let (mut u, mut s, mut chain, t0) = (input.clone(), Stages::default(), vec![], Instant::now());
    step("連線到網站");
    let mut v = ask(&u);
    // 沒指定通訊協定時與瀏覽器相同，https 不通就改試 http；憑證真的有問題的網站會轉回 https，仍會指出
    if bare && !v.responded && v.row.dns.is_some() && !v.row.err.as_deref().unwrap_or("").contains("封鎖") {
        let mut h = u.clone();
        if h.port().is_none() && h.set_scheme("http").is_ok() { let w = ask(&h); if w.responded { (u, v) = (h, w); } }
    }
    let fail = |u: &Url, v: &Visit, chain: &[String], e: &str| json!({ "url": shown(input), "final": shown(u), "chain": chain, "ip": v.ip, "result": explain(e, offline(), private(u)) });
    while let Some(next) = v.row.status.filter(|c| matches!(c, 301 | 302 | 303 | 307 | 308)).and_then(|_| v.headers.iter().find(|h| h.0 == "location")).map(|h| h.1.clone()) {
        chain.push(shown(&u));
        s.redirects += 1;
        s.redirect_ms += spent(&v);
        let Some(n) = u.join(&next).ok().filter(|n| allowed(n).is_ok() && (private(input) || !private(n))) else { return fail(&u, &v, &chain, "網站轉到無法檢測的網址") };
        if s.redirects > MAX_HOPS || t0.elapsed() > LIMIT * 2 { return fail(&n, &v, &chain, "網站不斷轉址，沒有停在任何網頁"); }
        u = n;
        step("跟隨轉址");
        v = ask(&u);
    }
    if let Some(e) = v.row.err.clone() { return fail(&u, &v, &chain, &e); }
    let mut all = vec![v];
    for i in 2..=3 {
        if t0.elapsed() > LIMIT { break; }
        step(&format!("第 {i} 次量測"));
        let w = ask(&u);
        if w.row.err.is_none() && w.row.status == all[0].row.status { all.push(w); }
    }
    let mid = |f: fn(&Visit) -> Option<f64>| median(all.iter().map(f)).unwrap_or(0.0);
    let first = &all[0];
    (s.dns, s.tcp, s.tls, s.ttfb, s.body) = (first.row.dns.unwrap_or(0.0), mid(|v| v.row.tcp), mid(|v| v.row.tls), mid(|v| v.row.ttfb), mid(|v| v.body.map(|b| b.1)));
    (s.bytes, s.capped, s.status) = (first.body.map_or(0, |b| b.0), first.body.is_some_and(|b| b.0 >= BODY), first.row.status.unwrap_or(0));
    let ip = first.ip.clone();
    let org = ip.as_deref().filter(|i| i.parse::<Ipv4Addr>().is_ok() && !private(&u)).and_then(crate::routes::lookup_hop).and_then(|h| h.org);
    let r = judge(&s);
    json!({ "url": shown(input), "final": shown(&u), "chain": chain, "ip": ip, "org": org, "status": s.status, "runs": all.len(), "total": s.total(), "bytes": s.bytes, "capped": s.capped, "tls": u.scheme() == "https", "result": r,
        "stages": { "redirect": s.redirect_ms, "dns": s.dns, "tcp": s.tcp, "tls": s.tls, "ttfb": s.ttfb, "body": s.body } })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn urls() {
        let ok = |s: &str| { let (u, b) = parse(s).unwrap(); (shown(&u), b) };
        assert_eq!(ok(" example.com "), ("example.com".into(), true));
        assert_eq!(ok("https://user:pw@example.com:8443/a?token=1#x"), ("example.com:8443/a".into(), false));
        assert_eq!(ok("http://192.168.1.1/"), ("http://192.168.1.1".into(), false));
        assert!(parse("https://user:pw@example.com/").unwrap().0.username().is_empty());
        for bad in ["", "a", "localhost", "http://127.0.0.1", "ftp://example.com", "http://[::1]/", "file:///c:/x", "javascript:alert(1)"] { assert!(parse(bad).is_err(), "{bad}"); }
    }
    #[test]
    fn slowest_part() {
        let base = Stages { dns: 10.0, tcp: 40.0, tls: 50.0, ttfb: 80.0, body: 60.0, bytes: 100_000, status: 200, ..Default::default() };
        assert_eq!(judge(&base).level, "good");
        for (s, k) in [
            (Stages { dns: 1500.0, ..base.clone() }, "DNS"), (Stages { ttfb: 1500.0, ..base.clone() }, "網站本身"), (Stages { tcp: 400.0, tls: 800.0, ttfb: 500.0, ..base.clone() }, "距離"),
            (Stages { body: 4000.0, ..base.clone() }, "下載"), (Stages { redirects: 3, redirect_ms: 1200.0, ..base.clone() }, "轉址"), (Stages { status: 404, ..base.clone() }, "找不到"), (Stages { status: 403, ttfb: 5000.0, ..base.clone() }, "拒絕"),
        ] { assert!(judge(&s).title.contains(k), "{k}"); }
        assert_eq!(judge(&Stages { body: 4000.0, ..base }).level, "serious");
    }
    #[test]
    fn failures() {
        for (e, k) in [("DNS 解析失敗", "查不到"), ("網域遭 DNS 封鎖", "封鎖"), ("建立連線逾時", "連不上"), ("加密交握失敗（憑證或通訊協定有誤）", "安全連線"), ("伺服器錯誤 502", "伺服器出錯"), ("等待回應逾時", "沒有正常")] { assert!(explain(e, false, false).title.contains(k), "{e}"); }
        assert!(explain("建立連線逾時", true, false).title.contains("沒有網路"));
    }
}
