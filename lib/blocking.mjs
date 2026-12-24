import { randomBytes } from 'node:crypto';
import { dnsQuery } from './probes.mjs';

/** TWNIC DNS RPZ 的封鎖頁位址：解析到這裡就代表網域被停止解析 */
export const BLOCK_IPS = new Set(['182.173.0.181']);
export const LIST_URL = 'https://opdadm.moi.gov.tw/api/v1/no-auth/resource/api/dataset/29E8E643-88ED-4952-B21E-BD42A3B7108C/resource/D25B430C-5290-4FD4-B009-D142BDBD1042/download';

/** 接受網址或網域，回傳 ASCII 網域；不合法回傳 null */
export function cleanDomain(input) {
  const s = String(input ?? '').trim(); if (!s || s.length > 2000) return null;
  let h; try { h = new URL(/^[a-z][a-z0-9+.-]*:\/\//i.test(s) ? s : `http://${s}`).hostname; } catch { return null; }
  h = h.replace(/\.$/, '').toLowerCase();
  return h.length <= 253 && /^([a-z0-9_]([a-z0-9_-]{0,61}[a-z0-9_])?\.)+[a-z][a-z0-9-]*[a-z0-9]$/.test(h) ? h : null;
}
export const classify = r => r.a?.some(ip => BLOCK_IPS.has(ip)) ? 'blocked' : r.status === 'NOERROR' ? (r.a.length ? 'ok' : 'empty') : r.status === 'NXDOMAIN' ? 'nx' : 'fail';

/** rows: [{group: tw|global, result}] */
export function judge(rows) {
  const tw = rows.filter(r => r.group === 'tw'), gl = rows.filter(r => r.group === 'global'), n = (l, k) => l.filter(r => r.result === k).length;
  const blocked = n(tw, 'blocked'), alive = tw.filter(r => r.result !== 'fail').length;
  if (blocked) return { state: 'blocked', text: blocked === alive ? '台灣的 DNS 封鎖了這個網域' : `台灣 ${alive} 台 DNS 中有 ${blocked} 台封鎖這個網域` };
  if (!alive || gl.every(r => r.result === 'fail')) return { state: 'unknown', text: 'DNS 沒有回應，無法判斷' };
  if (n(gl, 'ok') && !n(tw, 'ok')) return { state: 'differs', text: '國外查得到、台灣查不到，但沒有導向已知的封鎖位址，原因不明' };
  if (!n(gl, 'ok') && !n(tw, 'ok')) return { state: 'none', text: n(gl, 'nx') || n(tw, 'nx') ? '這個網域不存在，國內外都查不到' : '沒有被封鎖。這個網域本身沒有 IPv4 位址，國內外結果一致' };
  return { state: 'ok', text: '沒有被封鎖，國內外都查得到' };
}
export async function checkDomain(domain, resolvers, query = dnsQuery) {
  const rows = await Promise.all(resolvers.map(async r => { const x = await query(r.ip, domain); return { name: r.name, icon: r.icon ?? null, ip: r.ip, group: r.group, result: classify(x), a: (x.a ?? []).slice(0, 3) }; }));
  return { domain, rows, ...judge(rows) };
}

/** 主網域與隨機子網域都查：整個網域被封時，連不存在的子網域也會導向封鎖位址 */
export async function checkPlatforms(platforms, resolvers, query = dnsQuery) {
  const out = [];
  for (const p of platforms) {
    const names = [p.domain, `nw${randomBytes(5).toString('hex')}.${p.domain}`];
    const rs = await Promise.all(resolvers.map(async r => ({ name: r.name, res: (await Promise.all(names.map(n => query(r.ip, n)))).map(classify) })));
    out.push({ ...p, by: rs.filter(r => r.res.includes('blocked')).map(r => r.name), answered: rs.filter(r => r.res.some(x => x !== 'fail')).length, total: rs.length });
  }
  return out;
}
/** 封鎖立即通知；解除需連續兩回合都乾淨，因為同一位址背後的多台伺服器不會同時更新 */
export function updateBlocks(prev, round, now) {
  const next = { ...prev }, alerts = [];
  for (const p of round) {
    const was = prev[p.domain];
    if (p.by.length) {
      if (!was) alerts.push({ level: 'critical', title: `共用平台遭 DNS 封鎖：${p.name}`, detail: `${p.domain} 在${p.by.join('、')}被導向封鎖位址，使用這個平台的網站與 App 可能打不開。` });
      next[p.domain] = { since: was?.since ?? now, clean: 0 };
    } else if (was && p.answered === p.total) {
      if (was.clean >= 1) { delete next[p.domain]; alerts.push({ level: 'good', title: `DNS 封鎖已解除：${p.name}`, detail: `${p.domain} 恢復正常解析，偵測到的封鎖時間約 ${Math.max(1, Math.round((now - was.since) / 60e3))} 分鐘。` }); }
      else next[p.domain] = { ...was, clean: 1 };
    }
  }
  return { next, alerts };
}

// ---------- 警政署公開清單 ----------
export function parseList(csv) {
  const [head, ...lines] = csv.replace(/^\ufeff/, '').split(/\r?\n/);
  if (!/^"?民國年月"?,"?網域"?,"?網站性質"?/.test(head)) throw new Error('清單格式已變更');
  const rows = [];
  for (const l of lines) { const [ym, d, kind] = l.split(',').map(x => x.replace(/^"|"$/g, '').trim()); if (/^\d{5}$/.test(ym) && d) rows.push({ ym, domain: d.toLowerCase(), kind: kind ?? '' }); }
  if (rows.length < 1000) throw new Error('清單內容異常');
  return rows;
}
export function listStats(rows, platforms) {
  const months = {}; for (const r of rows) months[r.ym] = (months[r.ym] ?? 0) + 1;
  const shared = new Set(platforms.map(p => p.domain)), last = Object.keys(months).sort().at(-1);
  return { total: rows.length, last, lastCount: months[last], first: Object.keys(months).sort()[0], shared: [...new Set(rows.filter(r => shared.has(r.domain)).map(r => r.domain))] };
}
export async function fetchList() {
  const r = await fetch(LIST_URL, { headers: { 'user-agent': 'NetWatch/1.0 (local connectivity monitor)' }, signal: AbortSignal.timeout(90e3) });
  if (!r.ok) throw new Error(`HTTP ${r.status}`);
  return parseList(await r.text());
}
/** a.b.example.com → 自己與各層上層網域 */
export const parents = d => { const p = d.split('.'); return p.slice(0, -1).map((_, i) => p.slice(i).join('.')); };
