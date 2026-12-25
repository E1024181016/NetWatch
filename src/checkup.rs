//! 一鍵體檢：由近到遠檢查每一段，指出最先出問題的地方
use crate::probes;
use crate::util::median;
use crate::os;
use serde::Serialize;
use std::net::Ipv4Addr;
use std::time::Duration;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sample { pub sent: i64, pub lost: i64, pub ms: Option<f64> }
impl Sample {
    pub fn loss(&self) -> f64 { self.lost as f64 / self.sent.max(1) as f64 }
    pub fn dead(&self) -> bool { self.ms.is_none() }
}
fn sample(n: usize, gap: u64, f: impl Fn() -> Option<f64>) -> Sample {
    let v: Vec<Option<f64>> = (0..n).map(|i| { if i > 0 { std::thread::sleep(Duration::from_millis(gap)); } f() }).collect();
    // 握手超過 1 秒代表第一個封包遺失
    Sample { sent: n as i64, lost: v.iter().filter(|x| x.is_none_or(|x| x >= 1000.0)).count() as i64, ms: median(v) }
}
pub fn ping(ip: Ipv4Addr, n: usize) -> Sample { sample(n, 150, || os::echo(ip, 128, 1000).filter(|e| e.end).map(|e| e.ms as f64)) }
pub fn tcp(ip: &str, port: u16, n: usize) -> Sample { sample(n, 150, || probes::tcp_connect(ip, port)) }

