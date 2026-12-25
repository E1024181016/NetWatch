//! 遊戲連線監測：每秒量一次自家路由器、電信商與遊戲伺服器，找出延遲升高或掉包時問題在哪一段
use super::*;
use crate::util::median;
use std::net::Ipv4Addr;
use std::time::Duration;

/// 依序為自家路由器、電信商在台灣的節點、遊戲伺服器
type Ms = [Option<f32>; 3];
#[derive(Clone, Copy)]
struct Tick { at: i64, ms: Ms }
#[derive(Default)]
struct Game { id: u64, ip: String, name: String, org: Option<String>, isp: Option<String>, points: [Option<Ipv4Addr>; 3], via: Option<String>, error: Option<String>, started: i64, ended: Option<i64>, ticks: Vec<Tick> }
#[derive(Default)]
pub(super) struct GameWatch(Mutex<Option<Game>>);
/// 最多連續記錄 6 小時
const LIMIT: usize = 6 * 3600;
const W: usize = 10;

fn mid(v: impl Iterator<Item = Option<f32>>) -> Option<f64> { median(v.map(|x| x.map(f64::from))) }
#[derive(Debug, PartialEq, Serialize)]
struct Trouble { from: i64, to: i64, cause: &'static str, peak: Option<f64>, lost: usize, sent: usize }
/// 10 秒內掉 2 次以上，或中位數明顯高於整段的平常值，才算不穩
fn bad(w: &[Tick], i: usize, base: Option<f64>) -> bool {
    if w.iter().filter(|t| t.ms[i].is_none()).count() >= 2 { return true; }
    matches!((mid(w.iter().map(|t| t.ms[i])), base), (Some(m), Some(b)) if m > b + (b * 0.25).max(15.0))
}
fn troubles(t: &[Tick], has: [bool; 3]) -> Vec<Trouble> {
    let base: Vec<Option<f64>> = (0..3).map(|i| mid(t.iter().map(|x| x.ms[i]))).collect();
    let mut runs: Vec<(usize, usize)> = vec![];
    for k in W..=t.len() {
        if !bad(&t[k - W..k], 2, base[2]) { continue; }
        match runs.last_mut() { Some(r) if k - W <= r.1 => r.1 = k, _ => runs.push((k - W, k)) }
    }
    let odd = |x: &Tick| x.ms[2].is_none_or(|m| base[2].is_some_and(|b| m as f64 > b + (b * 0.25).max(15.0)));
    runs.into_iter().map(|(a, b)| {
        // 去掉前後正常的部分
        let s = a + t[a..b].iter().position(odd).unwrap_or(0);
        let e = b - t[a..b].iter().rev().position(odd).unwrap_or(0);
        let hit = |i: usize| has[i] && (a..=b - W).any(|k| bad(&t[k..k + W], i, base[i]));
        let r = &t[s..e.max(s + 1)];
        Trouble { from: r[0].at, to: r[r.len() - 1].at, cause: if hit(0) { "home" } else if !has[1] { "beyond" } else if hit(1) { "isp" } else { "abroad" },
            peak: r.iter().filter_map(|x| x.ms[2]).max_by(f32::total_cmp).map(f64::from), lost: r.iter().filter(|x| x.ms[2].is_none()).count(), sent: r.len() }
    }).collect()
}
fn summary(t: &[Tick]) -> Value {
    let v: Vec<Option<f64>> = t.iter().map(|x| x.ms[2].map(f64::from)).collect();
    let d: Vec<f64> = v.windows(2).filter_map(|w| Some((w[1]? - w[0]?).abs())).collect();
    let mut s: Vec<f64> = v.iter().flatten().copied().collect();
    s.sort_by(f64::total_cmp);
    json!({ "now": v.last().copied().flatten(), "ms": median(v.iter().copied()), "p95": s.get((s.len() * 95 / 100).min(s.len().saturating_sub(1))), "max": s.last(),
        "jitter": (!d.is_empty()).then(|| d.iter().sum::<f64>() / d.len() as f64), "sent": v.len(), "lost": v.iter().filter(|x| x.is_none()).count() })
}
/// 合併成最多 180 格：〔時間、中位數、最高、掉包數〕
fn chart(t: &[Tick]) -> Vec<Value> {
    t.chunks(t.len().div_ceil(180).max(1)).map(|c| json!([c[0].at, mid(c.iter().map(|x| x.ms[2])), c.iter().filter_map(|x| x.ms[2]).max_by(f32::total_cmp), c.iter().filter(|x| x.ms[2].is_none()).count()])).collect()
}

impl Engine {
    /// 開始監測；已在監測時改為新的目的地
    pub fn game_start(self: &Arc<Self>, ip: &str, name: &str) -> Result<(), String> {
        let to: Ipv4Addr = ip.parse().ok().filter(|_| routes::is_public(ip)).ok_or("只能監測公開的 IPv4 位址")?;
        let id = now() as u64;
        *lock(&self.game.0) = Some(Game { id, ip: ip.into(), name: name.chars().take(60).collect(), started: now(), ..Default::default() });
        let e = self.clone();
        std::thread::spawn(move || {
            if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| e.game_run(id, to))).is_err() { e.game_edit(id, |g| { g.error = Some("監測發生錯誤，已停止。".into()); g.ended = Some(now()); }); }
        });
        Ok(())
    }
    pub fn game_stop(&self) { if let Some(g) = lock(&self.game.0).as_mut() { g.ended.get_or_insert(now()); } }
    pub fn game_clear(&self) { *lock(&self.game.0) = None; }
    /// 已換成別的監測或已停止時為 false
    fn game_edit(&self, id: u64, f: impl FnOnce(&mut Game)) -> bool {
        match lock(&self.game.0).as_mut() { Some(g) if g.id == id && g.ended.is_none() => { f(g); true } _ => false }
    }
    fn game_run(&self, id: u64, to: Ipv4Addr) {
        let r = self.service_path(&format!("ip:{to}"), false).unwrap_or_default();
        let hops: Vec<&Value> = arr(&r["hops"]).iter().filter(|h| h["ms"].is_number()).collect();
        let addr = |h: &Value| h["ip"].as_str().and_then(|x| x.parse::<Ipv4Addr>().ok());
        let first = arr(&r["hops"]).iter().find(|h| h["local"] == false).map(|h| h["org"].clone());
        let isp = hops.iter().rfind(|h| h["local"] == false && h["cc"] == "tw" && first.as_ref() == Some(&h["org"]) && h["end"] == false);
        let answers = (0..4).any(|_| os::echo(to, 128, 1000).is_some_and(|e| e.end));
        let last = hops.iter().rfind(|h| h["local"] == false && h["end"] == false && h["cc"] != "tw");
        let target = if answers { Some(to) } else { last.and_then(|h| addr(h)) };
        let home = os::default_gateway().filter(|g| os::echo(*g, 128, 1000).is_some_and(|e| e.end));
        let points = [home, isp.and_then(|h| addr(h)), target];
        let ok = self.game_edit(id, |g| {
            g.org = r["org"].as_str().map(Into::into);
            g.isp = isp.and_then(|h| h["org"].as_str()).map(Into::into);
            g.points = points;
            g.via = target.filter(|t| *t != to).map(|t| t.to_string());
            g.started = now();
            if target.is_none() { g.error = Some("這個伺服器和途中的國外節點都不回應量測，無法監測。".into()); g.ended = Some(now()); }
        });
        if !ok || target.is_none() { return; }
        loop {
            let t = std::time::Instant::now();
            if !self.quiet() {
                let at = now();
                let v = par(&points, |p| p.and_then(|p| os::echo(p, 128, 1000)).filter(|e| e.end).map(|e| e.ms as f32));
                if !self.game_edit(id, |g| { g.ticks.push(Tick { at, ms: [v[0], v[1], v[2]] }); if g.ticks.len() >= LIMIT { g.ended = Some(now()); } }) { return; }
            } else if !self.game_edit(id, |_| {}) { return; }
            std::thread::sleep(Duration::from_secs(1).saturating_sub(t.elapsed()));
        }
    }
    pub fn game_view(&self) -> Value {
        let g = lock(&self.game.0);
        let Some(g) = g.as_ref() else { return Value::Null };
        json!({ "ip": g.ip, "name": g.name, "org": g.org, "icon": g.org.as_deref().and_then(|o| logo(get(T::ORG_ICON, o))), "isp": g.isp, "via": g.via, "error": g.error, "started": g.started, "ended": g.ended, "at": now(),
            "sum": summary(&g.ticks), "chart": chart(&g.ticks), "troubles": troubles(&g.ticks, g.points.map(|p| p.is_some())) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn run(n: usize, f: impl Fn(usize) -> Ms) -> Vec<Tick> { (0..n).map(|i| Tick { at: i as i64 * 1000, ms: f(i) }).collect() }
    #[test]
    fn finds_the_segment() {
        let ok = [Some(1.0), Some(3.0), Some(280.0)];
        assert!(troubles(&run(120, |_| ok), [true; 3]).is_empty());
        assert!(troubles(&run(120, |i| if i % 30 == 5 { [Some(1.0), Some(3.0), None] } else { ok }), [true; 3]).is_empty(), "零星掉包不列");
        assert!(troubles(&run(5, |_| [None; 3]), [true; 3]).is_empty());
        let mid = |v: Ms, has| troubles(&run(300, move |i| if (100..130).contains(&i) { v } else { ok }), has);
        let a = mid([Some(1.0), Some(3.0), Some(420.0)], [true; 3]);
        assert_eq!(a, [Trouble { from: 100_000, to: 129_000, cause: "abroad", peak: Some(420.0), lost: 0, sent: 30 }]);
        assert_eq!(mid([Some(1.0), None, None], [true; 3])[0].cause, "isp");
        assert_eq!(mid([Some(90.0), Some(95.0), None], [true; 3])[0].cause, "home");
        let b = mid([Some(1.0), None, None], [true, false, true]);
        assert_eq!((b[0].cause, b[0].lost, b[0].peak), ("beyond", 30, None));
        let two = troubles(&run(400, |i| if (50..60).contains(&i) || (300..320).contains(&i) { [Some(1.0), Some(3.0), None] } else { ok }), [true; 3]);
        assert_eq!(two.iter().map(|x| (x.from, x.to)).collect::<Vec<_>>(), [(50_000, 59_000), (300_000, 319_000)]);
    }
    #[test]
    fn summarises() {
        let t = run(1000, |i| [None, None, if i % 100 == 0 { None } else { Some(100.0 + (i % 2) as f32) }]);
        let s = summary(&t);
        assert_eq!((s["lost"].as_u64(), s["sent"].as_u64(), s["max"].as_f64()), (Some(10), Some(1000), Some(101.0)));
        assert!(chart(&t).len() <= 180 && chart(&[]).is_empty() && summary(&[])["ms"].is_null());
    }
}
