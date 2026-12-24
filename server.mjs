import http from 'node:http';
import { readFileSync, existsSync, readdirSync } from 'node:fs';
import { readFile } from 'node:fs/promises';
import { join, extname } from 'node:path';
import { openDb } from './lib/db.mjs';
import * as P from './lib/probes.mjs';
import * as A from './lib/analyze.mjs';
import * as S from './lib/sources.mjs';
import * as R from './lib/routes.mjs';
import * as V from './lib/services.mjs';
import * as N from './lib/dnspath.mjs';
import * as T from './lib/traffic.mjs';
import * as E from './lib/svcpath.mjs';
import { CAPACITY } from './lib/capacity.mjs';
import { createGate, steady } from './lib/gate.mjs';
import * as B from './lib/blocking.mjs';

const ROOT = import.meta.dirname, HOME = process.env.NETWATCH_HOME || ROOT; // 單一 EXE 版的設定與資料不放在程式資料夾
const cfg = JSON.parse(readFileSync(process.env.NETWATCH_CONFIG ?? join(ROOT, 'config.json'), 'utf8'));
// 私人設定（例如 webhookUrl）放在不進版本庫的 config.local.json，會覆蓋同名項目
if (!process.env.NETWATCH_CONFIG && existsSync(join(HOME, 'config.local.json'))) Object.assign(cfg, JSON.parse(readFileSync(join(HOME, 'config.local.json'), 'utf8')));
const VERSION = JSON.parse(readFileSync(join(ROOT, 'package.json'), 'utf8')).version;
// 官方圖示：檔名即代號，沒有檔案時畫面改用文字標示
const ICON_DIR = join(ROOT, 'public', 'icons');
const ICONS = new Set(existsSync(ICON_DIR) ? readdirSync(ICON_DIR).filter(f => f.endsWith('.png')).map(f => f.slice(0, -4)) : []);
const logo = id => ICONS.has(id) ? id : null;
const db = openDb(process.env.NETWATCH_DB ?? join(HOME, 'data', 'netwatch.db'));
const targets = cfg.regions.flatMap(r => r.targets.map(t => ({ ...t, region: r.id })));
const log = (...a) => console.log(new Date().toLocaleString('zh-TW', { hour12: false }), ...a);

const system = P.systemResolvers();
const resolvers = [
  ...system.filter(ip => !cfg.dns.resolvers.some(r => r.ip === ip)).map(ip => ({ id: `sys-${ip}`, name: '本機設定的 DNS', ip, group: 'system', system: true })),
  ...cfg.dns.resolvers.map(r => ({ ...r, system: system.includes(r.ip) })),
  ...cfg.dns.authoritative.map(r => ({ ...r, group: 'auth' })),
];

const mem = { ips: db.get('ips')?.value ?? {}, resolved: {}, base: new Map(), dnsBase: new Map(), gateway: { ip: null, ok: null }, sources: {}, state: null, routes: db.get('routes')?.value ?? {}, hops: db.get('hops')?.value ?? {} };

// ---------- 通知 ----------
const RANK = { learning: 0, good: 0, warning: 1, serious: 2, critical: 3 };
function emit(level, title, detail) {
  db.event(level, title, detail);
  log(`[${level}] ${title} ${detail ?? ''}`);
  if (cfg.webhookUrl) {
    const body = `${title}\n${detail ?? ''}`;
    fetch(cfg.webhookUrl, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ content: body, text: body }), signal: AbortSignal.timeout(10000) })
      .then(r => r.ok || log('webhook 回應', r.status), e => log('webhook 失敗', e.message));
  }
}

// ---------- 探測 ----------
async function targetIp(t) {
  const age = Date.now() - (mem.resolved[t.id] ?? 0);
  if (!mem.ips[t.id] || age > 600e3) {
    mem.resolved[t.id] = Date.now();
    const ip = await P.resolveHost(t.host);
    if (ip) { mem.ips[t.id] = ip; db.set('ips', mem.ips); } // 解析失敗沿用舊 IP，讓 DNS 問題不會被當成斷線
  }
  return mem.ips[t.id];
}

