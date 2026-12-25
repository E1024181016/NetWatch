//! 路由改變前後的比較
use super::*;
use crate::util::median;

const SPAN: i64 = 6 * 3_600_000;
/// 節點越多代表這次追蹤看得越完整
fn detail(s: &[Segment]) -> usize { s.iter().map(|s| 1 + s.places.len()).sum() }
/// 保留目前路徑中看得最完整的一次，改道時才有「改變前」可以比較
pub(super) fn track(old: Option<&RouteRec>, state: &mut RouteState, changed: bool, now: &[Segment]) -> Vec<Segment> {
    let was = old.map(|o| if o.stable.is_empty() && o.state.pending.is_none() { o.segments.clone() } else { o.stable.clone() }).unwrap_or_default();
    if changed {
        if let Some(c) = state.changes.first_mut() { c.before = was; c.after = now.to_vec(); }
        return now.to_vec();
    }
    if state.pending.is_none() && detail(now) >= detail(&was) { now.to_vec() } else { was }
}
/// 特徵轉成名稱：(電信商, 國家)
fn names(s: &[String]) -> [Vec<String>; 2] {
    let pick = |k: &str| s.iter().filter_map(|x| x.strip_prefix(k)).map(str::to_string).collect::<Vec<_>>();
    [pick("c:"), pick("n:").iter().map(|c| routes::country(c).unwrap_or(c).to_string()).collect()]
}
fn minus(a: &[String], b: &[String]) -> Vec<String> { a.iter().filter(|x| !b.contains(x)).cloned().collect() }

impl Engine {
    /// 延遲中位數、丟包率與次數
    fn quality(&self, id: &str, from: i64, to: i64) -> Value {
        let rows = self.db.probe_span(id, from, to);
        let (sent, lost) = rows.iter().fold((0, 0), |a, (_, p)| (a.0 + p.sent as i64, a.1 + p.lost as i64));
        json!({ "ms": median(rows.iter().map(|r| r.1.rtt)), "loss": (sent > 0).then(|| lost as f64 / sent as f64), "n": rows.len(), "from": from, "to": to })
    }
    pub fn route_change(&self, id: &str, at: i64) -> Option<Value> {
        let t = self.targets.iter().find(|t| t.id == id)?;
        let r = lock(&self.m).routes.get(id)?.clone();
        let i = r.state.changes.iter().position(|c| c.at == at)?;
        let c = &r.state.changes[i];
        // 舊紀錄沒有首次發現的時間，以確認前 10 分鐘代替
        let first = if c.first > 0 { c.first } else { at - 600_000 };
        let start = r.state.changes.get(i + 1).map_or(0, |p| p.at).max(first - SPAN);
        let (last, next) = (now(), i.checked_sub(1).map(|j| &r.state.changes[j]));
        let end = next.map_or(last, |n| if n.first > 0 { n.first } else { n.at - 600_000 }).clamp(at, at + SPAN).min(last);
        // 目前這條路徑後來可能看得更完整
        let after = if i == 0 && !c.after.is_empty() && detail(&r.stable) > detail(&c.after) { &r.stable } else { &c.after };
        let (a, b) = (names(&c.from), names(&c.to));
        let region = self.cfg.regions.iter().find(|r| r.id == t.region).map_or("", |r| &r.name);
        Some(json!({ "id": id, "name": t.name, "region": region, "at": at, "first": first, "current": i == 0, "full": !c.before.is_empty() && !c.after.is_empty(),
            "before": { "text": routes::describe(&c.from), "segments": seg_view(&c.before), "quality": self.quality(id, start, first) },
            "after": { "text": routes::describe(&c.to), "segments": seg_view(after), "quality": self.quality(id, at, end) },
            "gone": { "orgs": minus(&a[0], &b[0]), "places": minus(&a[1], &b[1]) }, "came": { "orgs": minus(&b[0], &a[0]), "places": minus(&b[1], &a[1]) } }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn seg(x: &[(&str, &str)]) -> Vec<Segment> { x.iter().map(|(o, p)| Segment { org: o.to_string(), places: if p.is_empty() { vec![] } else { vec![crate::routes::SegPlace { name: p.to_string(), cc: None, at: None }] } }).collect() }
    fn s(x: &[&str]) -> Vec<String> { x.iter().map(|s| s.to_string()).collect() }
    #[test]
    fn keeps_the_fullest_path() {
        let (a, thin, b) = (seg(&[("中華電信", "台灣"), ("NTT", "東京")]), seg(&[("中華電信", "台灣")]), seg(&[("中華電信", "台灣"), ("PCCW", "香港")]));
        let (sa, sb) = (s(&["c:NTT", "n:jp"]), s(&["c:PCCW", "n:hk"]));
        let mut rec: Option<RouteRec> = None;
        let mut seen = vec![];
        for (i, (g, sig)) in [(&a, &sa), (&a, &sa), (&a, &sa), (&thin, &vec![]), (&b, &sb), (&b, &sb)].into_iter().enumerate() {
            let (mut state, ch) = routes::update_route(rec.as_ref().map(|r| &r.state), sig, 1000 + i as i64);
            let stable = track(rec.as_ref(), &mut state, ch.is_some(), g);
            seen.push(stable.clone());
            rec = Some(RouteRec { at: 0, ip: String::new(), reached: true, max: 1, hops: vec![], segments: g.clone(), state, stable });
        }
        assert_eq!(seen, [&a, &a, &a, &a, &a, &b].map(Clone::clone), "看不完整或尚未確認時保留原本的路徑");
        let c = &rec.unwrap().state.changes[0];
        assert_eq!((c.first, c.at, &c.before, &c.after), (1004, 1005, &a, &b));
    }
    #[test]
    fn differences() {
        let (a, b) = (names(&s(&["c:Tata", "n:hk", "n:sg"])), names(&s(&["n:sg"])));
        assert_eq!((minus(&a[0], &b[0]), minus(&a[1], &b[1]), minus(&b[1], &a[1])), (s(&["Tata"]), s(&["香港"]), vec![]));
        // 讀得懂舊版紀錄
        let c: routes::Change = serde_json::from_str(r#"{"at":5,"from":[],"to":[]}"#).unwrap();
        assert!(c.first == 0 && c.before.is_empty());
    }
}
