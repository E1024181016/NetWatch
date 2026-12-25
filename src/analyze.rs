use crate::probes::{DnsRow, Probe};
use crate::util::median;
use serde::Serialize;

pub const MIN_BASELINE: i64 = 20;
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Baseline { pub n: i64, pub value: Option<f64>, pub loss: f64 }
impl Baseline { pub fn ready(&self) -> Option<f64> { if self.n >= MIN_BASELINE { self.value } else { None } } }

#[derive(Clone, Debug, Serialize, Default)]
pub struct Eval { pub rtt: Option<f64>, pub loss: Option<f64>, pub baseline: Option<f64>, pub state: &'static str, #[serde(skip_serializing_if = "Option::is_none")] pub reason: Option<String> }

/// rows：由新到舊
pub fn evaluate_target(rows: &[Probe], baseline: &Baseline) -> Eval {
    if rows.is_empty() { return Eval { state: "learning", ..Default::default() }; }
    let recent = &rows[..rows.len().min(10)];
    let sent: i64 = recent.iter().map(|r| r.sent).sum();
    let loss = if sent > 0 { recent.iter().map(|r| r.lost).sum::<i64>() as f64 / sent as f64 } else { 0.0 };
    let (rtt, base) = (median(rows.iter().take(5).map(|r| r.rtt)), baseline.ready());
    let out = |state, reason| Eval { rtt, loss: Some(loss), baseline: base, state, reason };
    if rows.len() >= 3 && rows[..3].iter().all(|r| r.rtt.is_none()) { return out("down", None); }
    if sent >= 20 && loss >= base.map_or(0.5, |_| (baseline.loss + 0.15).max(0.2)) { return out("degraded", Some(format!("丟包 {}%", (loss * 100.0).round()))); }
    let Some(b) = base else { return out("learning", None) };
    if let Some(r) = rtt && r > b * 1.4 && r > b + 20.0 { return out("degraded", Some(format!("延遲 {} ms，平時 {} ms", r.round(), b.round()))); }
    out("ok", None)
}

/// 單一端點異常多半是該業者的問題，需過半端點異常才視為整區異常
pub fn evaluate_region(states: &[&'static str]) -> &'static str {
    let n = |k| states.iter().filter(|s| **s == k).count();
    let (down, bad) = (n("down"), n("down") + n("degraded"));
    if !states.is_empty() && down == states.len() { "down" } else if bad * 2 > states.len() { "degraded" } else if bad > 0 { "partial" }
    else if states.iter().all(|s| *s == "learning") { "learning" } else { "ok" }
}

#[derive(Clone, Debug, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DnsEval { pub ms: Option<f64>, pub fresh_ms: Option<f64>, pub baseline: Option<f64>, pub state: &'static str, #[serde(skip_serializing_if = "Option::is_none")] pub reason: Option<String> }

pub fn evaluate_dns(rows: &[DnsRow], baseline: &Baseline) -> DnsEval {
    if rows.is_empty() { return DnsEval { state: "learning", ..Default::default() }; }
    let (ms, base) = (median(rows.iter().take(5).map(|r| r.ms)), baseline.ready());
    let out = |state, reason: Option<String>| DnsEval { ms, fresh_ms: median(rows.iter().take(5).map(|r| r.fresh_ms)), baseline: base, state, reason };
    let two = |f: &dyn Fn(&DnsRow) -> bool| rows.len() >= 2 && rows[..2].iter().all(f);
    if rows.len() >= 3 && rows[..3].iter().all(|r| r.ok == 0) { return out("down", Some("連續 3 次無回應".into())); }
    if two(&|r| r.hijack) { return out("degraded", Some("不存在的網域遭改寫".into())); }
    if two(&|r| !r.bogus.is_empty()) { return out("degraded", Some(format!("{} 回應內網位址", rows[0].bogus.join("、")))); }
    if two(&|r| r.ok < r.total) { return out("degraded", Some(format!("部分解析失敗：{}", rows[0].failed.join("、")))); }
    if let (Some(b), Some(m)) = (base, ms) && m > (b * 3.0).max(b + 80.0) { return out("degraded", Some(format!("回應 {} ms，平時 {} ms", m.round(), b.round()))); }
    out("ok", None)
}

/// 品質在門檻附近來回時，恢復後要維持一段時間才算結束，避免反覆通報；中斷等嚴重狀況則立即告知恢復
pub const SETTLE: i64 = 30 * 60_000;
pub fn settled(last: Option<&str>, level: &str, since: &mut Option<i64>, now: i64) -> bool {
    if level != "good" || last != Some("warning") { *since = None; return true; }
    now - *since.get_or_insert(now) >= SETTLE
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Verdict { pub level: &'static str, pub title: String, pub detail: String }
pub struct Reg<'a> { pub id: &'a str, pub name: &'a str, pub domestic: bool, pub state: &'a str }
pub struct Dn<'a> { pub name: &'a str, pub group: &'a str, pub system: bool, pub state: &'a str }
/// 進行中的國際海纜障礙
#[derive(Clone, Default)]
pub struct Fault { pub label: String, pub regions: Vec<String> }

fn v(level: &'static str, title: impl Into<String>, detail: impl Into<String>) -> Verdict { Verdict { level, title: title.into(), detail: detail.into() } }
pub fn diagnose(regions: &[Reg], dns: &[Dn], gateway: Option<bool>, faults: &[Fault]) -> Verdict {
    let learning = || v("learning", "正在建立基準值", "約需 15 分鐘才能判斷延遲是否異常。連線中斷不需等待，連續 3 回合失敗就會告警。");
    fn uniq(xs: Vec<&str>) -> Vec<&str> { let mut o: Vec<&str> = vec![]; for x in xs { if !o.contains(&x) { o.push(x); } } o }
    let tw = regions.iter().find(|r| r.domestic).map(|r| r.state);
    let intl: Vec<_> = regions.iter().filter(|r| !r.domestic).collect();
    let down: Vec<_> = intl.iter().filter(|r| r.state == "down").collect();
    let slow: Vec<_> = intl.iter().filter(|r| r.state == "degraded").collect();
    let bad: Vec<_> = down.iter().chain(&slow).collect();
    let names = |xs: Vec<&str>| xs.join("、");
    let bad_names = names(bad.iter().map(|r| r.name).collect());
    let recursive: Vec<_> = dns.iter().filter(|d| d.group != "auth").collect();

    if regions.iter().all(|r| r.state == "learning") { return learning(); }
    if tw == Some("down") && down.len() == intl.len() {
        return if gateway == Some(false) { v("critical", "本機或區域網路斷線", "連預設閘道都無法到達，與海纜或 ISP 無關。請檢查網路線、Wi-Fi 或路由器。") }
        else { v("critical", "ISP 連線中斷", "境內與海外端點全部無法連線，但預設閘道沒有異常。問題可能在數據機、線路或 ISP。") };
    }
    if !intl.is_empty() && down.len() == intl.len() { return v("critical", "海外連線全面中斷", "境內仍可連線，所有海外區域都無法到達。問題在國際出口。"); }
    let related = uniq(faults.iter().filter(|f| f.regions.iter().any(|id| bad.iter().any(|r| r.id == id))).map(|f| f.label.as_str()).collect());
    let hint = if related.is_empty() { "目前官方公告中沒有通往這些區域的海纜障礙。".into() } else { format!("通往這些區域且目前有障礙的海纜：{}。兩者時間相近時可能有關，但無法僅由延遲證實。", related.join("、")) };
    if let Some(t @ ("down" | "degraded")) = tw {
        return v("serious", "境內連線異常", format!("{}{}。應先排查 ISP 或本地線路，而非海纜。", if t == "down" { "境內端點無法到達" } else { "境內端點品質下降" }, if bad.is_empty() { String::new() } else { format!("，海外的{bad_names}也受影響") }));
    }
    if bad.len() >= 2 || !down.is_empty() {
        let d = !down.is_empty();
        return v(if d { "critical" } else { "serious" }, format!("{bad_names}連線{}", if d { "中斷或異常" } else { "品質下降" }), format!("境內正常，問題出在國際路徑。{hint}"));
    }
    if !recursive.is_empty() && recursive.iter().all(|d| d.state == "down") { return v("critical", "DNS 全面失效", "IP 連線正常，但所有解析器都沒有回應。UDP 53 可能遭阻擋。"); }
    if dns.iter().any(|d| d.system && d.state == "down") { return v("serious", "系統使用的 DNS 沒有回應", "IP 連線正常。可先改用下方表格中狀態正常的解析器。"); }
    if !slow.is_empty() {
        return v("warning", format!("{bad_names}連線品質下降"), format!("{}{hint}", if intl.iter().any(|r| r.state == "learning") { "其他區域仍在建立基準值。" } else { "其他海外區域沒有整區異常。" }));
    }
    let dns_bad: Vec<_> = dns.iter().filter(|d| d.state == "down" || d.state == "degraded").map(|d| d.name).collect();
    if !dns_bad.is_empty() { return v("warning", "部分 DNS 異常", format!("海外連線正常。異常的解析器：{}。", dns_bad.join("、"))); }
    if regions.iter().any(|r| r.state == "learning") { return learning(); }
    v("good", "海外連線正常", if faults.is_empty() { "所有海外區域與 DNS 都在平時範圍內。".into() } else {
        format!("目前有 {} 條國際海纜障礙中，但各區域延遲都與平時相近。平時值取自最近 7 天，若障礙發生得更早，其影響已包含在內。", uniq(faults.iter().map(|f| f.label.as_str()).collect()).len())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn rows(n: usize, rtt: Option<f64>, lost: i64) -> Vec<Probe> { vec![Probe { rtt, sent: 2, lost }; n] }
    fn base(n: i64, v: f64, loss: f64) -> Baseline { Baseline { n, value: Some(v), loss } }
    #[test]
    fn target() {
        let (b, none) = (base(100, 50.0, 0.0), Baseline::default());
        let s = |r: &[Vec<Probe>], b: &Baseline| evaluate_target(&r.concat(), b).state;
        assert_eq!(s(&[rows(10, Some(52.), 0)], &b), "ok");
        assert_eq!(s(&[rows(10, Some(120.), 0)], &b), "degraded");
        assert_eq!(s(&[rows(10, Some(52.), 1)], &b), "degraded");
        assert_eq!(s(&[rows(3, None, 2), rows(7, Some(50.), 0)], &b), "down");
        assert_eq!(s(&[rows(1, None, 2), rows(9, Some(50.), 0)], &b), "ok");
        assert_eq!(s(&[rows(10, Some(15.), 0)], &base(100, 5., 0.)), "ok");
        assert_eq!(s(&[rows(6, Some(52.), 1), rows(4, Some(52.), 0)], &base(100, 50., 0.25)), "ok", "平時就會丟包的線路不告警");
        let some = [rows(5, Some(52.), 1), rows(5, Some(52.), 0)];
        assert_eq!(s(&some, &none), "learning");
        assert_eq!(s(&some, &b), "degraded");
        assert_eq!(s(&[rows(10, Some(52.), 1)], &none), "degraded");
        assert_eq!(s(&[rows(4, Some(50.), 0)], &none), "learning");
    }
    #[test]
    fn region() {
        assert_eq!(evaluate_region(&["down", "ok"]), "partial");
        assert_eq!(evaluate_region(&["down", "degraded"]), "degraded");
        assert_eq!(evaluate_region(&["down", "down"]), "down");
    }
    #[test]
    fn dns() {
        let ok = DnsRow { ok: 5, total: 5, ms: Some(10.), fresh_ms: Some(50.), ..Default::default() };
        let s = |r: DnsRow, b: &Baseline| evaluate_dns(&vec![r; 5], b).state;
        let (b, none) = (base(50, 10., 0.), Baseline::default());
        assert_eq!(s(ok.clone(), &b), "ok");
        assert_eq!(s(DnsRow { ok: 0, ms: None, ..ok.clone() }, &none), "down");
        assert_eq!(s(DnsRow { hijack: true, ..ok.clone() }, &none), "degraded");
        assert_eq!(s(DnsRow { bogus: vec!["a.com".into()], ..ok.clone() }, &none), "degraded");
        assert_eq!(s(DnsRow { ms: Some(200.), ..ok }, &b), "degraded");
    }
    #[test]
    fn settling() {
        let mut s = None;
        let w = Some("warning");
        assert!(!settled(w, "good", &mut s, 0) && !settled(w, "good", &mut s, SETTLE - 1) && settled(w, "warning", &mut s, SETTLE));
        assert!(!settled(w, "good", &mut s, SETTLE + 5) && settled(w, "good", &mut s, SETTLE * 2 + 5));
        assert!(settled(Some("critical"), "good", &mut s, 0) && settled(None, "good", &mut s, 0));
    }
    #[test]
    fn overall() {
        let full = |tw, jp, us, gw, dns: &str, f: &[Fault]| diagnose(&[Reg { id: "tw", name: "台灣", domestic: true, state: tw }, Reg { id: "jp", name: "日本", domestic: false, state: jp }, Reg { id: "us", name: "美國", domestic: false, state: us }], &[Dn { name: "x", group: "tw", system: false, state: dns }], Some(gw), f);
        let mk = |tw, jp, us| full(tw, jp, us, true, "ok", &[]);
        assert!(full("down", "down", "down", false, "ok", &[]).title.contains("區域網路"));
        assert!(mk("down", "down", "down").title.contains("ISP"));
        assert!(mk("ok", "down", "down").title.contains("海外連線全面中斷"));
        assert!(full("ok", "degraded", "degraded", true, "ok", &[Fault { label: "TPE".into(), regions: vec!["us".into()] }]).detail.contains("TPE"));
        assert_eq!(mk("ok", "degraded", "ok").level, "warning");
        assert_eq!(mk("ok", "ok", "ok").level, "good");
        assert_eq!(mk("ok", "partial", "learning").level, "learning", "尚有區域無基準時不可宣稱正常");
        assert_eq!(mk("learning", "down", "learning").level, "critical");
        assert!(full("ok", "ok", "ok", true, "down", &[]).title.contains("DNS 全面失效"));
    }
}