async function probeRound() {
  const t0 = Date.now();
  const [gw, results] = await Promise.all([
    P.defaultGateway().then(async ip => ({ ip, ok: ip ? await P.ping(ip) : null })),
    Promise.all(targets.map(async t => { const ip = await targetIp(t); return [t, ip ? await P.probeTarget(ip, t.port ?? 443) : { rtt: null, sent: 2, lost: 2 }]; })),
  ]);
  // 電腦睡眠後喚醒會讓整回合假性逾時，直接捨棄
  if (Date.now() - t0 > 60e3) return log('探測回合過久（可能剛從睡眠喚醒），捨棄');
  mem.gateway = gw;
  for (const [t, r] of results) { db.addProbe(t0, t.id, r); if (r.rtt == null) mem.resolved[t.id] = 0; }
  evaluate();
}

async function dnsRound() {
  let t0;
  const rows = await steady(() => { t0 = Date.now(); return Promise.all(resolvers.map(async r => {
    if (r.group !== 'auth') return [r, await P.probeResolver(r.ip, cfg.dns.domains)];
    r.ip ??= await P.resolveHost(r.host);
    return [r, r.ip ? await P.probeAuthoritative(r.ip, r.zone) : { ok: 0, total: 1, ms: null, freshMs: null, hijack: false, failed: [r.zone], bogus: [] }];
  })); }, { onRetry: lag => log(`DNS 量測期間程式卡頓 ${Math.round(lag)} ms，重新量測`) });
  if (Date.now() - t0 > 60e3) return;
  for (const [r, x] of rows) db.addDns(t0, r.id, x);
  evaluate();
}

function baselines() {
  for (const t of targets) mem.base.set(t.id, db.probeBaseline(t.id));
  for (const r of resolvers) mem.dnsBase.set(r.id, db.dnsBaseline(r.id));
}

// ---------- 判讀 ----------
const faultList = () => (mem.sources.faults?.data?.faults ?? []);
// 保留上次結論，重新啟動後不重複通知同一件事
let { level: lastLevel = null, title: lastTitle = null } = db.get('last')?.value ?? {}, pending = null;
function evaluate() {
  // 只看最近的資料，避免重啟後拿停機前的結果來判斷
  const since = Date.now() - cfg.probeIntervalSec * 12e3, dSince = Date.now() - cfg.dnsIntervalSec * 6e3;
  const regions = cfg.regions.map(r => {
    const ts = r.targets.map(t => ({ id: t.id, name: t.name, icon: logo(t.icon), host: t.host, ip: mem.ips[t.id], ...A.evaluateTarget(db.recentProbes(t.id, since), mem.base.get(t.id)) }));
    return { id: r.id, name: r.name, domestic: !!r.domestic, state: A.evaluateRegion(ts.map(t => t.state)), targets: ts };
  });
  const dns = resolvers.map(r => ({ id: r.id, name: r.name, ip: r.ip, group: r.group, icon: logo(r.icon), system: !!r.system, ...A.evaluateDns(db.recentDns(r.id, dSince), mem.dnsBase.get(r.id)) }));
  const faults = faultList().filter(f => !f.domestic);
  const verdict = A.diagnose({ regions, dns, gateway: mem.gateway.ok, faults });
  mem.state = { at: Date.now(), verdict, regions, dns, gateway: mem.gateway };

  // 連續兩次相同結論才記為事件，過濾瞬間抖動
  if (verdict.level === 'learning') return;
  if (verdict.title === lastTitle) { pending = null; return; }
  if (pending !== verdict.title) { pending = verdict.title; return; }
  if (lastLevel !== null || RANK[verdict.level] > 0) emit(verdict.level, verdict.title, verdict.detail);
  lastLevel = verdict.level; lastTitle = verdict.title; pending = null;
  db.set('last', { level: lastLevel, title: lastTitle });
}

