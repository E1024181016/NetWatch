use crate::re;
use crate::tables::{self as T, get};
use crate::util::{get_json, get_text, now, par};
use serde_json::{json, Map, Value};
use std::collections::HashMap;

pub const FAULT: &str = "https://moda.gov.tw/major-policies/subseacable/fault/1749";
pub const MAINTENANCE: &str = "https://moda.gov.tw/major-policies/subseacable/maintenance/1751";
const MAP: &str = "https://www.submarinecablemap.com/api/v3/";
const IODA: &str = "https://api.ioda.inetintel.cc.gatech.edu/v2/signals/raw/country/TW";
type Res = Result<Value, String>;
fn arr(v: &Value) -> &[Value] { v.as_array().map_or(&[], |a| a) }
fn st<'a>(v: &'a Value, k: &str) -> &'a str { v[k].as_str().unwrap_or("") }

fn text(h: &str) -> String {
    let s = re!(r"<[^>]+>").replace_all(h, "");
    let s = re!(r"(?i)&(#x?[\da-f]+|\w+);").replace_all(&s, |c: &regex::Captures| {
        let e = &c[1];
        let code = e.strip_prefix('#').and_then(|n| if let Some(x) = n.strip_prefix(['x', 'X']) { u32::from_str_radix(x, 16).ok() } else { n.parse().ok() }).and_then(char::from_u32);
        code.map(String::from).unwrap_or_else(|| match e { "nbsp" => " ", "amp" => "&", "lt" => "<", "gt" => ">", "quot" => "\"", _ => &c[0] }.to_string())
    });
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}
/// 展開 rowspan / colspan，回傳純文字二維陣列
pub fn parse_table(html: &str) -> Option<Vec<Vec<String>>> {
    let table = re!(r"(?is)<table.*?</table>").find(html)?.as_str();
    let mut grid: Vec<Vec<Option<String>>> = vec![];
    for (y, tr) in re!(r"(?is)<tr[^>]*>(.*?)</tr>").captures_iter(table).enumerate() {
        if grid.len() <= y { grid.resize(y + 1, vec![]); }
        let mut x = 0;
        for c in re!(r"(?is)<t[dh]([^>]*)>(.*?)</t[dh]>").captures_iter(&tr[1]) {
            while grid[y].get(x).is_some_and(Option::is_some) { x += 1; }
            let span = |r: &regex::Regex| r.captures(&c[1]).and_then(|m| m[1].parse::<usize>().ok()).unwrap_or(1).clamp(1, 50);
            let (rs, cs, t) = (span(re!(r#"(?i)rowspan="?(\d+)"#)), span(re!(r#"(?i)colspan="?(\d+)"#)), text(&c[2]));
            if grid.len() < y + rs { grid.resize(y + rs, vec![]); }
            for row in &mut grid[y..y + rs] { if row.len() < x + cs { row.resize(x + cs, None); } for v in &mut row[x..x + cs] { *v = Some(t.clone()); } }
            x += cs;
        }
    }
    Some(grid.into_iter().map(|r| r.into_iter().map(Option::unwrap_or_default).collect()).collect())
}
pub fn roc_date(s: &str) -> Option<String> {
    let m = re!(r"(\d{2,3})/(\d{1,2})/(\d{1,2})").captures(s)?;
    Some(format!("{}-{:0>2}-{:0>2}", m[1].parse::<i32>().ok()? + 1911, &m[2], &m[3]))
}
/// 官方名稱對應到地圖上的海纜；國內線在地圖上以 TPKM2 / TPKM3 的整體系統呈現
pub fn map_cable(name: &str) -> (Option<String>, bool, Option<&'static str>) {
    let code = re!(r"[（(]\s*([A-Za-z][A-Za-z0-9 /-]*?)\s*[)）]").captures(name).map(|c| c[1].to_string());
    let domestic = re!("[臺台]馬|[臺台]金|[臺台]澎|澎金|金馬").is_match(name);
    let id = if domestic {
        if name.contains("二號") { Some("taiwan-penghu-kinmen-matsu-no-2-tpkm2") } else if name.contains("三號") { Some("taiwan-penghu-kinmen-matsu-no-3-tpkm3") } else if name.contains("四號") { Some("taiwan-matsu-no-4") } else { None }
    } else { code.as_ref().and_then(|c| c.to_uppercase().split('/').find_map(|p| get(T::MAP_ID, &p.chars().filter(char::is_ascii_alphanumeric).collect::<String>()))) };
    (code, domestic, id)
}
pub fn parse_faults(html: &str) -> Res {
    let bad = || "障礙表格式已變更，無法解析".to_string();
    let grid = parse_table(html).filter(|g| g.first().is_some_and(|r| r.concat().contains("海纜名稱"))).ok_or_else(bad)?;
    let faults: Vec<Value> = grid[1..].iter().filter(|r| r.len() >= 6 && roc_date(&r[2]).is_some()).map(|r| {
        let (code, domestic, id) = map_cable(&r[1]);
        json!({ "name": re!(r"\s*[（(].*$").replace(&r[1], ""), "code": code, "domestic": domestic, "mapId": id, "since": roc_date(&r[2]), "detail": r[3], "alt": r[4],
            "eta": roc_date(&r[5]), "retiring": r[5].contains("除役"), "etaText": r[5], "kind": if r[3].contains("部分芯線") { "partial" } else if r[3].contains('斷') { "cut" } else { "other" } })
    }).collect();
    // 沒有列卻也沒寫「無」，視為格式變更，避免誤報「全部修復」
    if faults.is_empty() && !grid[1..].iter().any(|r| r.concat().contains('無')) { return Err(bad()); }
    let head = &html[..html.find("<table").unwrap_or(0)];
    Ok(json!({ "updated": re!("日期[:：][^<]*").find_iter(head).last().and_then(|m| roc_date(m.as_str())), "faults": faults }))
}
pub fn parse_maintenance(html: &str) -> Res {
    let grid = parse_table(html).filter(|g| g.first().is_some_and(|r| r.concat().contains("海纜名稱"))).ok_or("維修表格式已變更，無法解析")?;
    Ok(grid[1..].iter().filter(|r| r.len() >= 5 && r[1] != "無").map(|r| { let (code, domestic, id) = map_cable(&r[1]); json!({ "name": r[1], "code": code, "domestic": domestic, "mapId": id, "eta": r[2], "detail": r[3], "alt": r[4] }) }).collect())
}
fn key(f: &Value) -> String { format!("{}|{}|{}", st(f, "name"), st(f, "since"), st(f, "detail")) }
/// 回傳（新增、移除、改期與原日期）
pub fn diff_faults<'a>(prev: &'a [Value], next: &'a [Value]) -> (Vec<&'a Value>, Vec<&'a Value>, Vec<(&'a Value, &'a str)>) {
    let find = |l: &'a [Value], f: &Value| l.iter().find(|x| key(x) == key(f));
    (next.iter().filter(|f| find(prev, f).is_none()).collect(), prev.iter().filter(|f| find(next, f).is_none()).collect(),
        next.iter().filter_map(|f| { let was = st(find(prev, f)?, "etaText"); (was != st(f, "etaText")).then_some((f, was)) }).collect())
}
pub fn fetch_faults() -> Res { parse_faults(&get_text(FAULT, 30)?) }
pub fn fetch_maintenance() -> Res { parse_maintenance(&get_text(MAINTENANCE, 30)?) }

pub fn landing_regions<'a>(points: impl IntoIterator<Item = &'a str>) -> Vec<&'static str> {
    let hk = re!("^(tseung-kwan-o|tong-fuk|chung-hom-kok|cape-daguilar|deep-water-bay|lantau|siu-sai-wan)");
    let mut out = vec![];
    for p in points {
        let r = if p.ends_with("-japan") { "jp" } else if p.ends_with("-south-korea") { "kr" } else if p.ends_with("-singapore") { "sg" } else if p.ends_with("-united-states") { "us" } else if p.ends_with("-australia") { "au" } else if p.ends_with("-china") { if hk.is_match(p) { "hk" } else { "cn" } } else { continue };
        if !out.contains(&r) { out.push(r); }
    }
    out
}
/// 登陸站所屬區域；tw 只算本島，金門、馬祖、澎湖不能代表本島的對外線路
pub fn landing_region(l: &Value) -> Option<&'static str> {
    if st(l, "id").ends_with("-taiwan") { return (l["at"][0].as_f64()? >= 120.0 && l["at"][1].as_f64()? <= 25.5).then_some("tw"); }
    landing_regions([st(l, "id")]).first().copied()
}
/// 海纜資料的格式版本；與已存的不同時立即重新下載
pub const CABLES_V: u64 = 2;
pub fn fetch_cables() -> Res {
    let urls = ["cable/cable-geo.json", "landing-point/landing-point-geo.json", "country/taiwan.json"].map(|p| format!("{MAP}{p}"));
    let mut r = par(&urls, |u| get_json(u, 60)).into_iter().collect::<Result<Vec<_>, _>>()?;
    let (tw, land, geo) = (r.pop().unwrap(), r.pop().unwrap(), r.pop().unwrap());
    let info: HashMap<&str, &Value> = arr(&tw["cables"]).iter().map(|c| (st(c, "id"), c)).collect();
    if info.is_empty() || arr(&geo["features"]).is_empty() { return Err("格式已變更".into()); }
    let r3 = |v: &Value| json!((v.as_f64().unwrap_or(0.0) * 1000.0).round() / 1000.0);
    let pt = |p: &Value| json!([r3(&p[0]), r3(&p[1])]);
    let mut cables = Map::new();
    for f in arr(&geo["features"]) {
        let (id, g) = (st(&f["properties"], "id"), &f["geometry"]);
        let c = cables.entry(id).or_insert_with(|| json!({ "id": id, "name": f["properties"]["name"], "tw": info.contains_key(id), "lines": [] }));
        let one = [g["coordinates"].clone()];
        let lines = if g["type"] == "LineString" { &one[..] } else { arr(&g["coordinates"]) };
        c["lines"].as_array_mut().unwrap().extend(lines.iter().map(|l| Value::Array(arr(l).iter().map(pt).collect())));
    }
    let ids: Vec<&str> = info.keys().copied().collect();
    let len: HashMap<&str, Value> = ids.iter().copied().zip(par(&ids, |id| get_json(&format!("{MAP}cable/{id}.json"), 30).map_or(Value::Null, |j| j["length"].clone()))).collect();
    for (id, i) in &info { if let Some(c) = cables.get_mut(*id) {
        c["planned"] = i["is_planned"].clone(); c["rfs"] = i["rfs_year"].clone(); c["length"] = len[id].clone();
        c["regions"] = json!(landing_regions(arr(&i["landing_points"]).iter().filter_map(Value::as_str)));
    } }
    // 其他地方規劃中的海纜，供地球上推算路線時略過；查不到就當作已啟用
    let busy = ["united-states", "canada", "united-kingdom", "ireland", "france", "spain", "portugal", "italy", "greece", "denmark", "norway", "egypt", "saudi-arabia", "oman", "united-arab-emirates", "india", "sri-lanka", "singapore", "malaysia", "indonesia", "thailand", "vietnam", "philippines", "china", "japan", "south-korea", "guam", "australia", "new-zealand", "brazil", "south-africa"];
    for j in busy.chunks(8).flat_map(|b| par(b, |c| get_json(&format!("{MAP}country/{c}.json"), 30))).flatten() {
        for i in arr(&j["cables"]).iter().filter(|i| i["is_planned"] == true) { if let Some(c) = cables.get_mut(st(i, "id")) { c["planned"] = json!(true); } }
    }
    let pts: std::collections::HashSet<&str> = info.values().flat_map(|c| arr(&c["landing_points"])).filter_map(Value::as_str).collect();
    let landings: Vec<_> = arr(&land["features"]).iter().filter(|f| pts.contains(st(&f["properties"], "id"))).map(|f| json!({ "id": f["properties"]["id"], "name": f["properties"]["name"], "at": pt(&f["geometry"]["coordinates"]) })).collect();
    Ok(json!({ "v": CABLES_V, "cables": cables.into_iter().map(|x| x.1).collect::<Vec<_>>(), "landings": landings }))
}

