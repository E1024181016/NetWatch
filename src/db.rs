use crate::analyze::Baseline;
use crate::blocking::Listed;
use crate::probes::{DnsRow, Probe};
use crate::services::SvcRow;
use crate::stats;
use crate::util::{lock, now, DAY};
use rusqlite::{params, Connection, OptionalExtension, Result};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::Mutex;

/// 第二個欄位為目前網路的代號；手機換網路時延遲差很多，分開記錄才不會誤判
pub struct Db(Mutex<Connection>, Mutex<String>);
/// 寫入失敗（例如磁碟已滿）只記錄，監測繼續
fn warn<T: Default>(r: Result<T>) -> T { r.unwrap_or_else(|e| { crate::log!("資料庫錯誤：{e}"); T::default() }) }

impl Db {
    pub fn open(file: &Path) -> Result<Db> {
        let c = Connection::open(file)?;
        c.busy_timeout(std::time::Duration::from_secs(5))?;
        c.set_prepared_statement_cache_capacity(64);
        c.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;
            CREATE TABLE IF NOT EXISTS probe(ts INTEGER, target TEXT, rtt REAL, sent INTEGER, lost INTEGER);
            CREATE INDEX IF NOT EXISTS probe_i ON probe(target, ts);
            CREATE TABLE IF NOT EXISTS dns(ts INTEGER, resolver TEXT, ok INTEGER, total INTEGER, ms REAL, fresh REAL, hijack INTEGER, failed TEXT, bogus TEXT);
            CREATE INDEX IF NOT EXISTS dns_i ON dns(resolver, ts);
            CREATE TABLE IF NOT EXISTS svc(ts INTEGER, id TEXT, status INTEGER, err TEXT, total REAL, dns REAL, tcp REAL, tls REAL, ttfb REAL);
            CREATE INDEX IF NOT EXISTS svc_i ON svc(id, ts);
            CREATE TABLE IF NOT EXISTS blocklist(domain TEXT, ym TEXT, kind TEXT);
            CREATE INDEX IF NOT EXISTS blocklist_i ON blocklist(domain);
            CREATE TABLE IF NOT EXISTS events(id INTEGER PRIMARY KEY, ts INTEGER, level TEXT, title TEXT, detail TEXT);
            CREATE TABLE IF NOT EXISTS kv(key TEXT PRIMARY KEY, value TEXT, ts INTEGER);")?;
        Ok(Db(Mutex::new(c), Mutex::default()))
    }
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub fn set_net(&self, id: &str) { *lock(&self.1) = id.into(); }
    pub fn net(&self) -> String { lock(&self.1).clone() }
    pub fn key(&self, id: &str) -> String { format!("{}{id}", lock(&self.1)) }
    fn run(&self, sql: &str, p: impl rusqlite::Params) { warn(lock(&self.0).prepare_cached(sql).and_then(|mut s| s.execute(p))); }
    fn all<T>(&self, sql: &str, p: impl rusqlite::Params, f: impl FnMut(&rusqlite::Row) -> Result<T>) -> Vec<T> {
        warn((|| lock(&self.0).prepare_cached(sql)?.query_map(p, f)?.collect())())
    }
    /// 同一回合一次寫入
    fn batch<T>(&self, sql: &str, rows: &[T], f: impl Fn(&mut rusqlite::CachedStatement, &T) -> Result<usize>) {
        warn((|| { let mut c = lock(&self.0); let t = c.transaction()?; { let mut s = t.prepare_cached(sql)?; for r in rows { f(&mut s, r)?; } } t.commit() })());
    }
    pub fn add_probes(&self, ts: i64, rows: &[(&str, Probe)]) { self.batch("INSERT INTO probe VALUES(?,?,?,?,?)", rows, |s, (id, r)| s.execute(params![ts, self.key(id), r.rtt, r.sent, r.lost])); }
    pub fn add_dns(&self, ts: i64, rows: &[(&str, DnsRow)]) { self.batch("INSERT INTO dns VALUES(?,?,?,?,?,?,?,?,?)", rows, |s, (id, r)| s.execute(params![ts, self.key(id), r.ok, r.total, r.ms, r.fresh_ms, r.hijack, json!(r.failed).to_string(), json!(r.bogus).to_string()])); }
    pub fn add_svc(&self, ts: i64, rows: &[(&str, SvcRow)]) { self.batch("INSERT INTO svc VALUES(?,?,?,?,?,?,?,?,?)", rows, |s, (id, r)| s.execute(params![ts, self.key(id), r.status, r.err, r.total, r.dns, r.tcp, r.tls, r.ttfb])); }
    pub fn recent_probes(&self, id: &str, since: i64) -> Vec<Probe> { self.all("SELECT rtt, sent, lost FROM probe WHERE target=? AND ts>? ORDER BY ts DESC LIMIT 10", params![self.key(id), since], |r| Ok(Probe { rtt: r.get(0)?, sent: r.get(1)?, lost: r.get(2)? })) }
    pub fn recent_dns(&self, id: &str, since: i64) -> Vec<DnsRow> {
        let l = |s: String| serde_json::from_str(&s).unwrap_or_default();
        self.all("SELECT ok, total, ms, fresh, hijack, failed, bogus FROM dns WHERE resolver=? AND ts>? ORDER BY ts DESC LIMIT 5", params![self.key(id), since], |r| Ok(DnsRow { ok: r.get(0)?, total: r.get(1)?, ms: r.get(2)?, fresh_ms: r.get(3)?, hijack: r.get(4)?, failed: l(r.get(5)?), bogus: l(r.get(6)?) }))
    }
    pub fn recent_svc(&self, id: &str, since: i64) -> Vec<SvcRow> { self.all("SELECT ts, status, err, total, dns, tcp, tls, ttfb FROM svc WHERE id=? AND ts>? ORDER BY ts DESC LIMIT 10", params![self.key(id), since], |r| Ok(SvcRow { ts: r.get(0)?, status: r.get(1)?, err: r.get(2)?, total: r.get(3)?, dns: r.get(4)?, tcp: r.get(5)?, tls: r.get(6)?, ttfb: r.get(7)? })) }
    /// 到 to 為止 7 天的中位數
    fn baseline(&self, table: &str, col: &str, key: &str, id: &str, to: i64) -> Baseline {
        let id = &self.key(id);
        let from = to - 7 * DAY;
        let w = format!("FROM {table} WHERE {key}=?1 AND ts>?2 AND ts<?3 AND {col} IS NOT NULL");
        let c = lock(&self.0);
        warn((|| {
            let n: i64 = c.prepare_cached(&format!("SELECT COUNT(*) {w}"))?.query_row(params![id, from, to], |r| r.get(0))?;
            let value = c.prepare_cached(&format!("SELECT {col} {w} ORDER BY {col} LIMIT 1 OFFSET ?4"))?.query_row(params![id, from, to, n / 2], |r| r.get(0)).optional()?;
            Ok(Baseline { n, value, loss: 0.0 })
        })())
    }
    /// 不含最近 5 分鐘，避免把剛發生的異常算進平時值
    pub fn probe_baseline(&self, id: &str) -> Baseline { self.probe_baseline_at(id, now() - 300_000) }
    pub fn probe_baseline_at(&self, id: &str, to: i64) -> Baseline {
        let loss: Vec<Option<f64>> = self.all("SELECT 1.0*SUM(lost)/SUM(sent) FROM probe WHERE target=? AND ts>? AND ts<?", params![self.key(id), to - 7 * DAY, to], |r| r.get(0));
        Baseline { loss: loss.first().copied().flatten().unwrap_or(0.0), ..self.baseline("probe", "rtt", "target", id, to) }
    }
    pub fn dns_baseline(&self, id: &str) -> Baseline { self.dns_baseline_at(id, now() - 300_000) }
    pub fn dns_baseline_at(&self, id: &str, to: i64) -> Baseline { self.baseline("dns", "ms", "resolver", id, to) }
    pub fn svc_baseline(&self, id: &str) -> Baseline { self.baseline("svc", "total", "id", id, now() - 300_000) }
    /// 一段時間內的紀錄，由舊到新
    pub fn probe_span(&self, id: &str, from: i64, to: i64) -> Vec<(i64, Probe)> { self.all("SELECT ts, rtt, sent, lost FROM probe WHERE target=? AND ts>=? AND ts<=? ORDER BY ts", params![self.key(id), from, to], |r| Ok((r.get(0)?, Probe { rtt: r.get(1)?, sent: r.get(2)?, lost: r.get(3)? }))) }
    pub fn dns_span(&self, id: &str, from: i64, to: i64) -> Vec<(i64, DnsRow)> {
        let l = |s: String| serde_json::from_str(&s).unwrap_or_default();
        self.all("SELECT ts, ok, total, ms, fresh, hijack, failed, bogus FROM dns WHERE resolver=? AND ts>=? AND ts<=? ORDER BY ts", params![self.key(id), from, to], |r| Ok((r.get(0)?, DnsRow { ok: r.get(1)?, total: r.get(2)?, ms: r.get(3)?, fresh_ms: r.get(4)?, hijack: r.get(5)?, failed: l(r.get(6)?), bogus: l(r.get(7)?) })))
    }
    pub fn svc_span(&self, id: &str, from: i64, to: i64) -> Vec<(i64, SvcRow)> { self.all("SELECT ts, status, err, total FROM svc WHERE id=? AND ts>=? AND ts<=? ORDER BY ts", params![self.key(id), from, to], |r| { let ts = r.get(0)?; Ok((ts, SvcRow { ts, status: r.get(1)?, err: r.get(2)?, total: r.get(3)?, ..Default::default() })) }) }
    pub fn svc_bins(&self, id: &str, since: i64, size: i64, n: usize) -> Vec<Option<f64>> {
        let mut a = vec![None; n];
        for (b, bad) in self.all("SELECT (ts-?1)/?2 AS b, AVG(err IS NOT NULL) FROM svc WHERE id=?3 AND ts>?1 GROUP BY b", params![since, size, self.key(id)], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, f64>(1)?))) { if let Some(x) = a.get_mut(b as usize) { *x = Some((bad * 100.0).round() / 100.0); } }
        a
    }
    pub fn history(&self, id: &str, since: i64, bucket: i64) -> Vec<Value> {
        self.all("SELECT ts/?1*?1 AS t, AVG(rtt), 1.0*SUM(lost)/SUM(sent) FROM probe WHERE target=?2 AND ts>?3 GROUP BY t ORDER BY t", params![bucket, self.key(id), since],
            |r| Ok(json!([r.get::<_, i64>(0)?, r.get::<_, Option<f64>>(1)?.map(|x| (x * 10.0).round() / 10.0), (r.get::<_, f64>(2)? * 100.0).round() / 100.0])))
    }
    pub fn probe_rows(&self, id: &str, since: i64) -> Vec<stats::Row> { self.all("SELECT ts, rtt, sent, lost FROM probe WHERE target=? AND ts>=? ORDER BY ts", params![self.key(id), since], |r| Ok(stats::Row { ts: r.get(0)?, rtt: r.get(1)?, sent: r.get(2)?, lost: r.get(3)? })) }
    /// 刪除一個目標在各個網路的量測紀錄；代號為隨機產生，不會與其他目標同尾
    pub fn forget(&self, id: &str) { self.run("DELETE FROM probe WHERE substr(target, -length(?1))=?1", [id]); }
    pub fn event(&self, level: &str, title: &str, detail: &str) { self.run("INSERT INTO events(ts,level,title,detail) VALUES(?,?,?,?)", params![now(), level, title, detail]); }
    fn event_rows(&self, rest: &str, p: impl rusqlite::Params) -> Vec<Value> { self.all(&format!("SELECT id, ts, level, title, detail FROM events {rest}"), p, |r| Ok(json!({ "id": r.get::<_, i64>(0)?, "ts": r.get::<_, i64>(1)?, "level": r.get::<_, String>(2)?, "title": r.get::<_, String>(3)?, "detail": r.get::<_, Option<String>>(4)?.unwrap_or_default() }))) }
    pub fn events(&self, n: i64) -> Vec<Value> { self.events_before(i64::MAX, n) }
    pub fn events_before(&self, id: i64, n: i64) -> Vec<Value> { self.event_rows("WHERE id<? ORDER BY id DESC LIMIT ?", [id, n]) }
    pub fn events_after(&self, id: i64, n: i64) -> Vec<Value> { self.event_rows("WHERE id>? ORDER BY id LIMIT ?", [id, n]) }
    pub fn events_between(&self, from: i64, to: i64) -> Vec<Value> { self.event_rows("WHERE ts>=? AND ts<=? ORDER BY id", [from, to]) }
    pub fn event_by_id(&self, id: i64) -> Option<Value> { self.event_rows("WHERE id=?", [id]).pop() }
    pub fn get<T: DeserializeOwned>(&self, k: &str) -> Option<(T, i64)> {
        let (s, ts) = self.all("SELECT value, ts FROM kv WHERE key=?", [k], |r| Ok((r.get::<_, String>(0)?, r.get(1)?))).pop()?;
        serde_json::from_str(&s).map_err(|e| crate::log!("略過無法讀取的紀錄 {k}：{e}")).ok().map(|v| (v, ts))
    }
    pub fn set<T: Serialize + ?Sized>(&self, k: &str, v: &T) { if let Ok(s) = serde_json::to_string(v) { self.run("INSERT INTO kv VALUES(?1,?2,?3) ON CONFLICT(key) DO UPDATE SET value=excluded.value, ts=excluded.ts", params![k, s, now()]); } }
    pub fn set_blocklist(&self, rows: &[Listed]) -> Result<()> {
        let mut c = lock(&self.0);
        let t = c.transaction()?;
        t.execute("DELETE FROM blocklist", [])?;
        { let mut s = t.prepare_cached("INSERT INTO blocklist VALUES(?,?,?)")?; for r in rows { s.execute(params![r.domain, r.ym, r.kind])?; } }
        t.commit()
    }
    pub fn find_block(&self, names: &[String]) -> Option<Value> { names.iter().find_map(|n| self.all("SELECT domain, ym, kind FROM blocklist WHERE domain=? ORDER BY ym DESC LIMIT 1", [n], |r| Ok(json!({ "domain": r.get::<_, String>(0)?, "ym": r.get::<_, String>(1)?, "kind": r.get::<_, String>(2)? }))).pop()) }
    pub fn prune(&self, days: i64) {
        let t = now() - days * DAY;
        for x in ["probe", "dns", "svc"] { self.run(&format!("DELETE FROM {x} WHERE ts<?"), [t]); }
        self.run("DELETE FROM events WHERE ts<?", [now() - 365 * DAY]);
    }
    /// 結束前把 WAL 併回主檔
    pub fn checkpoint(&self) { let _ = lock(&self.0).query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(())); }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn baseline_and_history() {
        let db = Db::open(Path::new(":memory:")).unwrap();
        let t = now() - 3_600_000;
        for i in 0..30 { db.add_probes(t + i * 1000, &[("a", Probe { rtt: Some(i as f64), sent: 2, lost: 0 })]); }
        assert_eq!(db.probe_baseline("a"), Baseline { n: 30, value: Some(15.), loss: 0. });
        assert!(!db.history("a", t - 1, 60000).is_empty());
        assert_eq!(db.probe_baseline("none"), Baseline::default());
        db.set("k", &vec![1, 2]);
        assert_eq!(db.get::<Vec<i32>>("k").unwrap().0, [1, 2]);
        db.add_svc(t, &[("s", SvcRow { err: Some("x".into()), ..Default::default() })]);
        assert_eq!(db.svc_bins("s", t - 10, 60_000, 3), [Some(1.), None, None]);
    }
}