// ---------- 路由 ----------
const intl = targets.filter(t => !cfg.regions.find(r => r.id === t.region).domestic);
const ROUTE_MS = (cfg.routeIntervalMin ?? 15) * 60e3;
async function hopInfo(ip) {
  if (!R.isPublic(ip)) return {};
  const c = mem.hops[ip];
  // 快取的是查詢結果，名稱與地點每次重新判讀，改善規則後立即生效
  const read = x => ({ ...x, org: R.orgOf(x.asn, x.org, x.host), ...R.locate(x.host, x.asn) });
  if (c && Date.now() - c.ts < 30 * 864e5) return read(c);
  const x = await R.lookupHop(ip);
  if (x) mem.hops[ip] = x;
  return x || c ? read(x ?? c) : {};
}
let routing = false;
const pathView = p => ({ at: p.at, reached: p.reached, segments: p.segments.map(s => ({ ...s, icon: logo(R.ORG_ICON[s.org]) })) });
const cutCables = () => new Set((mem.sources.faults?.data?.faults ?? []).filter(f => f.kind === 'cut' && f.mapId).map(f => f.mapId));
const cablesFor = x => N.possibleCables(x, mem.sources.cables?.data?.cables ?? [], cutCables());
/** 追蹤一次並附上電信商與地點；斷線而沒有任何公開節點時回傳 null */
async function tracePath(ip, max, owner, passes) {
  const r = await R.trace(ip, max, passes);
  const hops = await Promise.all(r.hops.map(async h => { const i = await hopInfo(h.ip); return { ...h, org: h.ip === ip && owner ? owner : i.org ?? null, city: i.city ?? null, cc: i.cc ?? null, at: i.at ?? null, host: i.host ?? null }; }));
  const pub = hops.filter(h => R.isPublic(h.ip));
  return pub.length ? { ip, reached: r.reached, max: Math.min(30, hops.at(-1).ttl + 4), hops, ...R.summarize(pub) } : null;
}
// ---------- 對外 DNS 的機房與路徑 ----------
const extDns = resolvers.filter(r => r.group !== 'system' || (!r.ip.includes(':') && R.isPublic(r.ip)));
// 業者沒有自報機房時，採用設定檔註明的所在國家
const dnsSite = async r => { const s = await N.findSite(r); return s?.cc || !r.site ? s : { code: null, city: null, cc: r.site, at: null }; };
let dnsPaths = db.get('dnsPaths')?.value ?? {}, dnsRouting = false;
async function dnsPathRound() {
  if (dnsRouting || process.platform !== 'win32' || ROUTE_MS <= 0) return;
  dnsRouting = true;
  try {
    for (const r of extDns) {
      const old = dnsPaths[r.id];
      if (!r.ip || r.ip.includes(':') || (old && !old.site.pending && Date.now() - old.at < ROUTE_MS)) continue;
      const [site, p] = await Promise.all([dnsSite(r), tracePath(r.ip, old?.max ?? 30, r.org)]);
      if (!p) continue;
      const { state, change } = N.updateSite(old?.site, site, Date.now());
      dnsPaths[r.id] = { at: Date.now(), max: p.max, reached: p.reached, segments: p.segments, site: state };
      db.set('dnsPaths', dnsPaths); db.set('hops', mem.hops);
      const at = s => s.city ?? R.COUNTRY[s.cc] ?? s.cc;
      if (change) emit(change.to.cc === 'tw' ? 'good' : 'warning', `${r.name} DNS 改由${at(change.to)}的機房服務`, `原本在${at(change.from)}。${change.to.cc === 'tw' ? '查詢不必再出國。' : '查詢會經過國際線路，回應可能變慢。'}`);
    }
    for (const id of Object.keys(dnsPaths)) if (!extDns.some(r => r.id === id)) delete dnsPaths[id];
  } finally { dnsRouting = false; }
}
async function routeRound() {
  if (routing || process.platform !== 'win32' || ROUTE_MS <= 0) return;
  routing = true;
  try {
    const changed = [];
    for (const t of intl) {
      const ip = mem.ips[t.id], old = mem.routes[t.id];
      // 發現疑似改道時不等下一個週期，盡快複查
      if (!ip || (old && !old.state.pending && Date.now() - old.at < ROUTE_MS)) continue;
      const p = await tracePath(ip, old?.max ?? 30);
      if (!p) continue; // 斷線中，沒有可比對的路徑
      const { hops, segments, sig } = p, { state, change } = R.updateRoute(old?.state, sig);
      mem.routes[t.id] = { at: Date.now(), ip, reached: p.reached, max: p.max, hops, segments, state };
      if (change) changed.push([t, change]);
    }
    for (const id of Object.keys(mem.routes)) if (!intl.some(t => t.id === id)) delete mem.routes[id];
    db.set('routes', mem.routes); db.set('hops', mem.hops);
    if (changed.length) {
      const name = ([t]) => `${cfg.regions.find(r => r.id === t.region).name}（${t.name}）`;
      emit('warning', changed.length === 1 ? `往${name(changed[0])}的路由改變` : `${changed.length} 個海外端點的路由改變`,
        changed.map(c => `${changed.length > 1 ? c[0].name + '：' : ''}原本 ${R.describe(c[1].from)}；現在 ${R.describe(c[1].to)}`).join('。') + '。');
    }
  } finally { routing = false; }
}

