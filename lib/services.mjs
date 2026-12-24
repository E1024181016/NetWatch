import https from 'node:https';
import { BLOCK_IPS } from './blocking.mjs';
import { median, MIN_BASELINE } from './analyze.mjs';

const STAGE = { dns: 'DNS 解析', tcp: '建立連線', tls: '加密交握', ttfb: '等待回應' };

/** 全新連線量測四個階段。403/404/429 代表伺服器有在運作（多半是擋自動程式），只有 5xx 與連線失敗算異常 */
export function probeService(host, path = '/', timeout = 8000) {
  return new Promise(resolve => {
    const t0 = performance.now(), t = {}; let stage = 'dns', done = false;
    const lap = k => { t[k] = performance.now() - t0 - Object.values(t).reduce((a, b) => a + b, 0); };
    const finish = r => { if (done) return; done = true; clearTimeout(timer); req.destroy(); resolve({ ok: !r.err, status: r.status ?? null, err: r.err ?? null, total: r.err ? null : performance.now() - t0, dns: t.dns ?? null, tcp: t.tcp ?? null, tls: t.tls ?? null, ttfb: t.ttfb ?? null }); };
    const req = https.get({ host, path, agent: false, headers: { 'user-agent': 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) NetWatch/1.0', accept: 'text/html,*/*' } });
    const timer = setTimeout(() => finish({ err: `${STAGE[stage]}逾時` }), timeout);
    req.on('socket', s => {
      s.once('lookup', (e, ip) => { if (BLOCK_IPS.has(ip)) return finish({ err: '網域遭 DNS 封鎖' }); if (!e) { lap('dns'); stage = 'tcp'; } });
      s.once('connect', () => { lap('tcp'); stage = 'tls'; });
      s.once('secureConnect', () => { lap('tls'); stage = 'ttfb'; });
    });
    req.on('response', r => { lap('ttfb'); finish(r.statusCode >= 500 ? { status: r.statusCode, err: `伺服器錯誤 ${r.statusCode}` } : { status: r.statusCode }); });
    req.on('error', e => finish({ err: `${STAGE[stage]}失敗${e.code ? `（${e.code}）` : ''}` }));
  });
}

/** rows：由新到舊 */
export function evaluateService(rows, baseline) {
  if (!rows.length) return { state: 'learning', ms: null };
  const ms = median(rows.slice(0, 5).map(r => r.total)), base = baseline?.n >= MIN_BASELINE ? baseline.value : null, out = { ms, baseline: base };
  if (rows.length >= 3 && rows.slice(0, 3).every(r => r.err)) return { ...out, state: 'down', reason: rows[0].err };
  const bad = rows.slice(0, 10).filter(r => r.err);
  if (bad.length >= 3) return { ...out, state: 'degraded', reason: `最近 ${Math.min(10, rows.length)} 次有 ${bad.length} 次失敗` };
  if (base != null && ms != null && ms > base * 3 && ms > base + 1000) return { ...out, state: 'degraded', reason: `回應 ${(ms / 1000).toFixed(1)} 秒，平時 ${(base / 1000).toFixed(1)} 秒` };
  return { ...out, state: 'ok' };
}

// ---------- 官方公告：統一成 {level: none|minor|major, items: []} ----------
async function json(url) {
  const r = await fetch(url, { headers: { 'user-agent': 'NetWatch/1.0 (local connectivity monitor)' }, signal: AbortSignal.timeout(15000) });
  if (!r.ok) throw new Error(`HTTP ${r.status}`);
  return r.json();
}
export function parseStatuspage(j) {
  if (!j?.status?.indicator) throw new Error('格式已變更');
  const level = { none: 'none', maintenance: 'none', minor: 'minor', major: 'major', critical: 'major' }[j.status.indicator] ?? 'minor';
  const items = (j.incidents ?? []).filter(i => i.status !== 'resolved' && i.status !== 'postmortem').map(i => i.name);
  if (!items.length && level !== 'none') items.push(...(j.components ?? []).filter(c => !c.group && !['operational', 'under_maintenance'].includes(c.status)).map(c => c.name));
  return { level, items: items.slice(0, 5) };
}
export function parseMeta(j, orgs) {
  const mine = Array.isArray(j) ? j.filter(o => orgs.includes(o.id)) : [];
  if (!mine.length) throw new Error('格式已變更');
  const bad = mine.flatMap(o => (o.services ?? []).filter(s => s.status && !/no known issues|resolved/i.test(s.status)).map(s => ({ name: s.name === 'Platform Status' ? o.name : `${o.name}：${s.name}`, status: s.status })));
  return { level: !bad.length ? 'none' : bad.some(b => /high|major/i.test(b.status)) ? 'major' : 'minor', items: bad.map(b => `${b.name}（${b.status}）`).slice(0, 5) };
}
export function parseGoogle(j, product) {
  if (!Array.isArray(j)) throw new Error('格式已變更');
  const open = j.filter(i => !i.end && (i.service_name === product || i.affected_products?.some(p => p.title === product)));
  return { level: !open.length ? 'none' : open.some(i => i.status_impact === 'SERVICE_OUTAGE') ? 'major' : 'minor', items: open.map(i => (i.external_desc ?? '').replace(/[*#\n]+/g, ' ').trim().slice(0, 140)) };
}
export async function fetchOfficial(services) {
  const cache = new Map(), get = u => cache.get(u) ?? cache.set(u, json(u)).get(u);
  return Object.fromEntries(await Promise.all(services.filter(s => s.official).map(async s => {
    const o = s.official;
    try {
      const r = o.type === 'meta' ? parseMeta(await get('https://metastatus.com/data/orgs.json'), o.orgs)
        : o.type === 'google' ? parseGoogle(await get('https://www.google.com/appsstatus/dashboard/incidents.json'), o.product)
        : parseStatuspage(await get(`${o.url}/api/v2/summary.json`));
      return [s.id, { ...r, at: Date.now() }];
    } catch (e) { return [s.id, { level: 'unknown', items: [], error: e.name === 'TimeoutError' ? '連線逾時' : e.message, at: Date.now() }]; }
  })));
}

/** 實測為主、官方為輔 */
export function combine(probe, official) {
  const o = official?.level;
  if (probe.state === 'down') return { state: 'down', label: o === 'major' || o === 'minor' ? '障礙，官方已通報' : '從這裡連不上' };
  if (o === 'major') return { state: 'degraded', label: '官方通報障礙' };
  if (probe.state === 'degraded') return { state: 'degraded', label: '連線不穩或變慢' };
  if (o === 'minor') return { state: 'partial', label: '官方通報局部問題' };
  return probe.state === 'learning' ? { state: 'learning', label: '首次量測中' } : { state: 'ok', label: '可連線' };
}
/** 半數以上同時連不上，是自己的網路問題，不逐一通報服務障礙 */
export const localFault = list => list.length >= 4 && list.filter(s => s.probe.state === 'down').length > list.length / 2;

export function diffAlerts(prev, list) {
  if (localFault(list)) return { alerts: [], next: prev };
  const next = { ...prev }, alerts = [];
  for (const s of list) {
    const bad = s.state === 'down' || (s.state === 'degraded' && s.official?.level === 'major');
    const key = bad ? s.state : null;
    if (bad && prev[s.id] !== key) alerts.push({ level: s.state === 'down' ? 'critical' : 'serious', title: `${s.name}：${s.label}`, detail: [s.probe.reason && `實測：${s.probe.reason}`, s.official?.items?.length && `官方：${s.official.items.join('；')}`].filter(Boolean).join('。') });
    const well = ['ok', 'partial'].includes(s.state); // 仍不穩定時不宣稱恢復
    if (well && prev[s.id]) alerts.push({ level: 'good', title: `${s.name} 已恢復`, detail: s.state === 'ok' ? '' : s.label });
    if (bad) next[s.id] = key; else if (well) delete next[s.id];
  }
  return { alerts, next };
}