/// 可選擇的國家代號，與資料來源的網址相同；由長到短排列，登陸站代號以國家代號結尾
fn countries() -> &'static [String] {
    static C: std::sync::LazyLock<Vec<String>> = std::sync::LazyLock::new(|| {
        let v: Value = serde_json::from_str(include_str!("../public/countries.json")).unwrap_or_default();
        let mut l: Vec<String> = arr(&v).iter().flat_map(|g| arr(&g[1])).filter_map(|c| Some(c[0].as_str()?.to_string())).collect();
        l.sort_by_key(|s| std::cmp::Reverse(s.len()));
        l
    });
    &C
}
pub fn is_country(s: &str) -> bool { countries().iter().any(|c| c == s) }
pub fn country_of(point: &str) -> Option<&'static str> { countries().iter().find(|c| point.strip_suffix(c.as_str()).is_some_and(|x| x.is_empty() || x.ends_with('-'))).map(String::as_str) }
/// 所有登陸站：代號對應〔名稱、經度、緯度〕
pub fn fetch_landings() -> Res {
    let j = get_json(&format!("{MAP}landing-point/landing-point-geo.json"), 60)?;
    let m: Map<String, Value> = arr(&j["features"]).iter().map(|f| (st(&f["properties"], "id").to_string(), json!([f["properties"]["name"], f["geometry"]["coordinates"][0], f["geometry"]["coordinates"][1]]))).collect();
    if m.is_empty() { Err("格式已變更".into()) } else { Ok(Value::Object(m)) }
}
/// 一個國家的海纜；to 為連到的其他國家，沒有時是國內海纜
pub fn parse_country(slug: &str, j: &Value, lands: &Value) -> Res {
    let list = j["cables"].as_array().ok_or("格式已變更")?;
    let mut seen = std::collections::BTreeSet::new();
    let cables: Vec<Value> = list.iter().map(|c| {
        let points: Vec<&str> = arr(&c["landing_points"]).iter().filter_map(Value::as_str).collect();
        let mut to = vec![];
        for p in &points { if let Some(x) = country_of(p) && x != slug && !to.contains(&x) { to.push(x); } }
        let at = json!(points);
        seen.extend(points);
        json!({ "id": c["id"], "name": c["name"], "planned": c["is_planned"], "rfs": c["rfs_year"], "to": to, "points": at })
    }).collect();
    let landings: Vec<Value> = seen.into_iter().filter_map(|p| { let l = lands.get(p)?; Some(json!({ "id": p, "in": country_of(p), "name": l[0], "at": [l[1], l[2]], "own": country_of(p) == Some(slug) })) }).collect();
    Ok(json!({ "country": slug, "cables": cables, "landings": landings }))
}
pub fn fetch_country(slug: &str, lands: &Value) -> Res {
    parse_country(slug, &get_json(&format!("{MAP}country/{slug}.json"), 30)?, lands)
}
/// 長度只在各海纜自己的頁面，分批查詢以免太密集
pub fn fill_lengths(v: &mut Value) {
    let ids: Vec<String> = arr(&v["cables"]).iter().map(|c| st(c, "id").to_string()).collect();
    let len: Vec<Value> = ids.chunks(8).flat_map(|b| par(b, |id| get_json(&format!("{MAP}cable/{id}.json"), 15).map_or(Value::Null, |j| j["length"].clone()))).collect();
    for (c, l) in v["cables"].as_array_mut().into_iter().flatten().zip(len) { c["length"] = l; }
    v["full"] = json!(true);
}