// ---------- 常用服務 ----------
const services = cfg.services ?? [], svcSec = cfg.serviceIntervalSec ?? 60;
const gate = createGate();
let official = db.get('official')?.value ?? {}, svcAlerts = db.get('svcAlerts')?.value ?? {}, svcView = [];
function viewServices(alert) {
  const now = Date.now(), since = now - svcSec * 12e3;
  svcView = services.map(s => {
    const rows = db.recentSvc(s.id, since), probe = V.evaluateService(rows, db.svcBaseline(s.id)), o = s.official && official[s.id] && now - official[s.id].at < 30 * 60e3 ? official[s.id] : null, r = rows[0];
    return { id: s.id, name: s.name, icon: logo(s.icon ?? s.id), group: s.group, host: s.host, probe, official: o, officialUrl: s.official?.url ?? null, scope: s.official?.scope ?? null, ...V.combine(probe, o),
      last: r ? { at: r.ts, status: r.status, err: r.err, dns: r.dns, tcp: r.tcp, tls: r.tls, ttfb: r.ttfb, total: r.total } : null, bins: db.svcBins(s.id, now - 864e5, 18e5, 48) };
  });
  if (!alert) return;
  const { alerts, next } = V.diffAlerts(svcAlerts, svcView);
  if (JSON.stringify(next) !== JSON.stringify(svcAlerts)) db.set('svcAlerts', svcAlerts = next);
  for (const a of alerts) emit(a.level, a.title, a.detail);
}
async function serviceRound() {
  const t0 = Date.now(), rows = [];
  // 分批進行，避免同時建立大量連線而干擾延遲量測
  for (let i = 0; i < services.length; i += 7) rows.push(...await gate.heavy(() => Promise.all(services.slice(i, i + 7).map(async s => [s, await V.probeService(s.host, s.path)]))));
  if (Date.now() - t0 > 90e3) return;
  for (const [s, r] of rows) db.addSvc(t0, s.id, r);
  viewServices(true);
}
async function officialRound() { official = await gate.heavy(() => V.fetchOfficial(services)); db.set('official', official); viewServices(false); }

