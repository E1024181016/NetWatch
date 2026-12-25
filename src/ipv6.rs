//! IPv6 連線監測：有沒有 IPv6、與 IPv4 的延遲差距，以及 IPv6 故障
use crate::checkup::Finding;
use crate::probes::{self, dns_ask, tcp_connect, AAAA};
use crate::util::{median, par, DAY};
use serde::{Deserialize, Serialize};
use std::net::{Ipv6Addr, UdpSocket};

/// 同一個網址同時提供 IPv4 與 IPv6，才能比較線路本身的差別
const SPOTS: [(&str, &str, &str); 9] = [
    ("台灣", "中華電信", "speed.hinet.net"), ("台灣", "TWNIC", "www.twnic.tw"),
    ("香港", "AWS", "s3.dualstack.ap-east-1.amazonaws.com"), ("東京", "AWS", "s3.dualstack.ap-northeast-1.amazonaws.com"), ("首爾", "AWS", "s3.dualstack.ap-northeast-2.amazonaws.com"),
    ("新加坡", "AWS", "s3.dualstack.ap-southeast-1.amazonaws.com"), ("雪梨", "AWS", "s3.dualstack.ap-southeast-2.amazonaws.com"), ("奧勒岡", "AWS", "s3.dualstack.us-west-2.amazonaws.com"), ("法蘭克福", "AWS", "s3.dualstack.eu-central-1.amazonaws.com"),
];
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind { #[default] None, Tunnel, Native }
/// Teredo 與 6to4 是 Windows 等系統自動建立的通道，不是電信商提供的 IPv6
pub fn kind(ip: Ipv6Addr) -> Kind {
    let s = ip.segments();
    if s[0] & 0xe000 != 0x2000 { Kind::None } else if s[0] == 0x2002 || (s[0] == 0x2001 && s[1] == 0) { Kind::Tunnel } else { Kind::Native }
}
/// 系統連外時會使用的位址；UDP 的 connect 只選路由，不會送出封包
fn local() -> Kind {
    let f = || { let s = UdpSocket::bind("[::]:0").ok()?; s.connect("[2001:4860:4860::8888]:53").ok()?; match s.local_addr().ok()? { std::net::SocketAddr::V6(a) => Some(kind(*a.ip())), _ => None } };
    f().unwrap_or_default()
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Row { pub name: String, pub org: String, pub v4: Option<f64>, pub v6: Option<f64> }
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub at: i64, pub kind: Kind, pub rows: Vec<Row>,
    /// 系統的 DNS 有沒有回覆 IPv6 位址
    pub dns: bool,
    /// 最近一天每次檢查的時間與是否正常，只在有 IPv6 時記錄
    pub log: Vec<(i64, bool)>,
    pub fails: u32, pub alerted: bool,
}
fn dead(rows: &[Row]) -> bool { !rows.is_empty() && rows.iter().all(|r| r.v6.is_none()) }
fn v4_ok(rows: &[Row]) -> bool { rows.iter().filter(|r| r.v4.is_some()).count() * 2 > rows.len() }

pub fn judge(s: &State) -> Finding {
    let out = |level, title: &str, detail: String| Finding { level, title: title.into(), detail };
    let rows = &s.rows;
    match s.kind {
        Kind::None => return out("none", "這個網路沒有 IPv6", "目前只使用 IPv4，瀏覽網頁和一般使用不受影響。需要時可以詢問電信商是否提供，並在路由器開啟 IPv6。".into()),
        Kind::Tunnel => return out("none", "只有系統自動建立的 IPv6 通道", "這不是電信商提供的 IPv6，瀏覽器通常不會使用，因此不列入監測。".into()),
        Kind::Native => {}
    }
    if dead(rows) && !v4_ok(rows) { return out("critical", "IPv4 和 IPv6 都連不上", "應該是整個網路中斷，可以做一次網路體檢。".into()); }
    if dead(rows) { return out("serious", "有 IPv6 位址，但連不出去", "瀏覽器會先試 IPv6 再改用 IPv4，開網頁可能多等一下，部分程式會等更久。請重新啟動路由器；如果沒有改善，可以先在路由器關閉 IPv6，並向電信商反應。".into()); }
    let bad: Vec<&str> = rows.iter().filter(|r| r.v6.is_none() && r.v4.is_some()).map(|r| r.name.as_str()).fold(vec![], |mut v, n| { if !v.contains(&n) { v.push(n); } v });
    if !bad.is_empty() { return out("warning", "部分地區的 IPv6 連不上", format!("連不上的有{}，IPv4 正常。連到這些地方可能要多等一下，通常是電信商或對方的線路問題。", bad.join("、"))); }
    if !v4_ok(rows) { return out("warning", "IPv6 正常，但 IPv4 連不上", "只支援 IPv4 的網站會打不開，請重新啟動路由器。".into()); }
    let diff: Vec<(f64, f64, &str)> = rows.iter().filter_map(|r| Some((r.v6? - r.v4?, r.v4?, r.name.as_str()))).collect();
    let slow: Vec<&str> = diff.iter().filter(|(d, b, _)| *d > 20.0 && *d > b * 0.3).map(|x| x.2).collect();
    if !slow.is_empty() { return out("warning", "IPv6 比 IPv4 慢", format!("{}走 IPv6 明顯較慢，可能繞了較遠的路線。瀏覽器多半優先使用 IPv6，所以會有影響。", slow.join("、"))); }
    if !s.dns { return out("warning", "IPv6 正常，但 DNS 沒有提供 IPv6 位址", "連線沒有問題，只是目前的 DNS 查不到網站的 IPv6 位址，所以實際上都走 IPv4。可以改用 1.1.1.1 或 8.8.8.8。".into()); }
    let mid = median(diff.iter().map(|x| Some(x.0))).unwrap_or(0.0);
    out("good", "IPv6 正常", if mid.abs() <= 5.0 { "速度與 IPv4 差不多。".into() } else { format!("延遲比 IPv4 {} {} ms 左右。", if mid < 0.0 { "少" } else { "多" }, mid.abs().round()) })
}
#[derive(Debug, PartialEq)]
pub enum Change { Down, Up }
/// 連續 3 次全部連不上而 IPv4 正常才通知，避免短暫不穩造成誤報
pub fn step(old: &State, mut new: State) -> (State, Option<Change>) {
    (new.log, new.fails, new.alerted) = (old.log.iter().filter(|x| new.at - x.0 < DAY).copied().collect(), old.fails, old.alerted);
    if new.kind != Kind::Native { new.fails = 0; new.alerted = false; return (new, None); }
    if !v4_ok(&new.rows) && dead(&new.rows) { return (new, None); } // 整個網路中斷，不是 IPv6 的問題
    let bad = dead(&new.rows);
    new.log.push((new.at, !bad));
    if !bad { new.fails = 0; return if std::mem::take(&mut new.alerted) { (new, Some(Change::Up)) } else { (new, None) }; }
    new.fails += 1;
    if new.fails >= 3 && !new.alerted { new.alerted = true; return (new, Some(Change::Down)); }
    (new, None)
}

fn resolve6(host: &str, system: &[String]) -> (Option<String>, bool) {
    let ask = |s: &str| dns_ask(s, host, AAAA, 1, true).ans.aaaa.first().map(|x| x.to_string());
    if let Some(ip) = system.iter().take(2).find_map(|s| ask(s)) { return (Some(ip), true); }
    (["8.8.8.8", "168.95.1.1"].iter().find_map(|s| ask(s)), false)
}
fn best(ip: Option<String>) -> Option<f64> { let ip = ip?; (0..3).filter_map(|_| tcp_connect(&ip, 443)).reduce(f64::min) }
/// 沒有 IPv6 時不必連線，立即回傳
pub fn measure(at: i64, system: &[String]) -> State {
    let mut s = State { at, kind: local(), ..Default::default() };
    if s.kind != Kind::Native { return s; }
    let r = par(&SPOTS, |(name, org, host)| {
        let (v6, by_system) = resolve6(host, system);
        (Row { name: name.to_string(), org: org.to_string(), v4: best(probes::resolve_host(host)), v6: best(v6) }, by_system)
    });
    s.dns = r.iter().any(|x| x.1);
    s.rows = r.into_iter().map(|x| x.0).collect();
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    fn st(at: i64, v: &[(Option<f64>, Option<f64>)]) -> State { State { at, kind: Kind::Native, dns: true, rows: v.iter().enumerate().map(|(i, (a, b))| Row { name: format!("區{i}"), org: String::new(), v4: *a, v6: *b }).collect(), ..Default::default() } }
    #[test]
    fn address_kinds() {
        for (a, k) in [("2001:b000:588::1", Kind::Native), ("2001:0:1::1", Kind::Tunnel), ("2002:102::1", Kind::Tunnel), ("fe80::1", Kind::None), ("fd00::1", Kind::None), ("::1", Kind::None)] { assert_eq!(kind(a.parse().unwrap()), k, "{a}"); }
    }
    #[test]
    fn verdicts() {
        let t = |v: &[(Option<f64>, Option<f64>)]| judge(&st(0, v)).title;
        let (a, n) = (Some(30.0), None);
        assert_eq!(t(&[(a, a), (a, Some(33.0))]), "IPv6 正常");
        assert!(t(&[(a, n), (a, n)]).contains("連不出去") && t(&[(n, n), (n, n)]).contains("都連不上") && t(&[(a, a), (a, n)]).contains("部分地區") && t(&[(n, a), (n, a)]).contains("IPv4 連不上"));
        assert!(t(&[(a, a), (a, Some(90.0))]).contains("慢"));
        assert!(judge(&State { dns: false, ..st(0, &[(a, a)]) }).title.contains("DNS"));
        assert!(judge(&State::default()).title.contains("沒有 IPv6"));
    }
    #[test]
    fn alerts() {
        let (a, n) = (Some(30.0), None);
        let mut s = State::default();
        let mut got = vec![];
        // 第三次是整個網路中斷，不計入
        for (i, v) in [(a, a), (a, n), (n, n), (a, n), (a, n), (a, n), (a, a), (a, a)].into_iter().enumerate() { let (x, c) = step(&s, st(i as i64, &[v])); s = x; got.push(c); }
        assert_eq!(got, [None, None, None, None, Some(Change::Down), None, Some(Change::Up), None]);
        assert_eq!(s.log.iter().filter(|x| x.1).count(), 3);
        assert_eq!(step(&s, st(DAY * 2, &[(a, a)])).0.log.len(), 1);
    }
    #[test]
    fn connects_over_v6() {
        // 沒有 IPv6 協定的電腦略過
        let Ok(l) = std::net::TcpListener::bind("[::1]:0") else { return };
        assert!(tcp_connect("::1", l.local_addr().unwrap().port()).is_some());
    }
}