pub fn fetch_ioda() -> Res { let t = now() / 1000; parse_ioda(&get_json(&format!("{IODA}?from={}&until={t}", t - 86400), 30)?) }
pub fn parse_ioda(j: &Value) -> Res {
    let groups = j["data"].as_array().ok_or("格式已變更")?;
    Ok(groups.iter().flat_map(arr).filter_map(|s| {
        let name = match st(s, "datasource") { "bgp" => "全球可見的 BGP 路由", "ping-slash24" => "可回應 ping 的 /24 網段", _ => return None };
        let vals: Vec<(i64, f64)> = arr(&s["values"]).iter().enumerate().filter_map(|(i, v)| Some((s["from"].as_i64()? + i as i64 * s["step"].as_i64()?, v.as_f64()?))).collect();
        let (mid, last) = (crate::util::median(vals.iter().map(|v| Some(v.1))), vals.last());
        let ratio = last.zip(mid).filter(|(_, m)| *m != 0.0).map(|(l, m)| l.1 / m);
        Some(json!({ "id": s["datasource"], "name": name, "value": last.map(|l| l.1), "at": last.map(|l| l.0 * 1000), "median": mid, "ratio": ratio, "state": match ratio { None => "learning", Some(r) if r < 0.8 => "down", Some(r) if r < 0.95 => "degraded", _ => "ok" } }))
    }).collect())
}