// ---------- 到服務的路徑 ----------
const svcPaths = new Map(), svcBusy = new Map();
let svcQueue = Promise.resolve(), svcWant = null;
/** DNS 與服務共用；代號加上 dns: 避免同名。一次只追蹤一個，結果保留 5 分鐘；連續點選時只追蹤最後一個，排隊中的略過 */
function servicePath(s, fresh) {
  const old = svcPaths.get(s.id);
  svcWant = s.id;
  if (svcBusy.has(s.id)) return svcBusy.get(s.id);
  if (old && !fresh && Date.now() - old.at < 300e3) return Promise.resolve(old);
  const run = svcQueue.then(() => svcWant === s.id ? tracePathTo(s).then(r => { svcPaths.set(s.id, r); return r; }) : { id: s.id, error: '已改為追蹤其他目的地，請重新追蹤' }).finally(() => svcBusy.delete(s.id));
  svcQueue = run.catch(() => {}); svcBusy.set(s.id, run); return run;
}
async function tracePathTo(s) {
  const e = s.dns ? { ip: s.ip } : await E.reach(s.host, s.path);
  if (!e.ip) return { id: s.id, at: Date.now(), host: s.host, error: '查不到位址，可能是 DNS 或本機網路有問題' };
  if (e.blocked) return { id: s.id, at: Date.now(), host: s.host, error: '網域遭 DNS 封鎖，沒有連到真正的服務' };
  const [p, own, dnsAt] = await Promise.all([tracePath(e.ip, 30, s.org, 4), hopInfo(e.ip), s.dns && dnsSite(s)]);
  if (!p) return { id: s.id, at: Date.now(), host: s.host, error: '沒有任何節點回應，請確認網路連線' };
  const rtt = await Promise.all(p.hops.map(h => R.pingMs(h.ip)));
  const name = x => x?.cc ? x.city ?? R.COUNTRY[x.cc] ?? x.cc.toUpperCase() : null, site = s.dns ? (dnsAt?.cc ? dnsAt : null) : E.edgeSite(e.headers ?? {}, own.host) ?? (own.cc ? own : null);
  const place = site && { name: name(site) ?? site.code, cc: site.cc, at: site.at };
  return { id: s.id, at: Date.now(), host: s.host, ip: e.ip, connected: !!e.headers, ...pathView({ ...p, at: Date.now() }), place, org: own.org ?? null, icon: logo(R.ORG_ICON[own.org]),
    hops: p.hops.map((h, i) => ({ ttl: h.ttl, ip: h.ip, host: h.host, org: h.org, icon: logo(R.ORG_ICON[h.org]), place: name(h), cc: h.cc, at: h.at, ms: rtt[i], local: !R.isPublic(h.ip), end: h.ip === e.ip })) };
}

// ---------- 流量 ----------
let usage = db.get('usage')?.value ?? null, usageSaved = 0; const rates = [];
async function usageRound() {
  const c = await T.readCounters(); if (!c) { rates.length = 0; if (usage) usage.rate = null; return; }
  const now = Date.now(); usage = T.addUsage(usage, c, now, new Date(now).toLocaleDateString('sv'));
  if (usage.rate) { rates.push([usage.rate.rx, usage.rate.tx]); if (rates.length > 60) rates.shift(); }
  if (now - usageSaved > 60e3) { usageSaved = now; db.set('usage', usage); }
}
const trafficView = () => { const s = mem.sources.tpix; return { tpix: s?.data ? { ...s.data, page: T.TPIX.page, error: s.error } : null, tpixError: s?.error ?? null, pc: usage ? { rate: usage.rate, rx: usage.rx, tx: usage.tx, from: usage.from, name: usage.name, recent: rates } : null }; };

