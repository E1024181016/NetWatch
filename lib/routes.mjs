import { execFile } from 'node:child_process';
import dns from 'node:dns';
import { isBogon } from './probes.mjs';

export const COUNTRY = { tw: '台灣', jp: '日本', kr: '韓國', hk: '香港', cn: '中國', sg: '新加坡', us: '美國', au: '澳洲', de: '德國', gb: '英國', fr: '法國', nl: '荷蘭', se: '瑞典', dk: '丹麥', ph: '菲律賓', my: '馬來西亞', th: '泰國', vn: '越南', id: '印尼', in: '印度', gu: '關島', ca: '加拿大', it: '義大利', es: '西班牙', ae: '阿聯' };
const CITY = {
  tpe: ['台北', 'tw', 121.5, 25.05], txg: ['台中', 'tw', 120.7, 24.15], khh: ['高雄', 'tw', 120.3, 22.6],
  tyo: ['東京', 'jp', 139.7, 35.7], osa: ['大阪', 'jp', 135.5, 34.7], sel: ['首爾', 'kr', 127, 37.5], pus: ['釜山', 'kr', 129.1, 35.2], hkg: ['香港', 'hk', 114.2, 22.3], sin: ['新加坡', 'sg', 103.8, 1.35],
  syd: ['雪梨', 'au', 151.2, -33.9], mel: ['墨爾本', 'au', 145, -37.8], per: ['伯斯', 'au', 115.9, -32], lax: ['洛杉磯', 'us', -118.2, 34], sjc: ['聖荷西', 'us', -121.9, 37.3], pao: ['帕羅奧圖', 'us', -122.1, 37.4], sfo: ['舊金山', 'us', -122.4, 37.8],
  sea: ['西雅圖', 'us', -122.3, 47.6], pdx: ['波特蘭', 'us', -122.7, 45.5], den: ['丹佛', 'us', -105, 39.7], mci: ['堪薩斯城', 'us', -94.6, 39.1], dfw: ['達拉斯', 'us', -96.8, 32.8], chi: ['芝加哥', 'us', -87.6, 41.9], nyc: ['紐約', 'us', -74, 40.7], iad: ['華盛頓', 'us', -77.4, 39], mia: ['邁阿密', 'us', -80.2, 25.8], atl: ['亞特蘭大', 'us', -84.4, 33.7],
  lon: ['倫敦', 'gb', -.1, 51.5], par: ['巴黎', 'fr', 2.35, 48.9], mrs: ['馬賽', 'fr', 5.4, 43.3], fra: ['法蘭克福', 'de', 8.7, 50.1], ams: ['阿姆斯特丹', 'nl', 4.9, 52.4], sto: ['斯德哥爾摩', 'se', 18, 59.3], cph: ['哥本哈根', 'dk', 12.6, 55.7], ham: ['漢堡', 'de', 10, 53.6],
  mnl: ['馬尼拉', 'ph', 121, 14.6], kul: ['吉隆坡', 'my', 101.7, 3.1], bkk: ['曼谷', 'th', 100.5, 13.8], bom: ['孟買', 'in', 72.8, 19], maa: ['清奈', 'in', 80.3, 13.1], gum: ['關島', 'gu', 144.8, 13.5], sha: ['上海', 'cn', 121.5, 31.2], can: ['廣州', 'cn', 113.3, 23.1], bjs: ['北京', 'cn', 116.4, 39.9],
};
const ALIAS = Object.fromEntries(Object.entries({
  tpe: 'tsa taipei', txg: 'rmq', khh: 'kaohsiung', tyo: 'nrt hnd tok tky tokyo', osa: 'kix osaka', sel: 'icn seo seoul', hkg: 'hongkong', sin: 'sgp singapore', syd: 'sydney', lax: 'losangeles', sjc: 'sjo sanjose santaclara', pao: 'palo paloalto', sfo: 'sanfrancisco', sea: 'seattle', mci: 'kanc', dfw: 'dls dallas', chi: 'ord chicago', nyc: 'nyk ewr jfk newyork newark', iad: 'ash rest ashburn', mia: 'miami', atl: 'atlanta',
  lon: 'ldn lhr london', par: 'prs cdg paris', mrs: 'marseille', fra: 'ffm frankfurt', ams: 'adm amsterdam', sto: 'stockholm', cph: 'kbn copenhagen', ham: 'hbg', bom: 'mumbai', maa: 'chennai',
}).flatMap(([k, v]) => [[k, k], ...v.split(' ').filter(x => x.length > 2).map(a => [a, k])]));
for (const k of Object.keys(CITY)) ALIAS[k] = k;
export const placeOf = code => { const k = ALIAS[code]; return k ? { city: CITY[k][0], cc: CITY[k][1], at: CITY[k].slice(2) } : null; };
const CLLI = { tokyjp: 'tyo', osakjp: 'osa', chwahk: 'hkg', tkokhk: 'hkg', newthk: 'hkg', sngpsi: 'sin', sydnau: 'syd', lsanca: 'lax', snjsca: 'sjc', plalca: 'pao', sttlwa: 'sea', dllstx: 'dfw', chcgil: 'chi', nycmny: 'nyc', nwrknj: 'nyc', asbnva: 'iad', londen: 'lon', parsfr: 'par', frnkge: 'fra', amstnl: 'ams', seolko: 'sel', kslrml: 'kul', bnkkth: 'bkk' };
const IATA = /^(tpe|khh|nrt|hnd|tyo|kix|icn|hkg|sin|syd|lax|sjc|sea|fra|lhr|ams|cdg|ord|jfk|iad)\d*$/;