/// 與平時比較；沒有平時值時只判斷丟包與中斷
pub fn grade(s: &Sample, usual: Option<f64>, usual_loss: f64) -> &'static str {
    match s.ms {
        None => "down",
        Some(_) if s.lost >= 2 && s.loss() > usual_loss + 0.2 => "degraded",
        Some(m) if usual.is_some_and(|b| m > b * 1.4 && m > b + 20.0) => "degraded",
        _ => "ok",
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Line { pub key: &'static str, pub name: String, pub state: &'static str, pub value: String, pub note: String }
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Finding { pub level: &'static str, pub title: String, pub detail: String }
#[derive(Default)]
pub struct Facts<'a> {
    pub mobile: bool,
    /// 行動網路沒有路由器可量
    pub gateway: Option<Sample>,
    pub isp: Option<Sample>,
    pub home: &'a str,
    /// 境內量測是否有丟包
    pub home_loss: bool,
    pub abroad: Vec<(String, &'a str)>,
    /// 本機使用中的 DNS
    pub dns: Vec<(String, &'a str, Option<String>)>,
    /// 檢查前的下載與上傳（bit/秒）
    pub traffic: f64,
    pub faults: Vec<String>,
    /// 只有單一端點異常的地區
    pub single: Vec<String>,
}
/// 路由器常略過部分 ping，因此只有境內也丟包時，才把丟包算在路由器這一段
pub fn gateway_state(g: &Sample, home_loss: bool) -> &'static str {
    match g.ms { None => "learning", Some(m) if m > 30.0 => "degraded", _ if g.loss() >= 0.2 && home_loss => "degraded", _ => "ok" }
}
pub fn judge(f: &Facts) -> Finding {
    let out = |level, title: String, detail: String| Finding { level, title, detail };
    let bad = |s: &str| s == "down" || s == "degraded";
    let away: Vec<&str> = f.abroad.iter().filter(|x| bad(x.1)).map(|x| x.0.as_str()).collect();
    let dead = f.home == "down" && !f.abroad.is_empty() && f.abroad.iter().all(|x| x.1 == "down");
    let near = if f.mobile { "請確認訊號強度，或開關一次飛航模式。" } else { "可以靠近 Wi-Fi 基地台、改接網路線，或重新啟動路由器後再檢查一次。" };
    let busy = if f.traffic > 20e6 { format!("檢查時這個裝置正以每秒約 {} Mbit 傳輸資料，延遲可能因此變高，建議停止下載後再檢查一次。", (f.traffic / 1e6).round()) } else { String::new() };
    if dead {
        return if f.gateway.as_ref().is_some_and(|g| g.dead()) { out("critical", "連不到路由器".into(), format!("路由器與外面的網路都沒有回應，問題在家裡這一段。{near}")) }
        else if f.mobile { out("critical", "行動網路沒有連線".into(), format!("所有目的地都沒有回應。{near}")) }
        else { out("critical", "斷在電信商這一段".into(), "路由器有回應，但外面的網路完全不通。請查看數據機的燈號，或聯絡電信商。".into()) };
    }
    let dns: Vec<_> = f.dns.iter().filter(|d| bad(d.1)).collect();
    let mut also = vec![];
    let mut found: Vec<Finding> = vec![];
    if let Some(g) = f.gateway.as_ref().filter(|g| gateway_state(g, f.home_loss) == "degraded") {
        let why = if g.ms.is_some_and(|m| m > 30.0) { format!("到路由器就要 {} ms，正常應在 10 ms 以內", g.ms.unwrap_or(0.0).round()) } else { format!("到路由器就丟失 {}% 的封包", (g.loss() * 100.0).round()) };
        found.push(out("serious", "慢在家裡這一段".into(), format!("{why}，外面的線路再快也會受影響。{near}")));
        also.push("家裡這一段");
    }
    if bad(f.home) {
        let at = match &f.isp { Some(s) if s.ms.is_some_and(|m| m > 50.0) => "從電信商最近的節點就開始變慢，可能是線路或附近機房壅塞。", _ => "" };
        found.push(out(if f.home == "down" { "critical" } else { "serious" }, "慢在電信商這一段".into(), format!("連台灣境內的網站也{}。{at}可以把這份結果提供給電信商客服。", if f.home == "down" { "連不上" } else { "比平時慢或會丟包" })));
        also.push("電信商這一段");
    }
    if let Some(d) = dns.first() {
        let all = dns.len() == f.dns.len();
        found.push(out(if all { "serious" } else { "warning" }, "DNS 有問題".into(), format!("{}：{}。網頁開頭會等很久或打不開，可以先把 DNS 改成 1.1.1.1 或 8.8.8.8。", d.0, d.2.clone().unwrap_or_else(|| "沒有回應".into()))));
        also.push("DNS");
    }
    if !away.is_empty() {
        let most = away.len() * 2 > f.abroad.len();
        let hint = if f.faults.is_empty() { "目前沒有通往這些地區的海纜障礙公告。".into() } else { format!("通往這些地區且有障礙公告的海纜：{}，可能有關，但無法單靠延遲證實。", f.faults.join("、")) };
        let list = away.join("、");
        found.push(if most { out("serious", "慢在國際線路".into(), format!("台灣境內正常，往{list}的連線比平時差。{hint}")) } else { out("warning", format!("只有往{list}的線路異常"), format!("其他地區正常。{hint}")) });
        also.push("國際線路");
    }
    if found.is_empty() {
        return out("good", "這次檢查沒有發現異常".into(), if !busy.is_empty() { busy } else if !f.single.is_empty() { format!("{}有一個端點異常，同地區的其他端點正常，多半是那家業者的問題。", f.single.join("、")) } else { "每一段都和平時差不多。如果仍覺得慢，可能是那個網站或 App 本身的問題，也可以測一次網速。".into() });
    }
    let mut r = found.remove(0);
    if also.len() > 1 {
        // 前面的路段有問題時，後面的一定跟著受影響
        r.detail += &format!("另外{}也有異常，{}。", also[1..].join("、"), if also[1..] == ["DNS"] { "建議一併處理" } else { "可能是受這一段影響，請先處理這一段再檢查一次" });
    }
    r.detail += &busy;
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    fn s(ms: f64, lost: i64) -> Sample { Sample { sent: 10, lost, ms: Some(ms) } }
    fn facts<'a>(home: &'a str, jp: &'a str, us: &'a str) -> Facts<'a> { Facts { gateway: Some(s(1.0, 0)), home, abroad: vec![("日本".into(), jp), ("美國".into(), us), ("香港".into(), "ok")], dns: vec![("中華電信".into(), "ok", None)], ..Default::default() } }
    #[test]
    fn nearest_problem_first() {
        let t = |f: &Facts| judge(f).title;
        assert_eq!(judge(&facts("ok", "ok", "ok")).level, "good");
        assert!(t(&facts("ok", "degraded", "ok")).contains("只有往日本"));
        assert!(t(&facts("ok", "degraded", "down")).contains("國際線路"));
        assert!(t(&facts("degraded", "degraded", "down")).contains("電信商"));
        assert!(t(&Facts { gateway: Some(s(80.0, 0)), ..facts("degraded", "degraded", "ok") }).contains("家裡"));
        assert!(t(&Facts { dns: vec![("x".into(), "down", None)], ..facts("ok", "ok", "ok") }).contains("DNS"));
        let all = || Facts { abroad: vec![("日本".into(), "down")], ..facts("down", "", "") };
        assert!(t(&all()).contains("電信商"));
        assert!(t(&Facts { gateway: Some(Sample { sent: 10, lost: 10, ms: None }), ..all() }).contains("路由器"));
        assert!(t(&Facts { gateway: None, mobile: true, ..all() }).contains("行動網路"));
    }
    #[test]
    fn router_that_ignores_ping_is_not_blamed() {
        assert_eq!(gateway_state(&s(1.0, 4), false), "ok");
        assert_eq!(gateway_state(&s(1.0, 4), true), "degraded");
        let none = Sample { sent: 10, lost: 10, ms: None };
        assert_eq!(gateway_state(&none, false), "learning");
        assert_eq!(judge(&Facts { gateway: Some(none), ..facts("ok", "ok", "ok") }).level, "good");
    }
    #[test]
    fn grades() {
        assert_eq!(grade(&s(100.0, 0), Some(50.0), 0.0), "degraded");
        assert_eq!(grade(&s(100.0, 0), None, 0.0), "ok");
        assert_eq!(grade(&s(50.0, 1), Some(50.0), 0.0), "ok");
        assert_eq!(grade(&s(50.0, 4), Some(50.0), 0.0), "degraded");
        assert_eq!(grade(&s(50.0, 4), Some(50.0), 0.3), "ok", "平時就會丟包的線路不告警");
        assert_eq!(grade(&Sample { sent: 6, lost: 6, ms: None }, None, 0.0), "down");
    }
}
