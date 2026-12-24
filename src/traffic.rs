use crate::re;
use crate::util::get_text;
use crate::win::Counters;
use serde::{Deserialize, Serialize};

pub const PAGE: &str = "https://www.tpix.net.tw/traffic.html";
const DATA: &str = "https://mrtg.chief.com.tw/tpix2.php";
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Tpix { pub max: f64, pub avg: f64, pub now: f64, pub at: Option<i64> }
/// 讀取 MRTG 頁面的「5 分鐘平均」一列；單位為 bit/秒
pub fn parse_tpix(html: &str) -> Result<Tpix, String> {
    let t = re!(r"<[^>]+>").replace_all(html, " ");
    let t = re!(r"&nbsp;|\s+").replace_all(&t, " ");
    let day = t.find("Daily' Graph").map_or("", |i| { let d = &t[i..]; &d[..d.find("Weekly' Graph").unwrap_or(d.len())] });
    let row = re!(r"\bIn (.*?)(?: Out |$)").captures(day).map_or(String::new(), |c| c[1].to_string());
    let v: Vec<f64> = re!(r"([\d.]+) ([kMGT]?)b/s").captures_iter(&row).filter_map(|m| Some(m[1].parse::<f64>().ok()? * match &m[2] { "k" => 1e3, "M" => 1e6, "G" => 1e9, "T" => 1e12, _ => 1.0 })).collect();
    if v.len() < 3 { return Err("格式已變更".into()); }
    // 頁面為台灣時間
    let at = re!(r"last updated \w+, (\d+ \w+ \d{4}) at (\d+:\d+)").captures(&t).and_then(|c| chrono::NaiveDateTime::parse_from_str(&format!("{} {}", &c[1], &c[2]), "%d %B %Y %H:%M").ok()).map(|d| (d.and_utc().timestamp() - 8 * 3600) * 1000);
    Ok(Tpix { max: v[0], avg: v[1], now: v[2], at })
}
pub fn fetch_tpix() -> Result<serde_json::Value, String> { Ok(serde_json::json!(parse_tpix(&get_text(DATA, 20)?)?)) }

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
pub struct Pair { pub rx: f64, pub tx: f64 }
#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct Usage { pub name: String, pub at: i64, pub last: Pair, pub day: String, pub from: i64, pub rx: f64, pub tx: f64, pub rate: Option<Pair> }
/// 累加今日用量。計數在重開機或換網卡時會歸零，該段不計；跨日的一段算進新的一天
pub fn add_usage(prev: Option<&Usage>, c: &Counters, now: i64, day: &str) -> Usage {
    let last = Pair { rx: c.rx as f64, tx: c.tx as f64 };
    let same = prev.filter(|p| p.name == c.name && last.rx >= p.last.rx && last.tx >= p.last.tx);
    let dt = same.map_or(0.0, |p| (now - p.at) as f64 / 1000.0);
    let d = same.map_or(Pair::default(), |p| Pair { rx: last.rx - p.last.rx, tx: last.tx - p.last.tx });
    let near = dt > 0.0 && dt < 60.0;
    let today = prev.filter(|p| p.day == day);
    let used = if today.is_none() && !near { Pair::default() } else { d.clone() }; // 隔了很久才跨日，無法分出屬於哪一天
    Usage { name: c.name.clone(), at: now, last, day: day.into(), from: today.map_or(now, |p| p.from), rx: today.map_or(0.0, |p| p.rx) + used.rx, tx: today.map_or(0.0, |p| p.tx) + used.tx, rate: near.then(|| Pair { rx: d.rx / dt, tx: d.tx / dt }) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tpix() {
        let h = "<p>The statistics were last updated <b>Thursday, 24 December 2026 at 22:35</b></p>`Daily' Graph (5 Minute Average)<table><tr><td>Max</td><td>In</td><td>463.8 Gb/s (1.3%)</td><td>322.6 Gb/s (0.9%)</td><td>1.2 Tb/s (1.3%)</td></tr><tr><td>Out</td><td>1.0 Gb/s</td></tr></table>`Weekly' Graph <td>In</td><td>9 Gb/s</td>";
        let r = parse_tpix(h).unwrap();
        assert_eq!([r.max, r.avg, r.now].map(f64::round), [463.8e9, 322.6e9, 1.2e12]);
        assert_eq!(r.at, Some(1_798_122_900_000));
        assert!(parse_tpix("<html>維護中</html>").is_err());
    }
    #[test]
    fn daily() {
        let c = |rx, tx| Counters { name: "a".into(), rx, tx };
        let u = add_usage(None, &c(1000, 100), 0, "d1");
        assert_eq!((u.rx, &u.rate), (0., &None));
        let u = add_usage(Some(&u), &c(3000, 300), 10_000, "d1");
        assert_eq!((u.rx, u.tx, u.rate.as_ref().unwrap().rx), (2000., 200., 200.));
        let u = add_usage(Some(&u), &c(50, 5), 20_000, "d1");
        assert_eq!((u.rx, &u.rate), (2000., &None));
        let u = add_usage(Some(&u), &c(1050, 5), 3_600_000, "d1");
        assert_eq!((u.rx, &u.rate), (3000., &None));
        assert_eq!(add_usage(Some(&u), &c(1150, 5), 3_610_000, "d2").rx, 100.);
        assert_eq!(add_usage(Some(&u), &c(9_000_000_000, 5), 90_000_000, "d2").rx, 0.);
        assert_eq!(add_usage(Some(&u), &Counters { name: "b".into(), rx: 5000, tx: 9 }, 3_610_000, "d1").rx, 3000.);
    }
}