/** 由路由器主機名稱推測城市。只採用各家業者已知的命名格式，避免亂猜 */
export function locate(host, asn) {
  const h = (host ?? '').toLowerCase(), hit = k => k && CITY[k] ? { city: CITY[k][0], cc: CITY[k][1], at: CITY[k].slice(2) } : null;
  let m;
  if (/\.ntt\.net$/.test(h) && (m = h.match(/\.([a-z]{6})\d{2}\.[a-z]{2}\./))) return hit(CLLI[m[1]]);
  if (/\.as3491\.net$/.test(h) && (m = h.match(/\.([a-z]{3})\d+\.as3491/))) return hit(ALIAS[m[1]]);
  if (/\.twelve99(-cust)?\.net$/.test(h)) return (m = h.match(/^([a-z]+)-b/)) ? hit(ALIAS[m[1]]) : null;
  if (/\.as6453\.net$/.test(h) && (m = h.match(/-([a-z]+)\.as6453/))) return hit(ALIAS[m[1]]);
  if (/\.atlas\.cogentco\.com$|\.he\.net$/.test(h) && (m = h.match(/\.([a-z]{3})\d+\.(?:atlas|he\.)/))) return hit(ALIAS[m[1]]);
  if (/\.hinet\.net$/.test(h)) {
    if (m = h.match(/(?:^|[.-])(la|pa|sj|ny|sg|hk|tk|ty)-r\d+\.|\.r\d+-(la|pa|sj|ny|sg|hk|tk|ty)\./)) return hit({ la: 'lax', pa: 'pao', sj: 'sjc', ny: 'nyc', sg: 'sin', hk: 'hkg', tk: 'tyo', ty: 'tyo' }[m[1] ?? m[2]]);
    if (m = h.match(/\.(us|sg|hk|jp)\.hinet\.net$/)) return { city: null, cc: m[1], at: null };
    if (m = h.match(/(?:^|-)(la|pa|sj|ny)-gw\./)) return hit({ la: 'lax', pa: 'pao', sj: 'sjc', ny: 'nyc' }[m[1]]);
    // 只有台灣機房的命名格式才算台灣；hinet-ip 等客戶與互連位址不能確定位置
    return /\.ts\.hinet|(?:^|\.)[a-z]{3}[a-z0-9]-\d{4}\.hinet/.test(h) ? { city: null, cc: 'tw', at: null } : null;
  }
  if (!/vultrusercontent|amazonaws|compute/.test(h)) for (const t of h.split(/[.-]/)) if (IATA.test(t)) return hit(ALIAS[t.replace(/\d+$/, '')]);
  if ([4134, 4812, 4837, 9808].includes(asn)) return { city: null, cc: 'cn', at: null };
  return null;
}