// ---------- 全球斷網 ----------
const IODA_API: &str = "https://api.ioda.inetintel.cc.gatech.edu/v2/";
/// 低於近 7 天中位數的這個比例才算中斷
const DROP: f64 = 0.8;
const WEEK: i64 = 7 * 86400;
/// 警示中曾明顯下降的國家。IODA 的「進行中事件」常是早已恢復的小幅波動，因此只當作線索，再以實際數值確認
fn suspects(alerts: &Value) -> Vec<String> {
    let mut v: Vec<String> = arr(&alerts["data"]).iter().filter(|a| matches!(st(a, "datasource"), "bgp" | "ping-slash24") && st(a, "level") != "normal")
        .filter(|a| a["value"].as_f64().zip(a["historyValue"].as_f64()).is_some_and(|(v, h)| h > 0.0 && v / h <= DROP)).map(|a| st(&a["entity"], "code").to_string()).filter(|c| c.len() == 2).collect();
    v.sort();
    v.dedup();
    v
}
/// 每個國家取一段：仍在中斷的優先，其次是最近結束的。時間為毫秒，until 為 null 表示仍在中斷
pub fn parse_outages(raws: &[Value]) -> Vec<Value> {
    let mut best: HashMap<String, (bool, i64, Value)> = HashMap::new();
    for s in raws.iter().flat_map(|r| arr(&r["data"])).flat_map(arr) {
        let (cc, src) = (st(s, "entityCode"), st(s, "datasource"));
        let (Some(from), Some(step)) = (s["from"].as_i64(), s["step"].as_i64()) else { continue };
        let vals: Vec<(i64, f64)> = arr(&s["values"]).iter().enumerate().filter_map(|(i, v)| Some((from + i as i64 * step, v.as_f64()?))).collect();
        let Some(mid) = crate::util::median(vals.iter().map(|v| Some(v.1))) else { continue };
        // 數量太少的國家，些微變動就會是很大的比例
        if mid < if src == "bgp" { 10.0 } else { 30.0 } { continue; }
        let mut runs: Vec<(i64, Option<i64>, f64, f64, usize)> = vec![];
        let mut open = false;
        for (t, v) in &vals {
            let r = v / mid;
            match (r < DROP, open) {
                (true, true) => if let Some(x) = runs.last_mut() { x.2 = x.2.min(r); x.3 = r; x.4 += 1; },
                (true, false) => { runs.push((*t, None, r, r, 1)); open = true; }
                (false, true) => { if let Some(x) = runs.last_mut() { x.1 = Some(*t); } open = false; }
                _ => {}
            }
        }
        // 只有一個時間點且幅度不大，多半是量測誤差
        let Some((a, b, low, last, _)) = runs.into_iter().rfind(|r| r.4 > 1 || r.2 < 0.5) else { continue };
        let rank = (b.is_none(), b.unwrap_or(i64::MAX - (low * 1000.0) as i64));
        if best.get(cc).is_none_or(|x| (x.0, x.1) < rank) {
            best.insert(cc.into(), (rank.0, rank.1, json!({ "cc": cc, "source": if src == "bgp" { "bgp" } else { "ping" }, "since": a * 1000, "until": b.map(|b| b * 1000), "low": low, "now": last })));
        }
    }
    let mut v: Vec<_> = best.into_values().collect();
    v.sort_by_key(|x| std::cmp::Reverse((x.0, x.1)));
    v.into_iter().map(|x| x.2).collect()
}
/// old 為上次的結果與時間（毫秒）；只需補查之後的警示，並重新確認先前列出的國家
pub fn fetch_outages(old: Option<(&Value, i64)>) -> Res {
    let t = now() / 1000;
    let back = old.map_or(WEEK, |o| (t - o.1 / 1000 + 86400).clamp(86400, WEEK));
    let mut codes = suspects(&get_json(&format!("{IODA_API}outages/alerts?from={}&until={t}&entityType=country&limit=4000", t - back), 40).and_then(|j| if j["data"].is_array() { Ok(j) } else { Err("格式已變更".into()) })?);
    codes.extend(old.iter().flat_map(|o| arr(&o.0["list"])).map(|x| st(x, "cc").to_string()));
    codes.sort();
    codes.dedup();
    if codes.is_empty() { return Ok(json!({ "list": [] })); }
    let ask: Vec<String> = codes.chunks(25).flat_map(|c| ["bgp", "ping-slash24"].map(|d| format!("{IODA_API}signals/raw/country/{}?from={}&until={t}&datasource={d}&maxPoints=400", c.join(","), t - WEEK))).collect();
    let raws = par(&ask, |u| get_json(u, 40)).into_iter().collect::<Result<Vec<_>, _>>()?;
    Ok(json!({ "list": parse_outages(&raws) }))
}