// ---------- DNS 封鎖 ----------
const platforms = cfg.blocking?.platforms ?? [], checkers = [...cfg.dns.resolvers, ...(cfg.blocking?.extraResolvers ?? [])];
let blocks = db.get('blocks')?.value ?? {}, blockView = { at: null, platforms: [] }, checking = 0;
async function blockRound() {
  const round = await B.checkPlatforms(platforms, checkers.filter(r => r.group === 'tw')), now = Date.now();
  const { next, alerts } = B.updateBlocks(blocks, round, now);
  if (JSON.stringify(next) !== JSON.stringify(blocks)) db.set('blocks', blocks = next);
  blockView = { at: now, platforms: round.map(p => ({ ...p, icon: logo(p.icon), since: blocks[p.domain]?.since ?? null, state: blocks[p.domain] ? 'down' : p.answered ? 'ok' : 'learning' })) };
  for (const a of alerts) emit(a.level, a.title, a.detail);
}
const refreshList = () => refresh('blocklist', async () => { const rows = await B.fetchList(); db.setBlocklist(rows); return B.listStats(rows, platforms); });

// ---------- 外部來源 ----------
const EXTRA_REGIONS = { 'APCN-2': ['jp', 'kr', 'cn', 'hk', 'sg'] }; // 地圖已移除的舊海纜
async function refresh(key, fn, after) {
  const cached = mem.sources[key] ??= (() => { const c = db.get(`src:${key}`); return c ? { data: c.value, ts: c.ts, error: null } : { data: null, ts: null, error: null }; })();
  try {
    const data = await fn();
    after?.(cached.data, data);
    mem.sources[key] = { data, ts: Date.now(), error: null };
    db.set(`src:${key}`, data);
  } catch (e) {
    mem.sources[key] = { ...cached, error: e.name === 'TimeoutError' ? '連線逾時' : e.message };
    log(`來源 ${key} 更新失敗：`, e.message);
  }
}
const cableById = id => mem.sources.cables?.data?.cables.find(c => c.id === id);
async function refreshFaults() {
  await refresh('faults', async () => {
    const d = await S.fetchFaults();
    for (const f of d.faults) {
      const c = cableById(f.mapId);
      f.at = S.locateFault(f.detail, c?.lines, S.segmentFilter(f.name));
      f.regions = f.domestic ? [] : c?.regions ?? EXTRA_REGIONS[f.code] ?? [];
    }
    return d;
  }, (prev, next) => {
    if (!prev) return;
    const d = S.diffFaults(prev.faults, next.faults);
    for (const f of d.added) emit('serious', `新增海纜障礙：${f.name}`, `${f.since} ${f.detail}。預計修復：${f.etaText}`);
    for (const f of d.removed) emit('good', `海纜障礙已自官方清單移除：${f.name}`, `${f.since} ${f.detail}`);
    for (const f of d.changed) emit('warning', `預計修復日期變更：${f.name}`, `${f.was} 改為 ${f.etaText}（${f.detail}）`);
  });
}

function repeat(fn, sec) {
  const run = async () => { try { await fn(); } catch (e) { log('排程錯誤：', e); } setTimeout(run, sec * 1000).unref?.(); };
  return run();
}

// ---------- HTTP ----------
const MIME = { '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css', '.json': 'application/json', '.svg': 'image/svg+xml', '.png': 'image/png' };
const FILES = new Set(['index.html', 'app.js', 'globe.js', 'cablepath.js', 'style.css', 'land.json', 'icon.svg', ...[...ICONS].map(i => `icons/${i}.png`)]);
let tracing = false;
const loopback = ['127.0.0.1', 'localhost', '::1'].includes(cfg.host);

