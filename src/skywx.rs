//! 太空天氣（NOAA SWPC）與颱風路徑（GDACS，原始資料為 JTWC）
use crate::engine::{arr, st};
use crate::util::{get_json, now, par, DAY};
use chrono::{Datelike, NaiveDate, NaiveDateTime};
use serde_json::{json, Value};

type Res = Result<Value, String>;
const NOAA: &str = "https://services.swpc.noaa.gov/";
const GDACS: &str = "https://www.gdacs.org/gdacsapi/api/";
fn stamp(s: &str) -> Option<i64> { NaiveDateTime::parse_from_str(s.trim_end_matches('Z'), "%Y-%m-%dT%H:%M:%S").ok().map(|t| t.and_utc().timestamp_millis()) }
fn num(v: &Value) -> Option<f64> { v.as_f64().or_else(|| v.as_str()?.parse().ok()) }

/// scales 的 0 為目前，1 到 3 為今天起三天的預報；kp 含過去與預報
pub fn parse_space(scales: &Value, kp: &Value, flare: &Value, t: i64) -> Res {
    let bad = || String::from("格式已變更");
    let lv = |d: &Value, k: &str| num(&d[k]["Scale"]);
    let cur = &scales["0"];
    let now = [lv(cur, "R"), lv(cur, "S"), lv(cur, "G")];
    if now.iter().all(|x| x.is_none()) { return Err(bad()); }
    let days: Vec<Value> = ["1", "2", "3"].iter().map(|k| &scales[*k]).filter(|d| d.is_object())
        .map(|d| json!({ "date": d["DateStamp"], "g": lv(d, "G"), "r": num(&d["R"]["MinorProb"]), "r3": num(&d["R"]["MajorProb"]), "s": num(&d["S"]["Prob"]) })).collect();
    let kp: Vec<Value> = arr(kp).iter().filter_map(|x| { let at = stamp(st(x, "time_tag"))?; (at > t - 3 * DAY).then_some(json!([at, num(&x["kp"])?, st(x, "observed") == "observed"])) }).collect();
    if kp.is_empty() { return Err(bad()); }
    let f = &flare[0];
    Ok(json!({ "r": now[0], "s": now[1], "g": now[2], "days": days, "kp": kp, "flare": { "now": f["current_class"], "max": f["max_class"], "at": stamp(st(f, "max_time")) } }))
}
pub fn fetch_space() -> Res {
    let mut g = par(&["products/noaa-scales.json", "products/noaa-planetary-k-index-forecast.json", "json/goes/primary/xray-flares-latest.json"], |p| get_json(&format!("{NOAA}{p}"), 30)).into_iter();
    let (a, b, c) = (g.next().unwrap_or(Err(String::new()))?, g.next().unwrap_or(Err(String::new()))?, g.next().and_then(|x| x.ok()).unwrap_or_default()); // 閃焰只是補充，缺少時仍顯示其他資料
    parse_space(&a, &b, &c, now())
}
/// 極光機率：緯度 40 度以上，每 2 度經度、1 度緯度一格，以一個字元表示 0 到 90
pub fn parse_aurora(d: &Value) -> Res {
    let mut grid = vec![0u8; 180 * 102];
    for c in arr(&d["coordinates"]) {
        let (Some(lo), Some(la), Some(v)) = (c[0].as_i64(), c[1].as_i64(), c[2].as_f64()) else { continue };
        let row = if (40..=90).contains(&la) { la - 40 } else if (-90..=-40).contains(&la) { la + 90 + 51 } else { continue };
        let k = (row * 180 + lo.rem_euclid(360) / 2) as usize;
        grid[k] = grid[k].max(v.clamp(0.0, 90.0) as u8);
    }
    if arr(&d["coordinates"]).len() < 1000 { return Err("格式已變更".into()); }
    Ok(json!({ "at": stamp(st(d, "Forecast Time")), "grid": grid.iter().map(|v| (v + 35) as char).collect::<String>() }))
}
pub fn fetch_aurora() -> Res { parse_aurora(&get_json(&format!("{NOAA}json/ovation_aurora_latest.json"), 60)?) }