const ORG = { 3462: '中華電信', 9680: '中華電信', 9924: '台灣固網', 4780: '數位聯合', 9674: '遠傳', 7482: '亞太電信', 2914: 'NTT', 3491: 'PCCW Global', 6453: 'Tata', 1299: 'Arelion', 3356: 'Lumen', 174: 'Cogent', 6939: 'Hurricane Electric', 3257: 'GTT', 6461: 'Zayo', 4637: 'Telstra Global', 1221: 'Telstra', 7473: 'Singtel', 6762: 'Sparkle', 5511: 'Orange', 2516: 'KDDI', 17676: 'SoftBank', 4766: 'KT', 3786: 'LG U+', 9318: 'SK Broadband', 9304: 'HGC', 4134: '中國電信', 4812: '中國電信', 4809: '中國電信 CN2', 4837: '中國聯通', 9808: '中國移動', 58453: '中國移動國際', 20473: 'Vultr', 16509: 'AWS', 14618: 'AWS', 37963: '阿里雲', 45102: '阿里雲', 15169: 'Google', 13335: 'Cloudflare', 8075: 'Microsoft' };
const DOMAIN_ORG = [[/\.hinet\.net$/, '中華電信'], [/\.ntt\.net$/, 'NTT'], [/\.as3491\.net$/, 'PCCW Global'], [/\.twelve99(-cust)?\.net$/, 'Arelion'], [/\.as6453\.net$/, 'Tata'], [/\.vultrusercontent\.com$/, 'Vultr'], [/\.cogentco\.com$/, 'Cogent'], [/\.amazonaws\.com$/, 'AWS'], [/\.chief\.net\.tw$/, '是方電訊']];
const NAME_ORG = [[/^(VERISIGN|VRSN)/i, 'Verisign'], [/^QUAD9/i, 'Quad9'], [/^(CISCO-UMBRELLA|OPENDNS)/i, 'OpenDNS'], [/^K-ROOT/i, 'RIPE NCC'], [/^M-ROOT/i, 'WIDE'], [/^FACEBOOK/i, 'Meta'], [/^(NETFLIX|AS-SSI)/i, 'Netflix'], [/^ROBLOX/i, 'Roblox'], [/^AKAMAI/i, 'Akamai'], [/^FASTLY/i, 'Fastly'], [/^TELEGRAM/i, 'Telegram'], [/^(LINE|LY)\b/i, 'LINE'], [/^SPETW/i, '蝦皮'], [/^GITHUB/i, 'GitHub'], [/^VALVE/i, 'Steam'], [/^ANTHROPIC/i, 'Anthropic']];
/** 電信商對應的圖示代號 */
export const ORG_ICON = { 中華電信: 'hinet', 台灣固網: 'taiwanmobile', 數位聯合: 'fetnet', 遠傳: 'fetnet', NTT: 'ntt', 'PCCW Global': 'pccw', Tata: 'tata', Arelion: 'arelion', Lumen: 'lumen', Cogent: 'cogent', 'Hurricane Electric': 'he', GTT: 'gtt', Zayo: 'zayo', 'Telstra Global': 'telstra', Telstra: 'telstra', Singtel: 'singtel', Sparkle: 'sparkle', Orange: 'orange', KDDI: 'kddi', SoftBank: 'softbank', KT: 'kt', 'LG U+': 'lgu', 'SK Broadband': 'skb', HGC: 'hgc', 中國電信: 'chinatelecom', '中國電信 CN2': 'chinatelecom', 中國移動: 'chinamobile', 中國移動國際: 'chinamobile', Vultr: 'vultr', AWS: 'aws', 阿里雲: 'aliyun', Google: 'google', Cloudflare: 'cloudflare', Microsoft: 'microsoft', Verisign: 'verisign', Quad9: 'quad9', OpenDNS: 'opendns', 'RIPE NCC': 'ripe', WIDE: 'wide', TWNIC: 'twnic', Meta: 'facebook', Netflix: 'netflix', Roblox: 'roblox', Telegram: 'telegram', LINE: 'line', 蝦皮: 'shopee', GitHub: 'github', Steam: 'steam', Anthropic: 'claude' };
const CLOUD = new Set(['Vultr', 'AWS', '阿里雲', 'Google', 'Cloudflare', 'Microsoft', 'Verisign', 'Quad9', 'OpenDNS', 'RIPE NCC', 'WIDE', 'TWNIC']);
export const orgOf = (asn, asName, host) => ORG[asn] ?? DOMAIN_ORG.find(([r]) => r.test(host ?? ''))?.[1] ?? NAME_ORG.find(([r]) => r.test(asName ?? ''))?.[1] ?? (asName ? asName.split(/ - |, /)[0] : null);

