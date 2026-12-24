import dgram from 'node:dgram';
import dns from 'node:dns';
import { randomInt } from 'node:crypto';
import { encodeQuery } from './probes.mjs';
import { placeOf } from './routes.mjs';

/** 解出 TXT 紀錄；cls 3 為 CHAOS，DNS 業者用它回報實際服務的機房（RFC 4892） */
export function parseTxt(buf) {
  if (buf.length < 12 || !(buf[2] & 0x80)) return null;
  if (buf[3] & 15) return [];
  const skip = o => { for (;;) { const l = buf[o]; if (l === undefined) throw new RangeError(); if (!l) return o + 1; if ((l & 0xc0) === 0xc0) return o + 2; o += l + 1; } };
  try {
    let o = 12; const out = [];
    for (let i = buf.readUInt16BE(4); i > 0; i--) o = skip(o) + 4;
    for (let i = buf.readUInt16BE(6); i > 0; i--) {
      o = skip(o); const type = buf.readUInt16BE(o), end = o + 10 + buf.readUInt16BE(o + 8); let p = o + 10, s = '';
      if (end > buf.length) break;
      if (type === 16) { while (p < end) { s += buf.toString('latin1', p + 1, Math.min(end, p + 1 + buf[p])); p += buf[p] + 1; } out.push(s); }
      o = end;
    }
    return out;
  } catch { return []; }
}
function txt(ip, name, cls = 3, timeout = 2500) {
  return new Promise(done => {
    const id = randomInt(65536), q = encodeQuery(id, name, 16, cls === 1), s = dgram.createSocket('udp4'); q.writeUInt16BE(cls, q.length - 2);
    let over = false; const end = r => { if (over) return; over = true; clearTimeout(t); s.close(); done(r); }, t = setTimeout(() => end(null), timeout);
    s.on('error', () => end(null)); s.on('message', m => { if (m.length > 2 && m.readUInt16BE(0) === id) end(parseTxt(m)); });
    s.connect(53, ip, e => e ? end(null) : s.send(q));
  });
}

/** 由機房代號找出城市，例如 tpe03、ns1.tw-tpe.k.ripe.net、nnn1-jptyo-1b、res725.qsin6 */
export function siteOf(raw) {
  if (!raw) return null;
  const s = raw.toLowerCase();
  if (/twix|tpix/.test(s)) return { code: raw, city: null, cc: 'tw', at: null }; // 台灣的網際網路交換中心
  for (const part of s.split(/[^a-z0-9]+/)) {
    const t = part.replace(/\d+$/, '');
    const p = /^[a-z]{3}$/.test(t) ? placeOf(t) : /^q[a-z]{3}$/.test(t) ? placeOf(t.slice(1)) : /^[a-z]{5}$/.test(t) ? (x => x?.cc === t.slice(0, 2) ? x : null)(placeOf(t.slice(2))) : null;
    if (p) return { code: raw, ...p };
  }
  return { code: raw, city: null, cc: null, at: null };
}
const num = ip => ip.split('.').reduce((a, b) => a * 256 + +b, 0);
export function findRange(table, ip) {
  const n = num(ip);
  for (const [, net, bits, code] of table.matchAll(/(\d+\.\d+\.\d+\.\d+)\/(\d+) ([a-z]{3})\b/g)) { const size = 2 ** (32 - bits); if (Math.floor(n / size) === Math.floor(num(net) / size)) return code; }
  return null;
}
let google = { ts: 0, table: '' };
/** 回傳 {code, city, cc, at}；業者沒有提供時回傳 null */
export async function findSite(r) {
  if (r.locate === 'google') {
    // 回應另含使用者的網段（edns0-client-subnet），只取 Google 自己的位址
    const ip = (await txt(r.ip, 'o-o.myaddr.l.google.com', 1))?.find(x => /^\d+\.\d+\.\d+\.\d+$/.test(x)); if (!ip) return null;
    if (Date.now() - google.ts > 864e5) try { google = { ts: Date.now(), table: (await dns.promises.resolveTxt('locations.publicdns.goog')).map(x => x.join('')).join(' ') }; } catch { if (!google.table) return null; }
    return siteOf(findRange(google.table, ip));
  }
  if (r.locate === 'opendns') return siteOf((await txt(r.ip, 'debug.opendns.com', 1))?.find(x => x.startsWith('server '))?.slice(7));
  let raw = null;
  for (const n of ['id.server', 'hostname.bind']) { const s = siteOf((await txt(r.ip, n))?.[0]); if (s?.cc) return s; raw ??= s; }
  return raw;
}

/**
 * 推估離開台灣時可能走的海纜：直接連接台灣與第一個境外地點的系統。
 * 一般使用者端無法得知實際走哪一條，所以只列出可能性，並把有斷纜通報的分開。
 */
const ISLAND = new Set(['cross-straits-cable-network-cscn']); // 金門到廈門，不經過本島
export function possibleCables({ segments = [], place = null, dest = null }, cables, cut) {
  const seen = segments.flatMap(s => s.places).find(p => p.cc && p.cc !== 'tw'), cc = seen?.cc ?? place?.cc ?? dest;
  if (!cc) return { via: null, basis: null, ok: [], cut: [] };
  if (cc === 'tw') return { via: 'tw', basis: 'site', ok: [], cut: [] };
  const region = ['de', 'gb', 'fr', 'nl', 'se', 'dk', 'it', 'es'].includes(cc) ? 'eu' : cc;
  const all = cables.filter(c => c.tw && !c.planned && !ISLAND.has(c.id) && c.regions?.includes(region)).map(c => c.id);
  return { via: cc, basis: seen ? 'trace' : place?.cc ? 'site' : 'dest', ok: all.filter(id => !cut.has(id)), cut: all.filter(id => cut.has(id)) };
}

/** 服務機房換到別的國家：需連續兩次才確認，24 小時內超過 3 次不再通報 */
export function updateSite(prev, site, now) {
  const st = prev ? { ...prev } : { site: null, pending: null, changes: [] };
  if (!site?.cc) return { state: st, change: null };
  if (!st.site || st.site.cc === site.cc) { st.site = site; st.pending = null; return { state: st, change: null }; }
  if (st.pending !== site.cc) { st.pending = site.cc; return { state: st, change: null }; }
  const change = { at: now, from: st.site, to: site }, quiet = st.changes.filter(t => now - t < 864e5).length >= 3;
  return { state: { site, pending: null, changes: [now, ...st.changes].slice(0, 10) }, change: quiet ? null : change };
}
