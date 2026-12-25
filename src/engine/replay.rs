//! 事件回放：用已保存的量測重算事件前後每個時間點的狀態，看出範圍、先後與持續多久
use super::*;
use crate::services::{evaluate_service, SvcRow};

const MIN: i64 = 60_000;
const BEFORE: i64 = 30 * MIN;
const AFTER: i64 = 15 * MIN;
const LONGEST: i64 = 6 * 60 * MIN;
const CELLS: i64 = 120;
/// 結論為正常的標題，見 analyze::diagnose
const NORMAL: &str = "海外連線正常";

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Cell { pub s: &'static str, pub ms: Option<f64>, pub loss: Option<f64> }
#[derive(Clone, Debug, Serialize)]
pub struct Lane { pub kind: &'static str, pub name: String, pub base: Option<f64>, pub cells: Vec<Cell> }
fn bad(s: &str) -> bool { matches!(s, "degraded" | "down") }
impl Lane {
    /// 有異常的區段，以格子編號表示；中間只隔 2 格以內視為同一段
    fn runs(&self) -> Vec<(usize, usize)> {
        let mut v: Vec<(usize, usize)> = vec![];
        for (i, _) in self.cells.iter().enumerate().filter(|x| bad(x.1.s)) {
            match v.last_mut() { Some(l) if i - l.1 <= 3 && self.cells[l.1..i].iter().all(|c| c.s != "none") => l.1 = i, _ => v.push((i, i)) }
        }
        v
    }
}
/// 依時間往前走，取每個時間點當時看得到的最近幾筆（由新到舊），與即時判斷使用相同的規則
fn walk<R: Clone, T>(rows: &[(i64, R)], times: &[i64], keep: usize, age: i64, mut f: impl FnMut(&[R]) -> T) -> Vec<T> {
    let mut end = 0;
    times.iter().map(|t| {
        while end < rows.len() && rows[end].0 <= *t { end += 1; }
        let v: Vec<R> = rows[..end].iter().rev().take(keep).take_while(|r| *t - r.0 <= age).map(|r| r.1.clone()).collect();
        f(&v)
    }).collect()
}
fn round(x: Option<f64>) -> Option<f64> { x.map(|x| (x * 10.0).round() / 10.0) }
/// 合併同一地區各端點；延遲取最快的端點，丟包取平均
fn region(ts: &[Vec<an::Eval>], i: usize) -> Cell {
    let e: Vec<&an::Eval> = ts.iter().map(|t| &t[i]).filter(|e| e.loss.is_some()).collect();
    if e.is_empty() { return Cell { s: "none", ms: None, loss: None }; }
    let loss = e.iter().filter_map(|e| e.loss).sum::<f64>() / e.len() as f64;
    Cell { s: an::evaluate_region(&e.iter().map(|e| e.state).collect::<Vec<_>>()), ms: round(e.iter().filter_map(|e| e.rtt).reduce(f64::min)), loss: Some((loss * 100.0).round() / 100.0) }
}

pub struct Span { pub from: i64, pub step: i64, pub at: i64, pub end: Option<i64>, pub now: i64 }
impl Span { fn time(&self, i: usize) -> i64 { self.from + i as i64 * self.step } }
fn clock(t: i64) -> String { chrono::DateTime::from_timestamp_millis(t).map_or(String::new(), |d| d.with_timezone(&chrono::Local).format("%H:%M").to_string()) }
fn lasting(ms: i64) -> String { let m = (ms / MIN).max(1); if m < 60 { format!("{m} 分鐘") } else if m % 60 == 0 { format!("{} 小時", m / 60) } else { format!("{} 小時 {} 分鐘", m / 60, m % 60) } }

/// 逐句說明；只描述先後與範圍，不宣稱因果
pub fn explain(lanes: &[Lane], s: &Span, near: &[(i64, String)]) -> Vec<String> {
    let mut out = vec![];
    let n = lanes.first().map_or(0, |l| l.cells.len());
    if n == 0 || lanes.iter().all(|l| l.cells.iter().all(|c| c.s == "none")) { return vec!["這段時間沒有量測紀錄，可能是 NetWatch 當時沒有執行，或紀錄已超過保存期限。".into()]; }
    let mark = ((s.at - s.from) / s.step).clamp(0, n as i64 - 1) as usize;
    // 連續確認後才通報，因此以通報前 5 分鐘到後 3 分鐘內正在異常的項目為主
    let main = |r: &(usize, usize)| s.time(r.1) >= s.at - 5 * MIN && s.time(r.0) <= s.at + 3 * MIN;
    let within = |r: &(usize, usize)| s.end.is_none_or(|e| s.time(r.0) <= e);
    let mut bads: Vec<(&Lane, Vec<(usize, usize)>)> = lanes.iter().filter_map(|l| { let v = l.runs(); let i = v.iter().position(main)?; Some((l, v[i..].iter().copied().filter(within).collect())) }).collect();
    bads.retain(|b| !b.1.is_empty());
    bads.sort_by_key(|b| b.1[0].0);
    let mut others: Vec<(&Lane, Vec<(usize, usize)>)> = lanes.iter().filter(|l| !bads.iter().any(|b| std::ptr::eq(b.0, *l))).map(|l| (l, l.runs())).filter(|x| !x.1.is_empty()).collect();
    if bads.is_empty() { out.push("通報當時，各地區、DNS 與服務的量測都在平時範圍內。".into()); }
    else {
        let first = bads[0].1[0].0;
        let close = bads.iter().flat_map(|b| b.1.iter().map(|r| r.1)).max().unwrap_or(0);
        // 稍後才跟著異常的項目也算同一次
        let (follow, rest): (Vec<_>, Vec<_>) = others.into_iter().partition(|x| x.1.iter().any(|r| r.0 > first && r.0 <= close && s.time(r.0) - s.time(first) <= 10 * MIN));
        others = rest;
        for (l, v) in follow { bads.push((l, v.into_iter().filter(|r| r.0 > first && within(r)).collect())); }
        let last = bads.iter().flat_map(|b| b.1.iter().map(|r| r.1)).max().unwrap_or(0);
        let same: Vec<&str> = bads.iter().filter(|b| s.time(b.1[0].0) - s.time(first) <= 2 * MIN).map(|b| b.0.name.as_str()).collect();
        let later: Vec<String> = bads.iter().skip(same.len()).take(3).map(|b| format!("{}（約 {}）", b.0.name, clock(s.time(b.1[0].0)))).collect();
        out.push(format!("{}，{}{}開始異常{}。", if first == 0 { "這段回放開始前".to_string() } else { format!("約 {} 起", clock(s.time(first))) }, { let mut t = same.join("、"); if t.ends_with(|c: char| c.is_ascii()) { t.push(' '); } t }, if first == 0 { "就已" } else { "" }, if later.is_empty() { String::new() } else { format!("，接著是{}", later.join("、")) }));
        if last + 1 >= n && s.end.is_none() && s.now - s.time(n - 1) < 5 * MIN { out.push("目前還沒有恢復。".into()); }
        else if last + 1 >= n { out.push("到這段回放結束時還沒有恢復。".into()); }
        // 紀錄在異常時中斷，不可說成恢復
        else if bads.iter().any(|b| b.0.cells[last + 1].s == "none") { out.push(format!("約 {} 之後沒有量測紀錄，無法確認何時恢復。", clock(s.time(last + 1)))); }
        else { let (l, r) = &bads[0]; out.push(format!("約 {} 恢復，前後共 {}{}。", clock(s.time(last + 1)), lasting((last + 1 - first) as i64 * s.step), if r.len() >= 3 { format!("，期間{}反覆異常 {} 次", l.name, r.len()) } else { String::new() })); }
    }
    let of = |k: &str| bads.iter().filter(|b| b.0.kind == k).map(|b| b.0.name.as_str()).collect::<Vec<_>>();
    let (home, abroad, total) = (of("home"), of("region"), lanes.iter().filter(|l| l.kind == "region").count());
    if !home.is_empty() { out.push("台灣境內也同時異常，問題較可能在自己的網路或電信商。".into()); }
    else if abroad.len() == 1 { out.push(format!("台灣境內與其他海外地區正常，問題較可能只在往{}的線路或對方業者。", abroad[0])); }
    else if abroad.len() > 1 { out.push(format!("台灣境內正常，{total} 個海外地區中有 {} 個受影響，問題較可能在國際線路。", abroad.len())); }
    else if !of("dns").is_empty() { out.push("各地區的連線正常，只有 DNS 異常。".into()); }
    else if !of("svc").is_empty() { out.push("各地區的連線正常，問題較可能在服務本身。".into()); }
    for (l, _) in bads.iter().filter(|b| b.0.kind != "svc").take(3) {
        let c = &l.cells[mark.saturating_sub(15)..];
        let ms = c.iter().filter_map(|c| c.ms).fold(0.0, f64::max);
        let loss = c.iter().filter_map(|c| c.loss).fold(0.0, f64::max);
        let mut v = vec![];
        if c.iter().any(|c| c.s == "down") { v.push("曾完全連不上".to_string()); }
        if let Some(b) = l.base.filter(|b| ms > b * 1.4 && ms > b + 20.0) { v.push(format!("延遲最高 {} ms，平時約 {} ms", ms.round(), b.round())); }
        if loss >= 0.1 { v.push(format!("丟包最高 {}%", (loss * 100.0).round())); }
        if !v.is_empty() { out.push(format!("{}：{}。", l.name, v.join("；"))); }
    }
    if !others.is_empty() { out.push(format!("前後還有其他異常：{}。時間沒有重疊，不一定有關。", others.iter().take(3).map(|(l, v)| format!("{}（約 {}）", l.name, clock(s.time(v[0].0)))).collect::<Vec<_>>().join("、"))); }
    if let Some((t, x)) = near.iter().min_by_key(|x| (x.0 - s.at).abs()) { out.push(format!("{} 另有「{x}」，時間相近，但無法確定有沒有關係。", clock(*t))); }
    out
}

impl Engine {
    pub fn events(&self, before: i64) -> Value { json!(self.db.events_before(before, 60)) }
    pub fn replay(&self, id: i64) -> Option<Value> {
        let e = self.db.event_by_id(id)?;
        let (at, title) = (e["ts"].as_i64()?, st(&e, "title").to_string());
        let after = self.db.events_after(id, 400);
        // 整體結論要等恢復正常；服務與自訂目標則找同名的恢復通知
        let subject = title.split([' ', '：']).next().unwrap_or("");
        let end = after.iter().find(|x| x["level"] == "good" && (st(x, "title") == NORMAL || (subject.chars().count() > 1 && st(x, "title").starts_with(subject) && st(x, "title").contains("恢復")))).and_then(|x| x["ts"].as_i64());
        let now = now();
        let from = at - BEFORE;
        let to = (end.unwrap_or(if after.is_empty() { now } else { at + BEFORE }).max(at + AFTER) + AFTER).min(at + LONGEST).min(now);
        let step = ((to - from) / CELLS / 30_000 + 1) * 30_000;
        let times: Vec<i64> = (0..=(to - from) / step).map(|i| from + i * step).collect();
        let every = if os::MOBILE { 900_000 } else { self.cfg.probe_interval_sec as i64 * 1000 };
        // 圖上的時間點代表該格結束時的狀態
        let probe = |id: &str| {
            let base = self.db.probe_baseline_at(id, at - BEFORE);
            let rows: Vec<(i64, Probe)> = self.db.probe_span(id, from - every * 12, to);
            (base.value, walk(&rows, &times, 10, every * 12, |r| an::evaluate_target(r, &base)))
        };
        let all: Vec<(&Target, (Option<f64>, Vec<an::Eval>))> = self.targets.iter().map(|t| (t, probe(&t.id))).collect();
        let mut lanes: Vec<Lane> = self.cfg.regions.iter().map(|r| {
            let ts: Vec<_> = all.iter().filter(|x| x.0.region == r.id).map(|x| &x.1).collect();
            let evals: Vec<Vec<an::Eval>> = ts.iter().map(|x| x.1.clone()).collect();
            Lane { kind: if r.domestic { "home" } else { "region" }, name: r.name.clone(), base: ts.iter().filter_map(|x| x.0).reduce(f64::min), cells: (0..times.len()).map(|i| region(&evals, i)).collect() }
        }).collect();
        let dns = self.cfg.dns_interval_sec as i64 * 1000;
        let list: Vec<Lane> = self.resolvers().iter().filter(|r| r.group != "auth").map(|r| {
            let base = self.db.dns_baseline_at(&r.id, at - BEFORE);
            let cells = walk(&self.db.dns_span(&r.id, from - dns * 6, to), &times, 5, dns * 6, |v| { let x = an::evaluate_dns(v, &base); Cell { s: if v.is_empty() { "none" } else { x.state }, ms: round(x.ms), loss: None } });
            Lane { kind: "dns", name: if r.name.contains("DNS") { r.name.clone() } else { format!("{} DNS", r.name) }, base: base.value, cells }
        }).collect();
        // DNS 與服務很多，只列出有異常的；都正常時合併成一列
        let odd = |l: &Lane| l.cells.iter().filter(|c| bad(c.s)).count() >= 2;
        let any_dns = list.iter().any(odd);
        let calm = (0..times.len()).map(|i| { let on: Vec<_> = list.iter().map(|l| &l.cells[i]).filter(|c| c.s != "none").collect(); Cell { s: if on.is_empty() { "none" } else { "ok" }, ms: on.iter().filter_map(|c| c.ms).reduce(f64::min), loss: None } }).collect();
        if any_dns { lanes.extend(list.into_iter().filter(odd).take(4)); } else if !list.is_empty() { lanes.push(Lane { kind: "dns", name: "DNS".into(), base: None, cells: calm }); }
        for t in self.mine().iter().filter(|t| self.here(t)) {
            let (base, v) = probe(&t.id);
            let l = Lane { kind: "mine", name: t.name.clone(), base, cells: (0..times.len()).map(|i| region(std::slice::from_ref(&v), i)).collect() };
            if odd(&l) || title.starts_with(&t.name) { lanes.push(l); }
        }
        let svc = self.cfg.service_interval_sec as i64 * 1000;
        for x in &self.cfg.services {
            let rows: Vec<(i64, SvcRow)> = self.db.svc_span(&x.id, from - svc * 6, to);
            // 服務變慢多半只是首頁內容不同，回放只標示連不上
            let zero = Baseline::default();
            let cells: Vec<Cell> = walk(&rows, &times, 10, svc * 6, |v| if v.is_empty() { Cell { s: "none", ms: None, loss: None } } else { Cell { s: if evaluate_service(v, &zero).state == "down" { "down" } else { "ok" }, ms: v[0].total, loss: None } });
            let l = Lane { kind: "svc", name: x.name.clone(), base: None, cells };
            if odd(&l) || title.contains(&x.name) { lanes.push(l); }
        }
        let near: Vec<(i64, String)> = self.db.events_between(from, to).iter().filter(|x| x["id"] != id && (st(x, "title").contains("路由改變") || st(x, "title").contains("海纜") || st(x, "title").contains("機房服務"))).filter_map(|x| Some((x["ts"].as_i64()?, st(x, "title").to_string()))).collect();
        let marks = self.db.events_between(from, to);
        let text = explain(&lanes, &Span { from, step, at, end, now }, &near);
        Some(json!({ "event": e, "from": from, "step": step, "n": times.len(), "end": end.filter(|t| *t <= to), "lanes": lanes, "marks": marks, "text": text }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn lane(kind: &'static str, name: &str, s: &str) -> Lane {
        Lane { kind, name: name.into(), base: Some(30.0), cells: s.chars().map(|c| match c { 'x' => Cell { s: "down", ms: None, loss: Some(1.0) }, 's' => Cell { s: "degraded", ms: Some(90.0), loss: Some(0.0) }, '-' => Cell { s: "none", ms: None, loss: None }, _ => Cell { s: "ok", ms: Some(30.0), loss: Some(0.0) } }).collect() }
    }
    fn say(l: &[Lane], at: usize, end: Option<usize>) -> String { let n = l[0].cells.len() as i64; explain(l, &Span { from: 0, step: MIN, at: at as i64 * MIN, end: end.map(|e| e as i64 * MIN), now: n * MIN }, &[]).join("") }
    #[test]
    fn scope_and_order() {
        let t = say(&[lane("home", "台灣", "..........."), lane("region", "日本", "...ssss...."), lane("region", "韓國", "...........")], 5, Some(11));
        assert!(t.contains("起，日本開始異常") && t.contains("往日本的線路") && t.contains("共 4 分鐘") && t.contains("延遲最高 90 ms"), "{t}");
        let t = say(&[lane("home", "台灣", "..........."), lane("region", "日本", "...xxxxxx.."), lane("region", "韓國", ".......xx..")], 5, Some(11));
        assert!(t.contains("接著是韓國") && t.contains("國際線路") && t.contains("完全連不上"), "{t}");
        assert!(say(&[lane("home", "台灣", "...xxxx...."), lane("region", "日本", "...xxxx....")], 5, Some(11)).contains("自己的網路"));
        assert!(say(&[lane("home", "台灣", "..........."), lane("dns", "甲 DNS", "...xxxx....")], 5, Some(11)).contains("只有 DNS"));
    }
    #[test]
    fn unfinished_and_empty() {
        assert!(say(&[lane("region", "日本", "....sssssss")], 6, None).contains("目前還沒有恢復"));
        assert!(say(&[lane("region", "日本", "-----------")], 6, None).contains("沒有量測紀錄"));
        assert!(say(&[lane("region", "日本", "...........")], 6, Some(11)).contains("平時範圍"));
        let t = say(&[lane("region", "日本", "....ssss---....")], 6, Some(13));
        assert!(t.contains("無法確認何時恢復") && !t.contains("前後共"), "{t}");
        // 事件前已經結束的異常不算在內
        let t = say(&[lane("region", "日本", "ss.................")], 12, Some(18));
        assert!(t.contains("平時範圍") && t.contains("其他異常：日本"), "{t}");
        // 恢復之後的另一次異常不延長這次的時間
        assert!(say(&[lane("region", "日本", "...sss..............sss..")], 5, Some(12)).contains("共 3 分鐘"));
        assert!(say(&[lane("region", "日本", "...s.....s.....s.........")], 5, Some(20)).contains("反覆異常 3 次"));
        assert_eq!(lane("region", "", "ss..ss.....s").runs(), [(0, 5), (11, 11)]);
        assert_eq!(lane("region", "", "ss-ss").runs(), [(0, 1), (3, 4)]);
    }
    #[test]
    fn walking() {
        let rows: Vec<(i64, i32)> = vec![(10, 1), (20, 2), (30, 3), (100, 4)];
        assert_eq!(walk(&rows, &[5, 20, 35, 90, 100], 2, 40, |v| v.to_vec()), [vec![], vec![2, 1], vec![3, 2], vec![], vec![4]]);
    }
}
