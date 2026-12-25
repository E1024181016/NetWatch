//! 歷史統計：由原始量測整理出每小時的延遲、可用率與斷線次數
use crate::util::median;
use serde::Serialize;

#[derive(Clone, Copy, Debug)]
pub struct Row { pub ts: i64, pub rtt: Option<f64>, pub sent: i64, pub lost: i64 }
/// 固定較慢的時段；hours 為 0–23 時
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Peak { pub hours: Vec<usize>, pub slow: f64, pub usual: f64 }
#[derive(Clone, Debug, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Stat {
    pub n: usize, pub avail: Option<f64>, pub ms: Option<f64>, pub p95: Option<f64>, pub loss: Option<f64>,
    pub outages: usize, pub down_ms: i64, pub longest_ms: i64,
    /// 每天 24 格，由舊到新；內容為〔延遲中位數、丟包率〕
    pub cells: Vec<Option<(Option<f64>, f64)>>,
    pub peak: Option<Peak>,
    /// 資料足以比較各時段時才下結論
    pub enough: bool,
}
const HOUR: i64 = 3_600_000;
fn r1(x: f64) -> f64 { (x * 10.0).round() / 10.0 }

/// rows 由舊到新；start 為第一天的零時，every 為正常的量測間隔（毫秒）
pub fn summarize(rows: &[Row], start: i64, days: usize, every: i64) -> Stat {
    let mut s = Stat { cells: vec![None; days * 24], n: rows.len(), ..Default::default() };
    if rows.is_empty() { return s; }
    let (sent, lost) = rows.iter().fold((0, 0), |a, r| (a.0 + r.sent, a.1 + r.lost));
    let mut v: Vec<f64> = rows.iter().filter_map(|r| r.rtt).collect();
    v.sort_by(f64::total_cmp);
    s.avail = Some(v.len() as f64 / rows.len() as f64);
    s.loss = (sent > 0).then(|| lost as f64 / sent as f64);
    s.ms = v.get(v.len() / 2).copied().map(r1);
    s.p95 = v.get(v.len() * 95 / 100).copied().map(r1);

    // 斷線與告警的標準相同：連續 3 回合失敗。中間停止監測時，算到最後一次量測為止
    let (mut run, mut from, mut last) = (0, 0, 0);
    let mut close = |run: usize, len: i64| if run >= 3 { s.outages += 1; s.down_ms += len; s.longest_ms = s.longest_ms.max(len); };
    for r in rows {
        if run > 0 && r.ts - last > every * 5 { close(run, last - from + every); run = 0; }
        if r.rtt.is_none() { if run == 0 { from = r.ts; } run += 1; }
        else { close(run, r.ts - from); run = 0; }
        last = r.ts;
    }
    close(run, last - from + every);

    for c in rows.chunk_by(|a, b| (a.ts - start).div_euclid(HOUR) == (b.ts - start).div_euclid(HOUR)) {
        let Some(x) = usize::try_from((c[0].ts - start).div_euclid(HOUR)).ok().and_then(|i| s.cells.get_mut(i)) else { continue };
        let (sent, lost) = c.iter().fold((0, 0), |a, r| (a.0 + r.sent, a.1 + r.lost));
        *x = Some((median(c.iter().map(|r| r.rtt)).map(r1), (lost as f64 / sent.max(1) as f64 * 100.0).round() / 100.0));
    }
    (s.peak, s.enough) = peak(&s.cells);
    s
}
/// 同一時段至少要有 3 天的資料，且一天裡至少有 12 個時段可比較
fn peak(cells: &[Option<(Option<f64>, f64)>]) -> (Option<Peak>, bool) {
    let by: Vec<Option<f64>> = (0..24).map(|h| { let v: Vec<_> = cells.iter().skip(h).step_by(24).filter_map(|c| c.as_ref()?.0).collect(); if v.len() >= 3 { median(v.into_iter().map(Some)) } else { None } }).collect();
    if by.iter().flatten().count() < 12 { return (None, false); }
    let Some(mid) = median(by.iter().copied()) else { return (None, false) };
    let hours: Vec<usize> = (0..24).filter(|h| by[*h].is_some_and(|x| x > mid * 1.15 && x > mid + 5.0)).collect();
    if hours.is_empty() { return (None, true); }
    let (slow, usual) = (median(hours.iter().map(|h| by[*h])), median((0..24).filter(|h| !hours.contains(h)).map(|h| by[h])));
    (slow.zip(usual).map(|(slow, usual)| Peak { hours, slow: r1(slow), usual: r1(usual) }), true)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn row(ts: i64, rtt: Option<f64>) -> Row { Row { ts, rtt, sent: 2, lost: if rtt.is_some() { 0 } else { 2 } } }
    #[test]
    fn outages() {
        let ok = Some(10.0);
        let pat = [ok, None, None, ok, None, None, None, ok, None, None, None];
        let rows: Vec<Row> = pat.iter().enumerate().map(|(i, r)| row(i as i64 * 30_000, *r)).collect();
        let s = summarize(&rows, 0, 1, 30_000);
        assert_eq!((s.outages, s.down_ms, s.longest_ms, s.n), (2, 180_000, 90_000, 11), "兩回合失敗不算斷線");
        // 停止監測的空檔不可算成斷線時間
        let gap = [row(0, None), row(30_000, None), row(60_000, None), row(9_000_000, None), row(9_030_000, ok)];
        let s = summarize(&gap, 0, 1, 30_000);
        assert_eq!((s.outages, s.down_ms), (1, 90_000));
        let s = summarize(&[], 0, 7, 30_000);
        assert_eq!((s.cells.len(), s.avail, s.enough), (168, None, false));
    }
    #[test]
    fn evening_peak() {
        let day = |d: i64, f: &dyn Fn(i64) -> f64| (0..24).map(|h| row((d * 24 + h) * HOUR, Some(f(h)))).collect::<Vec<_>>();
        let busy = |h: i64| if h >= 20 && h < 23 { 80.0 } else { 40.0 };
        let rows: Vec<Row> = (0..4).flat_map(|d| day(d, &busy)).collect();
        let s = summarize(&rows, 0, 4, 30_000);
        assert_eq!(s.peak, Some(Peak { hours: vec![20, 21, 22], slow: 80.0, usual: 40.0 }));
        assert_eq!(s.cells[20], Some((Some(80.0), 0.0)));
        // 只有一天變慢不算固定時段
        let rows: Vec<Row> = (0..4).flat_map(|d| if d == 0 { day(d, &busy) } else { day(d, &|_| 40.0) }).collect();
        let s = summarize(&rows, 0, 4, 30_000);
        assert_eq!((s.peak, s.enough), (None, true));
        assert!(!summarize(&rows[..48], 0, 4, 30_000).enough);
    }
}