// ---------- 衛星軌道 ----------
const SAT_COLS: [&str; 8] = ["EPOCH", "MEAN_MOTION", "ECCENTRICITY", "INCLINATION", "RA_OF_ASC_NODE", "ARG_OF_PERICENTER", "MEAN_ANOMALY", "BSTAR"];
/// 台灣的衛星以目錄編號辨認，名稱與說明在 public/twsats.js
pub const TW_SATS: [&str; 29] = ["42920", "44343", "44349", "44350", "44351", "44353", "44358", "58017", "60530", "60535", "62619", "62684", "64589", "66666", "66679", "66741", "66766", "66770", "68433", "68456", "68474", "68481", "68980", "68990", "69000", "69880", "69916", "101134", "101135"];
/// 從全部現役衛星挑出要顯示的，分成四類，只留推算位置需要的欄位
pub fn parse_sats(csv: &str) -> Res {
    let bad = || String::from("格式已變更");
    let mut rows = csv.lines();
    let head: Vec<&str> = rows.next().ok_or_else(bad)?.trim().split(',').collect();
    if head.first() != Some(&"OBJECT_NAME") { return Err(bad()); }
    let col = |c: &str| head.iter().position(|h| *h == c).ok_or_else(bad);
    let at: Vec<usize> = SAT_COLS.iter().map(|c| col(c)).collect::<Result<_, _>>()?;
    let (id, n, e) = (col("NORAD_CAT_ID")?, col("MEAN_MOTION")?, col("ECCENTRICITY")?);
    let mut out: [String; 4] = Default::default();
    for r in rows {
        let f: Vec<&str> = r.trim().split(',').collect();
        if f.len() != head.len() { continue; }
        let name = f[0].trim_matches('"');
        let v = |i: usize| f[i].parse::<f64>().unwrap_or(0.0);
        let (k, name) = if TW_SATS.contains(&f[id]) { (3, f[id]) } else if name.starts_with("STARLINK") { (0, name) } else if name.starts_with("ONEWEB") { (1, name) } else if (0.97..1.03).contains(&v(n)) && v(e) < 0.1 { (2, name) } else { continue };
        out[k].push_str(name);
        for &i in &at { out[k].push(','); out[k].push_str(f[i]); }
        out[k].push('\n');
    }
    if out[..3].iter().any(|x| x.is_empty()) { return Err(bad()); }
    let [a, b, c, d] = out;
    Ok(json!({ "starlink": a, "oneweb": b, "geo": c, "tw": d }))
}
/// CelesTrak 要求只抓需要的、每次更新只抓一次，遇到錯誤就停止，不可反覆重試
pub fn fetch_sats() -> Res { parse_sats(&get_text("https://celestrak.org/NORAD/elements/gp.php?GROUP=active&FORMAT=csv", 120)?) }