// ---------- 量測 ----------
/** 首個「IP: 內容」即為回應者；統計行的 IP 後面不是冒號加文字，因此中英文輸出都適用 */
export function parsePing(out) {
  return { ip: out.match(/(\d+\.\d+\.\d+\.\d+): +\S/)?.[1] ?? null, end: /TTL=/.test(out) };
}
const pingTtl = (ip, ttl) => new Promise(r => execFile('ping.exe', ['-n', '1', '-w', '1000', '-i', String(ttl), ip], { encoding: 'latin1', windowsHide: true, timeout: 8000 }, (_e, out) => r({ ttl, ...parsePing(out ?? '') })));

/** 直接 ping 節點兩次取較快者；很多路由器不回應，回傳 null */
export const parseMs = out => { const v = [...out.matchAll(/[=<](\d+) ?ms TTL=/g)].map(m => +m[1]); return v.length ? Math.min(...v) : null; };
export const pingMs = ip => new Promise(r => execFile('ping.exe', ['-n', '2', '-w', '1000', ip], { encoding: 'latin1', windowsHide: true, timeout: 6000 }, (_e, out) => r(parseMs(out ?? ''))));

/** 同時送出各 TTL 的探測，兩輪合併，補上偶爾不回應的節點 */
export async function trace(ip, max = 30, passes = 2) {
  const byTtl = new Map(); let end = max, hit = false;
  for (let pass = 0; pass < passes; pass++) {
    const hs = await Promise.all(Array.from({ length: end }, (_, i) => i + 1).filter(n => pass < 2 || !byTtl.has(n)).map(n => pingTtl(ip, n))); // 第三輪起只補沒回應的
    const e = hs.find(h => h.end); if (e) { end = Math.min(end, e.ttl); hit = true; }
    for (const h of hs) if (h.ip && !byTtl.has(h.ttl)) byTtl.set(h.ttl, h);
    if (pass && !hit) end = Math.min(end, Math.max(0, ...byTtl.keys()) + 3); // 目的地不回應時，不必再試後面的節點
  }
  const hops = [...byTtl.values()].filter(h => h.ttl <= end).sort((a, b) => a.ttl - b.ttl);
  return { hops: hops.map(h => ({ ttl: h.ttl, ip: h.ip })), reached: hops.some(h => h.end) };
}