const server = http.createServer(async (req, res) => {
  const json = (code, o) => { res.writeHead(code, { 'content-type': 'application/json; charset=utf-8', 'cache-control': 'no-store' }); res.end(JSON.stringify(o)); };
  try {
    const url = new URL(req.url, 'http://x');
    // 防 DNS rebinding 與跨站請求
    if (loopback && !/^(127\.0\.0\.1|localhost|\[::1\])(:\d+)?$/.test(req.headers.host ?? '')) return json(403, { error: 'host' });
    if (req.method === 'POST' && req.headers.origin !== `http://${req.headers.host}`) return json(403, { error: 'origin' });

    if (url.pathname === '/api/state') {
      const src = k => { const s = mem.sources[k]; return { ts: s?.ts ?? null, error: s?.error ?? null }; };
      return json(200, {
        ...mem.state, version: VERSION, now: Date.now(), interval: cfg.probeIntervalSec, events: db.events(),
        faults: mem.sources.faults?.data ?? null, maintenance: mem.sources.maintenance?.data ?? null, ioda: mem.sources.ioda?.data ?? null,
        routes: Object.fromEntries(intl.filter(t => mem.routes[t.id]).map(t => { const { segments, state: s } = mem.routes[t.id]; return [t.id, { ...pathView(mem.routes[t.id]), cables: cablesFor({ segments, dest: t.region }), since: s.since, multi: s.multi, pending: !!s.pending, changes: s.changes.slice(0, 5).map(c => ({ at: c.at, from: R.describe(c.from), to: R.describe(c.to) })) }]; })),
        blocking: { ...blockView, list: mem.sources.blocklist?.data ?? null, listSrc: src('blocklist') },
        dnsPaths: extDns.map(r => { const p = dnsPaths[r.id], place = p?.site.site ?? null; return { id: r.id, name: r.name, icon: logo(r.icon), ip: r.ip, ...(p ? { ...pathView(p), place: place && { ...place, name: place.city ?? R.COUNTRY[place.cc] ?? place.cc }, pending: !!p.site.pending, cables: cablesFor({ segments: p.segments, place }) } : { at: null }) }; }),
        traffic: trafficView(),
        services: svcView, localFault: V.localFault(svcView),
        cables: (mem.sources.cables?.data?.cables ?? []).filter(c => c.tw).map(({ lines, ...c }) => ({ ...c, cap: CAPACITY[c.id] ?? null })),
        sources: { faults: src('faults'), maintenance: src('maintenance'), ioda: src('ioda'), cables: src('cables') }, urls: S.URLS,
      });
    }
    if (url.pathname === '/api/history') {
      const h = Math.min(720, Math.max(1, +url.searchParams.get('hours') || 6));
      const bucket = Math.max(cfg.probeIntervalSec * 1000, Math.round(h * 3600e3 / 180));
      const since = Date.now() - h * 3600e3;
      return json(200, { since, bucket, series: Object.fromEntries(targets.map(t => [t.id, db.history(t.id, since, bucket)])) });
    }
    if (url.pathname === '/api/map') { const d = mem.sources.cables?.data ?? { cables: [], landings: [] }; return json(200, { ...d, landings: d.landings.map(l => ({ ...l, region: S.landingRegion(l) })) }); }
    if (url.pathname === '/api/dnscheck' && req.method === 'POST') {
      const d = B.cleanDomain(url.searchParams.get('domain'));
      if (!d) return json(400, { error: '請輸入正確的網域，例如 example.com' });
      if (checking >= 3) return json(429, { error: '查詢太頻繁，請稍候' });
      checking++;
      try { return json(200, { ...await B.checkDomain(d, checkers), listed: db.findBlock(B.parents(d)) }); } finally { checking--; }
    }
    if (url.pathname === '/api/svcpath' && req.method === 'POST') {
      const id = url.searchParams.get('id') ?? '', d = id.startsWith('dns:') && extDns.find(x => x.id === id.slice(4)), s = d ? { ...d, id, dns: true } : services.find(x => x.id === id);
      if (!s) return json(404, { error: '找不到目的地' });
      if (process.platform !== 'win32') return json(501, { error: '路由追蹤目前只支援 Windows' });
      const r = await servicePath(s, url.searchParams.has('fresh'));
      return json(200, r.error ? r : { ...r, cables: cablesFor(r) });
    }
    if (url.pathname === '/api/trace' && req.method === 'POST') {
      const t = targets.find(x => x.id === url.searchParams.get('id'));
      if (!t || !mem.ips[t.id]) return json(404, { error: '找不到端點' });
      if (process.platform !== 'win32') return json(501, { error: '路由追蹤目前只支援 Windows' });
      if (tracing) return json(429, { error: '已有路由追蹤進行中，請稍候' });
      tracing = true;
      try { return json(200, { ip: mem.ips[t.id], hops: await P.traceroute(mem.ips[t.id]) }); } finally { tracing = false; }
    }
    const f = url.pathname === '/' ? 'index.html' : url.pathname.slice(1);
    if (!FILES.has(f)) return json(404, { error: 'not found' });
    const body = await readFile(join(ROOT, 'public', f));
    res.writeHead(200, { 'content-type': `${MIME[extname(f)]}; charset=utf-8`, 'cache-control': f.startsWith('icons/') ? 'max-age=86400' : 'no-cache', 'x-content-type-options': 'nosniff', 'content-security-policy': "default-src 'self'; style-src 'self' 'unsafe-inline'" });
    res.end(body);
  } catch (e) { log('HTTP 錯誤', e); if (!res.headersSent) json(500, { error: 'internal' }); else res.end(); }
});
server.on('error', e => { console.error(e.code === 'EADDRINUSE' ? `連接埠 ${cfg.port} 已被使用。NetWatch 可能已在執行，或請修改 config.json 的 port。` : e); process.exit(1); });
server.listen(cfg.port, cfg.host, () => log(`NetWatch v${VERSION} 執行中：http://${cfg.host}:${cfg.port}`));