/// 只留西北太平洋（含南海）
pub fn parse_storms(d: &Value) -> Result<Vec<Value>, String> {
    if !d["features"].is_array() { return Err("格式已變更".into()); }
    Ok(arr(&d["features"]).iter().filter_map(|f| {
        let (p, c) = (&f["properties"], &f["geometry"]["coordinates"]);
        let (lo, la) = (c[0].as_f64()?, c[1].as_f64()?);
        if !(98.0..=180.0).contains(&lo) || la <= 0.0 { return None; }
        let name = st(p, "eventname").split('-').collect::<Vec<_>>();
        let name = if name.len() > 1 { name[..name.len() - 1].join("-") } else { name.join("-") };
        Some(json!({ "id": p["eventid"].as_i64()?, "name": name, "on": st(p, "iscurrent") == "true", "from": stamp(st(p, "fromdate"))?, "to": stamp(st(p, "todate"))?, "wind": p["severitydata"]["severity"].as_f64().map(|x| x.round()), "at": [lo, la] }))
    }).collect())
}
/// 路徑、風圈與預測範圍。to 為最後一次觀測，之後的都是預測
pub fn parse_track(d: &Value) -> Res {
    let fs = arr(&d["features"]);
    let class = |f: &Value| st(&f["properties"], "Class").to_string();
    let to = fs.iter().find_map(|f| stamp(st(&f["properties"], "todate"))).ok_or("格式已變更")?;
    let last = chrono::DateTime::from_timestamp_millis(to).ok_or("格式已變更")?;
    let r1 = |x: f64| (x * 10.0).round() / 10.0;
    let xy = |v: &Value| Some([r1(v[0].as_f64()?), r1(v[1].as_f64()?)]);
    // 每一段的強度標在線段上，以兩端座標對應
    let lines: Vec<([f64; 2], [f64; 2], &str)> = fs.iter().filter(|f| class(f).starts_with("Line_")).filter_map(|f| { let c = arr(&f["geometry"]["coordinates"]); Some((xy(c.first()?)?, xy(c.last()?)?, st(&f["properties"], "polygonlabel"))) }).collect();
    let mut pts: Vec<(i64, [f64; 2])> = fs.iter().filter(|f| class(f).starts_with("Point_Polygon_Point_")).filter_map(|f| {
        let b: Vec<f64> = arr(&f["bbox"]).iter().filter_map(|x| x.as_f64()).collect();
        let l = st(&f["properties"], "polygonlabel"); // 例如「18/08 12:00 UTC」，沒有年份
        let n: Vec<u32> = l.split(|c: char| !c.is_ascii_digit()).filter(|x| !x.is_empty()).filter_map(|x| x.parse().ok()).collect();
        if b.len() != 4 || n.len() < 4 { return None; }
        let y = last.year() + match n[1] as i32 - last.month() as i32 { m if m > 6 => -1, m if m < -6 => 1, _ => 0 };
        let t = NaiveDate::from_ymd_opt(y, n[1], n[0])?.and_hms_opt(n[2], n[3], 0)?.and_utc().timestamp_millis();
        Some((t, [r1((b[0] + b[2]) / 2.0), r1((b[1] + b[3]) / 2.0)]))
    }).collect();
    pts.sort_by_key(|p| p.0);
    pts.dedup_by_key(|p| p.0);
    if pts.is_empty() { return Err("沒有路徑資料".into()); }
    let mut kind = "";
    let mut points: Vec<Value> = vec![];
    for i in 0..pts.len() {
        let (a, b) = if i == 0 { (pts[0].1, pts.get(1).map_or(pts[0].1, |p| p.1)) } else { (pts[i - 1].1, pts[i].1) };
        if let Some(l) = lines.iter().find(|l| (l.0, l.1) == (a, b) || (l.1, l.0) == (a, b)) { kind = l.2; }
        points.push(json!([pts[i].0, pts[i].1[0], pts[i].1[1], kind, (pts[i].0 > to) as u8]));
    }
    // 風圈有數百點，畫面上不需要這麼細
    let ring = |f: &Value| { let c = arr(&f["geometry"]["coordinates"][0]); let k = c.len() / 160 + 1; c.iter().step_by(k).filter_map(xy).collect::<Vec<_>>() };
    let winds: Vec<Value> = fs.iter().filter(|f| class(f).starts_with("Poly_") && f["geometry"]["type"] == "Polygon").filter_map(|f| { let v: u32 = st(&f["properties"], "polygonlabel").strip_suffix(" km/h")?.parse().ok()?; Some(json!([v, ring(f)])) }).collect();
    let cone: Vec<_> = fs.iter().filter(|f| class(f) == "Poly_Cones").map(ring).collect();
    Ok(json!({ "to": to, "points": points, "winds": winds, "cone": cone }))
}
pub fn fetch_track(id: i64) -> Res { parse_track(&get_json(&format!("{GDACS}polygons/getgeometry?eventtype=TC&eventid={id}"), 60)?) }
/// 平常只查最近 10 天，每天補一次整年的清單；進行中的才抓路徑
pub fn fetch_storms(old: Option<&Value>) -> Res {
    let t = now();
    let full = old.and_then(|o| o["full"].as_i64()).filter(|f| t - f < DAY);
    let day = |ms: i64| chrono::DateTime::from_timestamp_millis(ms).map(|d| d.format("%Y-%m-%d").to_string()).unwrap_or_default();
    let from = t - if full.is_some() { 10 * DAY } else { 365 * DAY };
    let mut list = parse_storms(&get_json(&format!("{GDACS}events/geteventlist/SEARCH?eventlist=TC&fromdate={}&todate={}&alertlevel=Green;Orange;Red", day(from), day(t + DAY)), 60)?)?;
    if full.is_some() { for o in old.iter().flat_map(|o| arr(&o["list"])) { if !list.iter().any(|x| x["id"] == o["id"]) { let mut o = o.clone(); o["on"] = json!(false); list.push(o); } } }
    list.sort_by_key(|x| -x["from"].as_i64().unwrap_or(0));
    let mut tracks = serde_json::Map::new();
    for s in list.iter().filter(|s| s["on"] == true).take(5) {
        let Some(id) = s["id"].as_i64() else { continue };
        match fetch_track(id) { Ok(v) => { tracks.insert(id.to_string(), v); } Err(e) => { if let Some(o) = old.map(|o| &o["tracks"][id.to_string()]).filter(|o| o.is_object()) { tracks.insert(id.to_string(), o.clone()); } else { crate::log!("颱風 {id} 的路徑無法取得：{e}"); } } }
    }
    Ok(json!({ "full": full.unwrap_or(t), "list": list, "tracks": tracks }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn space() {
        let s = json!({ "0": { "R": { "Scale": "1" }, "S": { "Scale": "0" }, "G": { "Scale": "3" } }, "1": { "DateStamp": "2026-12-25", "R": { "Scale": null, "MinorProb": "5", "MajorProb": "1" }, "S": { "Prob": "1" }, "G": { "Scale": "2" } } });
        let k = json!([{ "time_tag": "2026-12-18T00:00:00", "kp": 1.0, "observed": "observed" }, { "time_tag": "2026-12-25T00:00:00", "kp": 5.33, "observed": "observed" }, { "time_tag": "2026-12-26T00:00:00", "kp": 4, "observed": "predicted" }]);
        let r = parse_space(&s, &k, &json!([{ "current_class": "B4.4", "max_class": "M1.2", "max_time": "2026-12-25T16:17:00Z" }]), stamp("2026-12-25T12:00:00").unwrap()).unwrap();
        assert_eq!((&r["r"], &r["g"], &r["days"][0]["g"], &r["days"][0]["r"]), (&json!(1.0), &json!(3.0), &json!(2.0), &json!(5.0)));
        assert_eq!(arr(&r["kp"]).len(), 2);
        assert_eq!(r["kp"][1][2], false);
        assert!(parse_space(&json!({}), &k, &Value::Null, 0).is_err());
    }
    #[test]
    fn aurora() {
        let mut c: Vec<Value> = (0..360).flat_map(|lo| (-90..=90).map(move |la| json!([lo, la, 0]))).collect();
        c.push(json!([11, 65, 40]));
        c.push(json!([359, -70, 99]));
        let g = parse_aurora(&json!({ "Forecast Time": "2026-12-25T17:13:00Z", "coordinates": c })).unwrap();
        let g = g["grid"].as_str().unwrap().as_bytes();
        assert_eq!((g.len(), g[25 * 180 + 5], g[(20 + 51) * 180 + 179], g[0]), (18360, 75, 125, 35));
    }
    #[test]
    fn storms() {
        let f = |id: i64, name: &str, at: [f64; 2], on: &str| json!({ "geometry": { "coordinates": at }, "properties": { "eventid": id, "eventname": name, "iscurrent": on, "fromdate": "2026-08-18T12:00:00", "todate": "2026-09-03T00:00:00", "severitydata": { "severity": 212.9 } } });
        let l = parse_storms(&json!({ "features": [f(1, "SAUDEL-26", [117.4, 23.8], "false"), f(2, "BANG-LANG-26", [165.0, 34.0], "true"), f(3, "ZITA-26", [-148.0, -15.0], "true"), f(4, "XAVIER-26", [169.0, -11.0], "false")] })).unwrap();
        assert_eq!(l.iter().map(|x| (st(x, "name"), x["on"] == true)).collect::<Vec<_>>(), [("SAUDEL", false), ("BANG-LANG", true)]);
        let p = |k: usize, l: &str, x: f64, y: f64| json!({ "bbox": [x - 0.03, y - 0.03, x + 0.03, y + 0.03], "geometry": { "type": "Polygon" }, "properties": { "Class": format!("Point_Polygon_Point_{k}"), "polygonlabel": l, "todate": "2027-01-01T00:00:00" } });
        let line = |a: [f64; 2], b: [f64; 2], l: &str| json!({ "geometry": { "type": "LineString", "coordinates": [b, a] }, "properties": { "Class": "Line_Line_0", "polygonlabel": l } });
        let t = parse_track(&json!({ "features": [p(0, "31/12 12:00 UTC", 130.0, 20.0), p(2, "01/01 12:00 UTC", 126.0, 22.0), p(1, "01/01 00:00 UTC", 128.0, 21.0), line([130.0, 20.0], [128.0, 21.0], "TS"), line([128.0, 21.0], [126.0, 22.0], "HU"),
            { "geometry": { "type": "Polygon", "coordinates": [[[1.04, 2.0], [3.0, 4.0]]] }, "properties": { "Class": "Poly_Green", "polygonlabel": "60 km/h" } }, { "geometry": { "type": "Polygon", "coordinates": [[[1.0, 2.0]]] }, "properties": { "Class": "Poly_Green", "polygonlabel": "01/01 00:00" } }] })).unwrap();
        assert_eq!(t["points"][0], json!([stamp("2026-12-31T12:00:00").unwrap(), 130.0, 20.0, "TS", 0]), "跨年時往前推一年");
        assert_eq!(t["points"][2], json!([stamp("2027-01-01T12:00:00").unwrap(), 126.0, 22.0, "HU", 1]), "最後觀測之後為預測");
        assert_eq!(t["winds"], json!([[60, [[1.0, 2.0], [3.0, 4.0]]]]));
        assert!(parse_track(&json!({ "features": [] })).is_err());
    }
}