/** 查詢節點的 ASN（Team Cymru DNS）與反查主機名稱；只查公開位址。查詢逾時回傳 null，不寫入快取 */
export async function lookupHop(ip) {
  const r = new dns.promises.Resolver({ timeout: 3000, tries: 2 });
  const rev = ip.split('.').reverse().join('.'), none = e => { if (['ENOTFOUND', 'ENODATA'].includes(e.code)) return null; throw e; };
  try {
    const [origin, ptr] = await Promise.all([r.resolveTxt(`${rev}.origin.asn.cymru.com`).catch(none), r.reverse(ip).catch(none)]);
    const asn = origin ? parseInt(origin[0].join(''), 10) || null : null, host = ptr?.[0] ?? null;
    const as = asn && !ORG[asn] ? await r.resolveTxt(`AS${asn}.asn.cymru.com`).catch(none) : null;
    return { asn, host, org: orgOf(asn, as?.[0].join('').split('|')[4]?.trim(), host), ...(locate(host, asn) ?? { city: null, cc: null, at: null }), ts: Date.now() };
  } catch { return null; }
}
export const isPublic = ip => !isBogon(ip);

// ---------- 摘要與改道判斷 ----------
/** hops：已附 org/city/cc。依電信商合併成段，並取出用來比對的特徵（轉接電信商與境外國家） */
export function summarize(hops) {
  const seg = [];
  for (const h of hops) {
    if (!h.org) continue;
    let s = seg.at(-1);
    if (s?.org !== h.org) seg.push(s = { org: h.org, places: [] });
    const p = h.city ?? COUNTRY[h.cc];
    if (p && s.places.at(-1)?.name !== p) s.places.push({ name: p, cc: h.cc, at: h.at });
  }
  const isp = seg[0]?.org;
  const carriers = [...new Set(seg.map(s => s.org).filter(o => o !== isp && !CLOUD.has(o)))];
  const countries = [...new Set(hops.map(h => h.cc).filter(c => c && c !== 'tw'))];
  return { segments: seg, sig: [...carriers.map(c => `c:${c}`), ...countries.map(c => `n:${c}`)] };
}

const LEARN = 3, DAY = 864e5;
/**
 * 節點不回應很常見，所以「少了某段」不算改道；必須同時出現新特徵並失去舊特徵，且連續兩次。
 * 24 小時內改變超過 3 次視為負載平衡的多重路徑，合併後不再通報。
 */
export function updateRoute(prev, sig, now = Date.now()) {
  const st = prev ? { ...prev } : { known: [], rounds: 0, pending: null, since: now, changes: [], multi: false };
  if (!sig.length) return { state: st, change: null };
  st.rounds++;
  const novel = sig.filter(x => !st.known.includes(x)), lost = st.known.filter(x => !sig.includes(x)), union = () => [...new Set([...st.known, ...sig])];
  if (!novel.length) { st.pending = null; return { state: st, change: null }; }
  if (st.rounds <= LEARN) { st.known = union(); return { state: st, change: null }; }
  if (!st.pending || !novel.some(x => st.pending.novel.includes(x))) { st.pending = { sig, novel, at: now }; return { state: st, change: null }; }
  const now2 = [...new Set([...st.pending.sig, ...sig])], reallyLost = lost.filter(x => !now2.includes(x));
  st.pending = null;
  if (!reallyLost.length) { st.known = union(); return { state: st, change: null }; }
  if (st.changes.filter(c => now - c.at < DAY).length >= 3) { st.known = union(); st.multi = true; return { state: st, change: null }; }
  const change = { at: now, from: st.known, to: now2 };
  st.changes = [change, ...st.changes].slice(0, 20); st.known = now2; st.since = now; st.multi = false;
  return { state: st, change };
}
export function describe(sig) {
  const c = sig.filter(x => x[0] === 'c').map(x => x.slice(2)), n = sig.filter(x => x[0] === 'n').map(x => COUNTRY[x.slice(2)] ?? x.slice(2));
  return [c.length ? c.join('、') : '未見轉接電信商', n.length ? `經${n.join('、')}` : ''].filter(Boolean).join('，');
}