// ---------- 由「距某地約 N 公里」推估障礙位置 ----------
pub fn km(a: [f64; 2], b: [f64; 2]) -> f64 {
    let r = std::f64::consts::PI / 180.0;
    let s = ((b[1] - a[1]) * r / 2.0).sin().powi(2) + (a[1] * r).cos() * (b[1] * r).cos() * ((b[0] - a[0]) * r / 2.0).sin().powi(2);
    12742.0 * s.sqrt().min(1.0).asin()
}
/// 國內海纜在地圖上是整個系統，需排除往其他離島的分段
pub fn segment_filter(name: &str) -> fn([f64; 2]) -> bool {
    if re!("[臺台]馬").is_match(name) { |p| p[1] >= 25.2 } else if re!("[臺台]金|[臺台]澎|澎金").is_match(name) { |p| p[1] < 25.2 } else { |_| true }
}
pub fn locate_fault(detail: &str, lines: &Value, accept: fn([f64; 2]) -> bool) -> Option<[f64; 2]> {
    let m = re!(r"距\s*(.+?)約?\s*([\d.]+)\s*公里").captures(detail)?;
    let from = T::LANDMARKS.iter().find(|(k, _)| m[1].contains(k))?.1;
    let dist: f64 = m[2].parse().ok()?;
    let p = |v: &Value| Some([v[0].as_f64()?, v[1].as_f64()?]);
    let mut best: Option<(f64, [f64; 2])> = None;
    for l in arr(lines) { for w in arr(l).windows(2) {
        let (Some(a), Some(b)) = (p(&w[0]), p(&w[1])) else { continue };
        let n = (km(a, b) / 2.0).ceil().clamp(1.0, 400.0) as usize;
        for k in 0..=n {
            let q = [0, 1].map(|d| a[d] + (b[d] - a[d]) * k as f64 / n as f64);
            let err = (km(from, q) - dist).abs();
            if accept(q) && best.is_none_or(|x| err < x.0) { best = Some((err, q)); }
        }
    } }
    best.filter(|b| b.0 < 40.0).map(|b| b.1.map(|n| (n * 100.0).round() / 100.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    const HTML: &str = include_str!("../test/fault.html");
    #[test]
    fn official_faults() {
        let j = parse_faults(HTML).unwrap();
        let f = arr(&j["faults"]);
        assert_eq!((st(&j, "updated"), f.len()), ("2026-12-24", 9));
        assert_eq!(f[..3].iter().map(|f| [st(f, "code"), st(f, "since"), st(f, "kind")]).collect::<Vec<_>>(), [["TDM2", "2025-10-07", "partial"], ["TDM2", "2026-07-26", "partial"], ["TDM2", "2026-10-06", "cut"]]);
        let by = |c: &str| f.iter().find(|f| st(f, "code") == c).unwrap();
        assert_eq!((st(by("SJC2"), "eta"), st(by("SJC2"), "name")), ("2026-12-30", "東南亞日本二號"));
        assert_eq!(by("APCN-2")["retiring"], true);
        assert_eq!(st(by("TM3"), "mapId"), "taiwan-penghu-kinmen-matsu-no-3-tpkm3");
        assert!(by("TK2")["domestic"] == true && by("TPE")["domestic"] == false);
        // 格式變更時報錯，不會誤判為全部修復
        assert!(parse_faults("<html>維護中</html>").is_err());
        assert!(parse_faults(&re!(r"\d{3}/\d+/\d+").replace_all(HTML, "?")).is_err());
        assert_eq!(parse_maintenance(include_str!("../test/maintenance.html")).unwrap(), json!([]));
    }
    #[test]
    fn diff() {
        let f = |n: &str, e: &str| json!({ "name": n, "since": "1", "detail": "x", "etaText": e });
        let (p, n) = ([f("A", "1"), f("B", "1")], [f("A", "2"), f("C", "1")]);
        let (a, r, c) = diff_faults(&p, &n);
        assert_eq!((st(a[0], "name"), st(r[0], "name"), c[0].1), ("C", "B", "1"));
    }
    #[test]
    fn position() {
        let at = locate_fault("距淡水沙崙約58公里處斷纜", &json!([[[121.41, 25.18], [121.41, 27]]]), |_| true).unwrap();
        assert!((at[1] - 25.7).abs() < 0.03);
        let two = json!([[[121.41, 25.18], [118.4, 24.4]], [[121.41, 25.18], [120.49, 26.37]]]);
        assert!(locate_fault("距淡水沙崙約150公里處", &two, segment_filter("臺馬二號海纜")).unwrap()[1] > 25.8);
        assert_eq!(locate_fault("距某地約5公里處", &json!([[[0, 0], [1, 1]]]), |_| true), None);
    }
    #[test]
    fn sats() {
        let h = "OBJECT_NAME,OBJECT_ID,EPOCH,MEAN_MOTION,ECCENTRICITY,INCLINATION,RA_OF_ASC_NODE,ARG_OF_PERICENTER,MEAN_ANOMALY,EPHEMERIS_TYPE,CLASSIFICATION_TYPE,NORAD_CAT_ID,ELEMENT_SET_NO,REV_AT_EPOCH,BSTAR,MEAN_MOTION_DOT,MEAN_MOTION_DDOT\r\n";
        let r = "STARLINK-1008,2019-074B,2026-12-25T05:26:41.610336,15.74209090,.00039973,53.1421,215.1578,114.2537,245.8900,0,U,44714,999,39410,.98132793E-3,.145772E-2,0\r\n";
        let s = |name: &str, n: &str, id: &str| r.replace("STARLINK-1008", name).replace("15.74209090", n).replace("44714", id);
        let v = parse_sats(&format!("{h}{r}壞掉的一行\r\n{}{}{}{}", s("ONEWEB-0012", "13.1", "44057"), s("HIMAWARI-9", "1.0027", "41836"), s("FORMOSAT-5", "14.5", "42920"), s("ISS (ZARYA)", "15.5", "25544"))).unwrap();
        assert_eq!(v["starlink"], "STARLINK-1008,2026-12-25T05:26:41.610336,15.74209090,.00039973,53.1421,215.1578,114.2537,245.8900,.98132793E-3\n");
        assert_eq!(["oneweb", "geo", "tw"].map(|k| st(&v, k).split(',').next().unwrap().to_string()), ["ONEWEB-0012", "HIMAWARI-9", "42920"], "台灣的衛星以編號表示，其他低軌衛星不收");
        let js = include_str!("../public/twsats.js");
        assert_eq!(js.lines().filter(|l| l.matches('|').count() == 4 && !l.starts_with("export")).count(), TW_SATS.len());
        assert!(TW_SATS.iter().all(|x| js.contains(&format!("{x}|"))), "兩邊的名單要一致");
        assert!(parse_sats("GP data has not updated since your last download").is_err());
        assert!(parse_sats(h).is_err());
    }
    #[test]
    fn outages() {
        let a = |s: &str, l: &str, v: i64, cc: &str| json!({ "datasource": s, "level": l, "value": v, "historyValue": 100, "entity": { "code": cc } });
        assert_eq!(suspects(&json!({ "data": [a("bgp", "critical", 40, "SY"), a("bgp", "normal", 40, "US"), a("merit-nt", "critical", 1, "DE"), a("ping-slash24", "warning", 95, "FR"), a("bgp", "critical", 10, "SY")] })), ["SY"]);
        let s = |cc: &str, d: &str, k: i64, low: &[i64], tail: bool| { let mut v = vec![k; 20]; for (i, x) in low.iter().enumerate() { let n = if tail { 20 - low.len() + i } else { 5 + i }; v[n] = k * x / 100; } json!([{ "entityCode": cc, "datasource": d, "from": 0, "step": 1800, "values": v }]) };
        let r = parse_outages(&[json!({ "data": [s("IQ", "bgp", 200, &[10, 20], false), s("SY", "bgp", 100, &[30, 5, 40], true), s("LS", "ping-slash24", 20, &[1, 1], true), s("ME", "ping-slash24", 300, &[70], false), s("NR", "bgp", 100, &[90, 90], true)] }), json!({ "data": [s("IQ", "ping-slash24", 100, &[50, 50], true)] })]);
        assert_eq!(r.iter().map(|x| (st(x, "cc"), st(x, "source"), x["until"].is_null())).collect::<Vec<_>>(), [("SY", "bgp", true), ("IQ", "ping", true)]);
        assert_eq!((r[0]["since"].as_i64(), r[0]["low"].as_f64(), r[0]["now"].as_f64()), (Some(17 * 1_800_000), Some(0.05), Some(0.4)));
        let r = parse_outages(&[json!({ "data": [s("IQ", "bgp", 200, &[10, 20], false)] })]);
        assert_eq!(r[0]["until"], 7 * 1_800_000);
    }
    #[test]
    fn ioda() {
        let x = &parse_ioda(&json!({"data": [[{"datasource": "bgp", "from": 0, "step": 300, "values": [100, 100, 100, 70, null]}]]})).unwrap()[0];
        assert_eq!((x["value"].as_f64(), x["at"].as_i64(), st(x, "state")), (Some(70.), Some(900000), "down"));
    }
    #[test]
    fn country() {
        assert_eq!([country_of("lake-ci-taiwan"), country_of("magens-bay-virgin-islands-virgin-islands-u-s-"), country_of("bissau-guinea-bissau"), country_of("x-equatorial-guinea"), country_of("nowhere")],
            [Some("taiwan"), Some("virgin-islands-u-s-"), Some("guinea-bissau"), Some("equatorial-guinea"), None]);
        assert!(is_country("japan") && !is_country("../japan") && !is_country(""));
        let lands = json!({ "a-japan": ["A, Japan", 140.0, 35.0], "b-guam": ["B, Guam", 144.0, 13.0] });
        let v = parse_country("japan", &json!({ "cables": [{ "id": "x", "name": "X", "is_planned": false, "rfs_year": 2020, "landing_points": ["a-japan", "b-guam", "c-guam"] }, { "id": "y", "name": "Y", "landing_points": ["a-japan"] }] }), &lands).unwrap();
        assert_eq!((&v["cables"][0]["to"], &v["cables"][1]["to"]), (&json!(["guam"]), &json!([])));
        assert_eq!(v["landings"], json!([{ "id": "a-japan", "in": "japan", "name": "A, Japan", "at": [140.0, 35.0], "own": true }, { "id": "b-guam", "in": "guam", "name": "B, Guam", "at": [144.0, 13.0], "own": false }]));
        assert_eq!(v["cables"][1]["points"], json!(["a-japan"]));
        assert!(parse_country("japan", &json!({}), &lands).is_err());
    }
    #[test]
    fn landings() {
        let r = |id: &str, x: f64, y: f64| landing_region(&json!({ "id": id, "at": [x, y] }));
        assert_eq!([r("toucheng-taiwan", 121.8, 24.9), r("lake-ci-taiwan", 118.3, 24.5), r("dongyin-taiwan", 120.5, 26.4), r("chikura-japan", 140., 35.)], [Some("tw"), None, None, Some("jp")]);
    }
}
