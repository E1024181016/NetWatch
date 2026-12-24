import { DatabaseSync } from 'node:sqlite';
import { mkdirSync } from 'node:fs';
import { dirname } from 'node:path';

export function openDb(file) {
  if (file !== ':memory:') mkdirSync(dirname(file), { recursive: true });
  const db = new DatabaseSync(file);
  db.exec(`PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;
    CREATE TABLE IF NOT EXISTS probe(ts INTEGER, target TEXT, rtt REAL, sent INTEGER, lost INTEGER);
    CREATE INDEX IF NOT EXISTS probe_i ON probe(target, ts);
    CREATE TABLE IF NOT EXISTS dns(ts INTEGER, resolver TEXT, ok INTEGER, total INTEGER, ms REAL, fresh REAL, hijack INTEGER, failed TEXT, bogus TEXT);
    CREATE INDEX IF NOT EXISTS dns_i ON dns(resolver, ts);
    CREATE TABLE IF NOT EXISTS svc(ts INTEGER, id TEXT, status INTEGER, err TEXT, total REAL, dns REAL, tcp REAL, tls REAL, ttfb REAL);
    CREATE INDEX IF NOT EXISTS svc_i ON svc(id, ts);
    CREATE TABLE IF NOT EXISTS blocklist(domain TEXT, ym TEXT, kind TEXT);
    CREATE INDEX IF NOT EXISTS blocklist_i ON blocklist(domain);
    CREATE TABLE IF NOT EXISTS events(id INTEGER PRIMARY KEY, ts INTEGER, level TEXT, title TEXT, detail TEXT);
    CREATE TABLE IF NOT EXISTS kv(key TEXT PRIMARY KEY, value TEXT, ts INTEGER);`);
  const q = {
    addProbe: db.prepare('INSERT INTO probe VALUES(?,?,?,?,?)'),
    addDns: db.prepare('INSERT INTO dns VALUES(?,?,?,?,?,?,?,?,?)'),
    probes: db.prepare('SELECT ts, rtt, sent, lost FROM probe WHERE target=? AND ts>? ORDER BY ts DESC LIMIT 10'),
    dns: db.prepare('SELECT * FROM dns WHERE resolver=? AND ts>? ORDER BY ts DESC LIMIT 5'),
    addSvc: db.prepare('INSERT INTO svc VALUES(?,?,?,?,?,?,?,?,?)'),
    svc: db.prepare('SELECT * FROM svc WHERE id=? AND ts>? ORDER BY ts DESC LIMIT 10'),
    svcBins: db.prepare('SELECT CAST((ts-?)/? AS INTEGER) AS b, AVG(err IS NOT NULL) AS bad FROM svc WHERE id=? AND ts>? GROUP BY b'),
    addBlock: db.prepare('INSERT INTO blocklist VALUES(?,?,?)'),
    findBlock: db.prepare('SELECT * FROM blocklist WHERE domain=? ORDER BY ym DESC LIMIT 1'),
    addEvent: db.prepare('INSERT INTO events(ts,level,title,detail) VALUES(?,?,?,?)'),
    events: db.prepare('SELECT * FROM events ORDER BY id DESC LIMIT ?'),
    get: db.prepare('SELECT value, ts FROM kv WHERE key=?'),
    set: db.prepare('INSERT INTO kv VALUES(?,?,?) ON CONFLICT(key) DO UPDATE SET value=excluded.value, ts=excluded.ts'),
    hist: db.prepare('SELECT target, CAST(ts/? AS INTEGER)*? AS t, AVG(rtt) AS rtt, 1.0*SUM(lost)/SUM(sent) AS loss FROM probe WHERE target=? AND ts>? GROUP BY t ORDER BY t'),
  };
  const baseline = (table, col, key, id) => {
    const n = Date.now(), from = n - 7 * 864e5, to = n - 5 * 60e3;
    const where = `${key}=? AND ts>? AND ts<? AND ${col} IS NOT NULL`;
    const c = db.prepare(`SELECT COUNT(*) AS c FROM ${table} WHERE ${where}`).get(id, from, to).c;
    if (!c) return { n: 0, value: null };
    return { n: c, value: db.prepare(`SELECT ${col} AS v FROM ${table} WHERE ${where} ORDER BY ${col} LIMIT 1 OFFSET ?`).get(id, from, to, c >> 1).v };
  };
  return {
    addProbe: (ts, id, r) => q.addProbe.run(ts, id, r.rtt, r.sent, r.lost),
    addDns: (ts, id, r) => q.addDns.run(ts, id, r.ok, r.total, r.ms, r.freshMs, +r.hijack, JSON.stringify(r.failed), JSON.stringify(r.bogus)),
    recentProbes: (id, since) => q.probes.all(id, since),
    recentDns: (id, since) => q.dns.all(id, since).map(r => ({ ...r, freshMs: r.fresh, hijack: !!r.hijack, failed: JSON.parse(r.failed), bogus: JSON.parse(r.bogus) })),
    probeBaseline: id => {
      const n = Date.now(), l = db.prepare('SELECT 1.0*SUM(lost)/SUM(sent) AS v FROM probe WHERE target=? AND ts>? AND ts<?').get(id, n - 7 * 864e5, n - 5 * 60e3).v;
      return { ...baseline('probe', 'rtt', 'target', id), loss: l ?? 0 };
    },
    dnsBaseline: id => baseline('dns', 'ms', 'resolver', id),
    setBlocklist: rows => { db.exec('BEGIN'); try { db.exec('DELETE FROM blocklist'); for (const r of rows) q.addBlock.run(r.domain, r.ym, r.kind); db.exec('COMMIT'); } catch (e) { db.exec('ROLLBACK'); throw e; } },
    findBlock: names => { for (const n of names) { const r = q.findBlock.get(n); if (r) return { ...r }; } return null; },
    addSvc: (ts, id, r) => q.addSvc.run(ts, id, r.status, r.err, r.total, r.dns, r.tcp, r.tls, r.ttfb),
    recentSvc: (id, since) => q.svc.all(id, since),
    svcBaseline: id => baseline('svc', 'total', 'id', id),
    svcBins: (id, since, size, n) => { const a = Array(n).fill(null); for (const r of q.svcBins.all(since, size, id, since)) if (r.b >= 0 && r.b < n) a[r.b] = Math.round(r.bad * 100) / 100; return a; },
    history: (id, since, bucket) => q.hist.all(bucket, bucket, id, since).map(r => [r.t, r.rtt == null ? null : Math.round(r.rtt * 10) / 10, Math.round(r.loss * 100) / 100]),
    event: (level, title, detail = '') => q.addEvent.run(Date.now(), level, title, detail),
    events: (n = 60) => q.events.all(n),
    get: k => { const r = q.get.get(k); return r ? { value: JSON.parse(r.value), ts: r.ts } : null; },
    set: (k, v) => q.set.run(k, JSON.stringify(v), Date.now()),
    prune: days => { const t = Date.now() - days * 864e5; for (const x of ['probe', 'dns', 'svc']) db.prepare(`DELETE FROM ${x} WHERE ts<?`).run(t); db.prepare('DELETE FROM events WHERE ts<?').run(Date.now() - 365 * 864e5); },
    close: () => db.close(),
  };
}