for (const k of ['cables', 'faults', 'maintenance', 'ioda', 'blocklist', 'tpix']) { const c = db.get(`src:${k}`); if (c) mem.sources[k] = { data: c.value, ts: c.ts, error: null }; }
baselines();
evaluate();
setInterval(baselines, 120e3);
setInterval(() => db.prune(cfg.retentionDays), 6 * 3600e3);
repeat(gate.light(probeRound), cfg.probeIntervalSec);
repeat(gate.light(dnsRound), cfg.dnsIntervalSec);
// 首次使用 TLS 的初始化會占住主執行緒，因此等第一輪量測做完才開始
const later = fn => setTimeout(fn, 4000);
if (services.length) { viewServices(false); later(() => { repeat(serviceRound, svcSec); repeat(officialRound, 300); }); }
if (platforms.length) repeat(blockRound, cfg.blocking.intervalSec ?? 180);
// 清單約 12 MB，每天只抓一次；失敗時每小時重試
setTimeout(() => repeat(async () => { const s = mem.sources.blocklist; if (!s?.data || Date.now() - s.ts > 864e5) await refreshList(); }, 3600), 15e3);
setTimeout(() => { repeat(routeRound, 180); repeat(dnsPathRound, 180); }, 8000); // 等端點位址解析完成
later(() => { repeat(() => refresh('ioda', S.fetchIoda), 600); repeat(() => refresh('maintenance', S.fetchMaintenance), 1800); });
// 障礙定位需要海纜路線，因此先取得地圖
later(async () => {
  if (!mem.sources.cables?.data?.cables.some(c => c.tw && c.length) || Date.now() - mem.sources.cables.ts > 7 * 864e5) await refresh('cables', S.fetchCables);
  repeat(refreshFaults, 1800);
  setInterval(() => refresh('cables', S.fetchCables), 7 * 864e5);
});
if (process.platform === 'win32') repeat(usageRound, 10);
later(() => repeat(() => refresh('tpix', T.fetchTpix), 300));
const stop = () => { if (usage) db.set('usage', usage); db.close(); process.exit(0); };
for (const s of ['SIGINT', 'SIGTERM']) process.on(s, stop);
if (process.env.NETWATCH_PARENT) process.stdin.on('end', stop).on('error', stop).resume(); // 桌面應用結束時一併結束
