//! 雲端業者公布的機房狀態。各家分開抓，一家失敗不影響其他家
use crate::engine::{arr, st};
use crate::util::{get_bytes, get_json, get_text, now, par, DAY};
use serde_json::{json, Value};

type Res = Result<Value, String>;
const KEEP: i64 = 7 * DAY; // 已恢復的通報保留天數
fn stamp(s: &str) -> Option<i64> { chrono::DateTime::parse_from_rfc3339(s).or_else(|_| chrono::DateTime::parse_from_rfc2822(s)).ok().map(|t| t.timestamp_millis()) }
fn short(s: &str) -> String { let s = s.trim(); if s.chars().count() > 700 { s.chars().take(700).chain("…".chars()).collect() } else { s.into() } }
fn bad() -> String { "格式已變更".into() }

/// AWS 以 UTF-16 傳回；狀態 0 為已恢復、1 為告知、2 為效能下降、3 為中斷
pub fn parse_aws(b: &[u8], t: i64) -> Res {
    let text = match b { [0xFE, 0xFF, r @ ..] => String::from_utf16_lossy(&r.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect::<Vec<_>>()),
        [0xFF, 0xFE, r @ ..] => String::from_utf16_lossy(&r.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>()), _ => String::from_utf8_lossy(b).into_owned() };
    let v: Value = serde_json::from_str(&text).map_err(|_| bad())?;
    let n = |v: &Value| v.as_i64().or_else(|| v.as_str()?.parse().ok());
    Ok(v.as_array().ok_or_else(bad)?.iter().filter_map(|e| {
        let (s, last) = (n(&e["status"])?, arr(&e["event_log"]).iter().max_by_key(|l| n(&l["timestamp"])));
        let end = (s == 0).then(|| last.and_then(|l| n(&l["timestamp"]))).flatten().map(|x| x * 1000);
        if s == 0 && end.is_none_or(|x| t - x > KEEP) { return None; }
        let hit = e["impacted_services"].as_object().map_or(0, |o| o.values().filter(|x| n(&x["current"]).is_some_and(|c| c > 0)).count());
        Some(json!({ "r": [st(e, "arn").split(':').nth(3).unwrap_or("")], "lv": if s >= 3 { "critical" } else { "warning" }, "title": st(e, "summary"), "text": short(last.map_or("", |l| st(l, "message"))), "at": n(&e["date"])? * 1000, "end": end, "n": hit }))
    }).collect())
}
pub fn parse_gcp(v: &Value, t: i64) -> Res {
    Ok(v.as_array().ok_or_else(bad)?.iter().filter_map(|e| {
        let end = e["end"].as_str().and_then(stamp);
        if end.is_some_and(|x| t - x > KEEP) || st(e, "status_impact") == "SERVICE_INFORMATION" { return None; }
        let at = ["currently_affected_locations", "previously_affected_locations"].iter().map(|k| arr(&e[*k])).find(|l| !l.is_empty()).unwrap_or(&[]);
        Some(json!({ "r": at.iter().map(|l| l["id"].clone()).collect::<Vec<_>>(), "lv": if st(e, "status_impact") == "SERVICE_OUTAGE" { "critical" } else { "warning" }, "title": st(e, "external_desc"), "text": short(st(&e["most_recent_update"], "text")), "at": stamp(st(e, "begin"))?, "end": end, "n": arr(&e["affected_products"]).len() }))
    }).collect())
}
/// Azure 的 RSS 平時是空的，只有大範圍事件才會出現
pub fn parse_azure(x: &str) -> Res {
    if !x.contains("<title>Azure Status</title>") { return Err(bad()); }
    let tag = |s: &str, k: &str| s.split_once(&format!("<{k}>")).and_then(|r| r.1.split_once(&format!("</{k}>"))).map_or(String::new(), |r| plain(r.0));
    Ok(x.split("<item>").skip(1).map(|i| { let i = i.split("</item>").next().unwrap_or(""); json!({ "r": [], "lv": "warning", "title": tag(i, "title"), "text": short(&tag(i, "description")), "at": stamp(&tag(i, "pubDate")), "end": null, "n": 0 }) }).collect())
}
fn plain(s: &str) -> String {
    let un = |s: &str| s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'").replace("&nbsp;", " ").replace("&amp;", "&");
    let s = un(s.trim().trim_start_matches("<![CDATA[").trim_end_matches("]]>"));
    un(&crate::re!("<[^>]*>").replace_all(&s, " ")).split_whitespace().collect::<Vec<_>>().join(" ")
}
pub fn parse_oci(v: &Value) -> Res {
    let l = v["regionHealthReports"].as_array().ok_or_else(bad)?;
    Ok(l.iter().filter_map(|r| {
        let hit: Vec<&Value> = arr(&r["serviceHealthReports"]).iter().filter(|s| !matches!(st(s, "serviceStatus"), "NormalPerformance" | "InformationalMessage" | "")).collect();
        if hit.is_empty() { return None; }
        let out = hit.iter().any(|s| { let x = st(s, "serviceStatus").to_lowercase(); x.contains("outage") || x.contains("disruption") });
        Some(json!({ "r": [r["regionCanonicalName"]], "lv": if out { "critical" } else { "warning" }, "title": hit.iter().map(|s| st(s, "serviceName")).take(6).collect::<Vec<_>>().join(", "), "text": "", "at": null, "end": null, "n": hit.len() }))
    }).collect())
}
/// Cloudflare 的據點名稱為「城市, 國家 - (機場代號)」；異常時流量會改由附近據點服務
pub fn parse_cf(v: &Value) -> Res {
    let l = arr(&v["components"]);
    let of = |want: &[&str]| l.iter().filter(|c| want.contains(&st(c, "status"))).filter_map(|c| Some(st(c, "name").split_once(" - (")?.1.trim_end_matches(')').to_string())).collect::<Vec<_>>();
    if l.is_empty() { return Err(bad()); }
    Ok(json!({ "down": of(&["major_outage"]), "part": of(&["partial_outage", "degraded_performance"]), "fix": of(&["under_maintenance"]) }))
}
/// Cloudflare 公布的 IPv4 網段（cloudflare.com/ips-v4），多年沒有變動
const CF: [(&str, u8); 15] = [("173.245.48.0", 20), ("103.21.244.0", 22), ("103.22.200.0", 22), ("103.31.4.0", 22), ("141.101.64.0", 18), ("108.162.192.0", 18), ("190.93.240.0", 20), ("188.114.96.0", 20), ("197.234.240.0", 22), ("198.41.128.0", 17), ("162.158.0.0", 15), ("104.16.0.0", 13), ("104.24.0.0", 14), ("172.64.0.0", 13), ("131.0.72.0", 22)];
pub fn is_cf(ip: &str) -> bool {
    let n = |s: &str| s.parse::<std::net::Ipv4Addr>().ok().map(u32::from);
    n(ip).is_some_and(|ip| CF.iter().any(|(a, b)| n(a).is_some_and(|a| (a ^ ip) >> (32 - b) == 0)))
}
pub fn fetch(old: Option<&Value>) -> Res {
    let t = now();
    let got = par(&["aws", "gcp", "azure", "oci", "cf"], |k| (*k, match *k {
        "aws" => get_bytes("https://health.aws.amazon.com/public/currentevents", 40).and_then(|b| parse_aws(&b, t)),
        "gcp" => get_json("https://status.cloud.google.com/incidents.json", 40).and_then(|v| parse_gcp(&v, t)),
        "azure" => get_text("https://azure.status.microsoft/en-us/status/feed/", 40).and_then(|x| parse_azure(&x)),
        // 完整清單很大，總覽顯示有異常時才抓
        "oci" => get_json("https://ocistatus.oraclecloud.com/api/v2/status.json", 40).and_then(|v| match st(&v["status"], "indicator") { "" => Err(bad()), "none" => Ok(json!([])), _ => get_json("https://ocistatus.oraclecloud.com/api/v2/components.json", 60).and_then(|v| parse_oci(&v)) }),
        _ => get_json("https://www.cloudflarestatus.com/api/v2/components.json", 40).and_then(|v| parse_cf(&v)),
    }));
    if got.iter().all(|x| x.1.is_err()) { return Err(got.into_iter().find_map(|x| x.1.err()).unwrap_or_default()); }
    let (mut out, mut err) = (json!({}), json!({}));
    for (k, r) in got { match r { Ok(v) => out[k] = v, Err(e) => { err[k] = json!(e); if let Some(o) = old { out[k] = o[k].clone(); } } } }
    out["err"] = err;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn aws() {
        let j = r#"[{"date":"1772369485","arn":"arn:aws:health:me-central-1::event/X","status":"3","summary":"Region Availability","event_log":[{"message":"old","timestamp":1},{"message":"new","timestamp":9}],"impacted_services":{"a":{"current":"3"},"b":{"current":"0"}}},{"date":"5","arn":"arn:aws:health:us-east-1::x","status":"0","event_log":[{"timestamp":10}]}]"#;
        let b: Vec<u8> = [0xFE, 0xFF].into_iter().chain(j.encode_utf16().flat_map(|c| c.to_be_bytes())).collect();
        let v = parse_aws(&b, 20_000).unwrap();
        assert_eq!((&v[0]["r"][0], &v[0]["lv"], &v[0]["text"], &v[0]["n"], &v[0]["at"]), (&json!("me-central-1"), &json!("critical"), &json!("new"), &json!(1), &json!(1772369485000i64)));
        assert_eq!(v[1]["end"], 10_000);
        assert_eq!(arr(&parse_aws(&b, 10 * DAY).unwrap()).len(), 1, "恢復超過一週的不留");
        assert!(parse_aws(b"<html>", 0).is_err());
    }
    #[test]
    fn others() {
        let g = json!([{ "begin": "2026-10-20T06:00:00+00:00", "end": null, "status_impact": "SERVICE_OUTAGE", "external_desc": "x", "currently_affected_locations": [{ "id": "asia-east1" }], "affected_products": [1, 2] }, { "begin": "2026-01-01T00:00:00+00:00", "end": "2026-01-02T00:00:00+00:00" }]);
        let g = parse_gcp(&g, stamp("2026-10-20T07:00:00Z").unwrap()).unwrap();
        assert_eq!((arr(&g).len(), &g[0]["r"], &g[0]["lv"], &g[0]["n"]), (1, &json!(["asia-east1"]), &json!("critical"), &json!(2)));
        let head = "<rss><channel><title>Azure Status</title>";
        assert_eq!(parse_azure(&format!("{head}</channel></rss>")).unwrap(), json!([]));
        let a = parse_azure(&format!("{head}<item><title>Storage - Japan East</title><description>&lt;p&gt;A &amp;amp; B&lt;/p&gt;</description><pubDate>Fri, 25 Dec 2026 17:04:00 Z</pubDate></item></channel></rss>")).unwrap();
        assert_eq!((&a[0]["title"], &a[0]["text"], a[0]["at"].is_i64()), (&json!("Storage - Japan East"), &json!("A & B"), true));
        assert!(parse_azure("<html>").is_err());
        let o = parse_oci(&json!({ "regionHealthReports": [{ "regionCanonicalName": "ap-tokyo-1", "serviceHealthReports": [{ "serviceName": "Compute", "serviceStatus": "ServiceDisruption" }, { "serviceName": "DNS", "serviceStatus": "NormalPerformance" }] }, { "regionCanonicalName": "ap-osaka-1", "serviceHealthReports": [] }] })).unwrap();
        assert_eq!((arr(&o).len(), &o[0]["title"], &o[0]["lv"]), (1, &json!("Compute"), &json!("critical")));
        let c = parse_cf(&json!({ "components": [{ "name": "Taipei - (TPE)", "status": "partial_outage" }, { "name": "Data Loss Prevention (DLP)", "status": "major_outage" }, { "name": "Hong Kong - (HKG)", "status": "under_maintenance" }] })).unwrap();
        assert_eq!(c, json!({ "down": [], "part": ["TPE"], "fix": ["HKG"] }));
    }
    #[test]
    fn cloudflare_ip() { for (ip, want) in [("104.16.0.1", true), ("104.27.255.255", true), ("104.28.0.0", false), ("162.159.138.232", true), ("151.101.1.140", false), ("x", false)] { assert_eq!(is_cf(ip), want, "{ip}"); } }
    /// 路徑追蹤用的機房代號，在地圖上也要有
    #[test]
    fn same_regions() { let js = include_str!("../public/clouds.js"); for id in crate::cloud::ids() { assert!(id.starts_with("cn-") || js.contains(&format!("{id}=")), "{id}"); } }
}
