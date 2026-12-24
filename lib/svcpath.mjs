import https from 'node:https';
import dns from 'node:dns';
import { BLOCK_IPS } from './blocking.mjs';
import { siteOf } from './dnspath.mjs';

/** CDN 會在回應標頭或主機名稱註明是哪個機房服務；沒有註明就回傳 null，不猜測 */
export function edgeSite(h = {}, host) {
  const code = h['cf-ray']?.match(/-([A-Z]{3})$/)?.[1] ?? h['x-amz-cf-pop']?.match(/^([A-Z]{3})\d/)?.[1] ?? h['x-served-by']?.match(/-([A-Z]{3})$/)?.[1]
    ?? host?.match(/-([a-z]{3})\d+\.(?:facebook\.com|fbcdn\.net|whatsapp\.net)$/)?.[1];
  return code ? siteOf(code.toUpperCase()) : null;
}
/** 連上服務並記下實際連到的位址；連不上時改用 DNS 結果，障礙時才看得出斷在哪裡 */
export async function reach(host, path = '/') {
  const r = await new Promise(done => {
    let ip = null, over = false; const end = x => { if (over) return; over = true; clearTimeout(t); done({ ip, headers: null, ...x }); req.destroy(); };
    const req = https.get({ host, path, agent: false, family: 4, headers: { 'user-agent': 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) NetWatch/1.0', accept: 'text/html,*/*' } });
    const t = setTimeout(() => end({}), 6000);
    req.on('socket', s => s.once('connect', () => { ip = s.remoteAddress; }));
    req.on('response', x => end({ headers: x.headers })); req.on('error', () => end({}));
  });
  if (!r.ip) try { r.ip = (await dns.promises.lookup(host, { family: 4 })).address; } catch { /* 由呼叫端處理 */ }
  return { ...r, blocked: BLOCK_IPS.has(r.ip) };
}
