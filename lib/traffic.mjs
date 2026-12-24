import { execFile } from 'node:child_process';
import dgram from 'node:dgram';
import os from 'node:os';

// ---------- TPIX 交換中心 ----------
export const TPIX = { page: 'https://www.tpix.net.tw/traffic.html', data: 'https://mrtg.chief.com.tw/tpix2.php' };
const UNIT = { '': 1, k: 1e3, M: 1e6, G: 1e9, T: 1e12 }, MONTH = ['january', 'february', 'march', 'april', 'may', 'june', 'july', 'august', 'september', 'october', 'november', 'december'];
/** 讀取 MRTG 頁面的「5 分鐘平均」一列；單位為 bit/秒 */
export function parseTpix(html) {
  const t = html.replace(/<[^>]+>/g, ' ').replace(/&nbsp;|\s+/g, ' '), day = t.match(/Daily' Graph.*?(?=Weekly' Graph|$)/)?.[0] ?? '';
  const v = [...(day.match(/\bIn (.*?)(?= Out |$)/)?.[1] ?? '').matchAll(/([\d.]+) ([kMGT]?)b\/s/g)].map(m => m[1] * UNIT[m[2]]);
  if (v.length < 3) throw new Error('格式已變更');
  const d = t.match(/last updated \w+, (\d+) (\w+) (\d{4}) at (\d+):(\d+)/), mo = d ? MONTH.indexOf(d[2].toLowerCase()) : -1;
  return { max: v[0], avg: v[1], now: v[2], at: mo < 0 ? null : Date.UTC(+d[3], mo, +d[1], +d[4] - 8, +d[5]) }; // 頁面為台灣時間
}
export async function fetchTpix() {
  const r = await fetch(TPIX.data, { headers: { 'user-agent': 'NetWatch/1.0 (local connectivity monitor)' }, signal: AbortSignal.timeout(20000) });
  if (!r.ok) throw new Error(`HTTP ${r.status}`);
  return parseTpix(await r.text());
}

// ---------- 這台電腦 ----------
/** 對外連線使用的介面名稱；UDP connect 只查路由表，不會送出封包 */
const outgoing = () => new Promise(r => {
  const s = dgram.createSocket('udp4'), end = v => { try { s.close(); } catch { /* 已關閉 */ } r(v); };
  s.on('error', () => end(null));
  s.connect(53, '1.1.1.1', e => { if (e) return end(null); const a = s.address().address; end(Object.entries(os.networkInterfaces()).find(([, xs]) => xs.some(x => x.address === a))?.[0] ?? null); });
});
/** netsh 以系統字碼頁輸出，介面名稱可能是中文，因此逐一嘗試解碼 */
export function parseCounters(buf, name) {
  for (const enc of ['utf-8', 'big5', 'gbk', 'shift_jis', 'euc-kr', 'windows-1252'])
    for (const l of new TextDecoder(enc).decode(buf).split(/\r?\n/)) {
      const m = l.match(/^\s*\d+\s+\d+\s+(\d+)\s+(\d+)\s+(.+?)\s*$/);
      if (m && m[3] === name) return { rx: +m[1], tx: +m[2] };
    }
  return null;
}
export async function readCounters() {
  const name = await outgoing(); if (!name) return null;
  const buf = await new Promise(r => execFile('netsh.exe', ['interface', 'ipv4', 'show', 'subinterfaces'], { encoding: 'buffer', windowsHide: true, timeout: 5000 }, (e, o) => r(e ? null : o)));
  const c = buf && parseCounters(buf, name); return c ? { name, ...c } : null;
}
/** 累加今日用量。計數在重開機或換網卡時會歸零，該段不計；跨日的一段算進新的一天 */
export function addUsage(prev, c, now, day) {
  const same = prev?.name === c.name && c.rx >= prev.last.rx && c.tx >= prev.last.tx, dt = same ? (now - prev.at) / 1000 : 0;
  const drx = same ? c.rx - prev.last.rx : 0, dtx = same ? c.tx - prev.last.tx : 0, fresh = prev?.day !== day, near = dt > 0 && dt < 60;
  const use = fresh && !near ? [0, 0] : [drx, dtx]; // 隔了很久才跨日，無法分出屬於哪一天
  return { name: c.name, at: now, last: { rx: c.rx, tx: c.tx }, day, from: fresh ? now : prev.from, rx: (fresh ? 0 : prev.rx) + use[0], tx: (fresh ? 0 : prev.tx) + use[1], rate: near ? { rx: drx / dt, tx: dtx / dt } : null };
}
