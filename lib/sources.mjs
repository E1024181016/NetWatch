const UA = { 'user-agent': 'NetWatch/1.0 (local connectivity monitor)' };
export const URLS = {
  fault: 'https://moda.gov.tw/major-policies/subseacable/fault/1749',
  maintenance: 'https://moda.gov.tw/major-policies/subseacable/maintenance/1751',
  cableGeo: 'https://www.submarinecablemap.com/api/v3/cable/cable-geo.json',
  cable: 'https://www.submarinecablemap.com/api/v3/cable/',
  landingGeo: 'https://www.submarinecablemap.com/api/v3/landing-point/landing-point-geo.json',
  taiwan: 'https://www.submarinecablemap.com/api/v3/country/taiwan.json',
  ioda: 'https://api.ioda.inetintel.cc.gatech.edu/v2/signals/raw/country/TW',
};

async function get(url, type) {
  const r = await fetch(url, { headers: UA, signal: AbortSignal.timeout(30000) });
  if (!r.ok) throw new Error(`HTTP ${r.status}`);
  return r[type]();
}

const ENT = { nbsp: ' ', amp: '&', lt: '<', gt: '>', quot: '"', '#39': "'" };
const text = h => h.replace(/<[^>]+>/g, '').replace(/&(#x?[\da-f]+|\w+);/gi, (m, e) => ENT[e] ?? (e[0] === '#' ? String.fromCodePoint(/^#x/i.test(e) ? parseInt(e.slice(2), 16) : +e.slice(1)) : m)).replace(/\s+/g, ' ').trim();

/** 展開 rowspan / colspan，回傳純文字二維陣列 */
export function parseTable(html) {
  const table = html.match(/<table[\s\S]*?<\/table>/i)?.[0];
  if (!table) return null;
  const grid = [];
  [...table.matchAll(/<tr[^>]*>([\s\S]*?)<\/tr>/gi)].forEach((tr, y) => {
    grid[y] ??= [];
    let x = 0;
    for (const c of tr[1].matchAll(/<t[dh]([^>]*)>([\s\S]*?)<\/t[dh]>/gi)) {
      while (grid[y][x] !== undefined) x++;
      const span = k => Math.min(50, +(c[1].match(new RegExp(`${k}="?(\\d+)`, 'i'))?.[1] ?? 1) || 1);
      const rs = span('rowspan'), cs = span('colspan'), t = text(c[2]);
      for (let dy = 0; dy < rs; dy++) for (let dx = 0; dx < cs; dx++) (grid[y + dy] ??= [])[x + dx] = t;
      x += cs;
    }
  });
  return grid;
}

export function rocDate(s) {
  const m = s?.match(/(\d{2,3})\/(\d{1,2})\/(\d{1,2})/);
  return m ? `${+m[1] + 1911}-${m[2].padStart(2, '0')}-${m[3].padStart(2, '0')}` : null;
}

// 官方代號 -> TeleGeography 地圖 id。國內線在該地圖上以 TPKM2 / TPKM3 的整體系統呈現。
const MAP_ID = {
  APG: 'asia-pacific-gateway-apg', SJC2: 'southeast-asia-japan-cable-2-sjc2', TPE: 'trans-pacific-express-tpe-cable-system',
  NCP: 'new-cross-pacific-ncp-cable-system', PLCN: 'pacific-light-cable-network-plcn', FASTER: 'faster', EAC: 'eac-c2c', EAC1: 'eac-c2c', EAC2: 'eac-c2c', C2C: 'eac-c2c',
  FNAL: 'flag-north-asia-loopreach-north-asia-loop', RNAL: 'flag-north-asia-loopreach-north-asia-loop', TSE1: 'taiwan-strait-express-1-tse-1',
  CSCN: 'cross-straits-cable-network-cscn', TPU: 'tpu', APRICOT: 'apricot', TOPAZ: 'topaz',
};
export function mapCable(name) {
  const code = name.match(/[（(]\s*([A-Za-z][A-Za-z0-9 /-]*?)\s*[)）]/)?.[1] ?? null;
  const domestic = /臺馬|台馬|臺金|台金|臺澎|台澎|澎金|金馬/.test(name);
  let mapId = null;
  if (domestic) mapId = /二號/.test(name) ? 'taiwan-penghu-kinmen-matsu-no-2-tpkm2' : /三號/.test(name) ? 'taiwan-penghu-kinmen-matsu-no-3-tpkm3' : /四號/.test(name) ? 'taiwan-matsu-no-4' : null;
  else for (const c of (code ?? '').toUpperCase().split('/')) mapId ??= MAP_ID[c.replace(/[^A-Z0-9]/g, '')] ?? null;
  return { code, domestic, mapId };
}

export function parseFaults(html) {
  const grid = parseTable(html);
  if (!grid || !/海纜名稱/.test(grid[0]?.join('') ?? '')) throw new Error('障礙表格式已變更，無法解析');
  const body = grid.slice(1);
  const faults = body.filter(r => r.length >= 6 && rocDate(r[2])).map(r => {
    const partial = /部分芯線/.test(r[3]);
    return {
      name: r[1].replace(/\s*[（(].*$/, ''), ...mapCable(r[1]), since: rocDate(r[2]), detail: r[3], alt: r[4],
      eta: rocDate(r[5]), retiring: /除役/.test(r[5]), etaText: r[5],
      kind: partial ? 'partial' : /斷/.test(r[3]) ? 'cut' : 'other',
    };
  });
  // 沒有列卻也沒寫「無」，視為格式變更，避免誤報「全部修復」
  if (!faults.length && !/無/.test(body.flat().join(''))) throw new Error('障礙表格式已變更，無法解析');
  return { updated: rocDate(html.slice(0, html.indexOf('<table')).match(/日期[:：][^<]*/g)?.at(-1)), faults };
}

export function parseMaintenance(html) {
  const grid = parseTable(html);
  if (!grid || !/海纜名稱/.test(grid[0]?.join('') ?? '')) throw new Error('維修表格式已變更，無法解析');
  return grid.slice(1).filter(r => r.length >= 5 && !/^無$/.test(r[1])).map(r => ({ name: r[1], ...mapCable(r[1]), eta: r[2], detail: r[3], alt: r[4] }));
}

export const faultKey = f => `${f.name}|${f.since}|${f.detail}`;
export function diffFaults(prev, next) {
  const p = new Map(prev.map(f => [faultKey(f), f])), n = new Map(next.map(f => [faultKey(f), f]));
  return {
    added: next.filter(f => !p.has(faultKey(f))),
    removed: prev.filter(f => !n.has(faultKey(f))),
    changed: next.filter(f => p.has(faultKey(f)) && p.get(faultKey(f)).etaText !== f.etaText).map(f => ({ ...f, was: p.get(faultKey(f)).etaText })),
  };
}

export const fetchFaults = async () => parseFaults(await get(URLS.fault, 'text'));
export const fetchMaintenance = async () => parseMaintenance(await get(URLS.maintenance, 'text'));

export async function fetchCables() {
  const [geo, land, tw] = await Promise.all([get(URLS.cableGeo, 'json'), get(URLS.landingGeo, 'json'), get(URLS.taiwan, 'json')]);
  const info = new Map(tw.cables.map(c => [c.id, c]));
  const r2 = n => Math.round(n * 1000) / 1000;
  const cables = new Map();
  for (const f of geo.features) {
    const { id, name } = f.properties;
    const c = cables.get(id) ?? { id, name, tw: info.has(id), lines: [] };
    const cs = f.geometry.type === 'LineString' ? [f.geometry.coordinates] : f.geometry.coordinates;
    c.lines.push(...cs.map(l => l.map(p => [r2(p[0]), r2(p[1])])));
    cables.set(id, c);
  }
  const len = new Map(await Promise.all(tw.cables.map(async c => [c.id, (await get(`${URLS.cable}${c.id}.json`, 'json').catch(() => null))?.length ?? null])));
  const twPts = new Set(tw.cables.flatMap(c => c.landing_points));
  return {
    cables: [...cables.values()].map(c => { const i = info.get(c.id); return i ? { ...c, planned: i.is_planned, rfs: i.rfs_year, length: len.get(c.id) ?? null, regions: landingRegions(i.landing_points) } : c; }),
    landings: land.features.filter(f => twPts.has(f.properties.id)).map(f => ({ id: f.properties.id, name: f.properties.name, at: f.geometry.coordinates.map(r2) })),
  };
}

const HK = /^(tseung-kwan-o|tong-fuk|chung-hom-kok|cape-daguilar|deep-water-bay|lantau|siu-sai-wan)/;
export function landingRegions(points) {
  const r = new Set();
  for (const p of points) {
    if (/-japan$/.test(p)) r.add('jp'); else if (/-south-korea$/.test(p)) r.add('kr'); else if (/-singapore$/.test(p)) r.add('sg');
    else if (/-united-states$/.test(p)) r.add('us'); else if (/-australia$/.test(p)) r.add('au'); else if (/-china$/.test(p)) r.add(HK.test(p) ? 'hk' : 'cn');
  }
  return [...r];
}

/** 登陸站所屬區域；tw 只算本島，金門、馬祖、澎湖不能代表本島的對外線路 */
export const landingRegion = l => /-taiwan$/.test(l.id) ? (l.at[0] >= 120 && l.at[1] <= 25.5 ? 'tw' : null) : landingRegions([l.id])[0] ?? null;

export async function fetchIoda() {
  const until = Math.floor(Date.now() / 1000);
  const j = await get(`${URLS.ioda}?from=${until - 86400}&until=${until}`, 'json');
  return parseIoda(j);
}
export function parseIoda(j) {
  const names = { bgp: '全球可見的 BGP 路由', 'ping-slash24': '可回應 ping 的 /24 網段' };
  return j.data.flat().filter(s => names[s.datasource]).map(s => {
    const vals = s.values.map((v, i) => [s.from + i * s.step, v]).filter(v => typeof v[1] === 'number');
    const sorted = vals.map(v => v[1]).sort((a, b) => a - b), mid = sorted[sorted.length >> 1] ?? null, last = vals.at(-1);
    const ratio = last && mid ? last[1] / mid : null;
    return { id: s.datasource, name: names[s.datasource], value: last?.[1] ?? null, at: last ? last[0] * 1000 : null, median: mid, ratio, state: ratio == null ? 'learning' : ratio < 0.8 ? 'down' : ratio < 0.95 ? 'degraded' : 'ok' };
  });
}

// ---------- 由「距某地約 N 公里」推估障礙位置 ----------
const LANDMARKS = {
  淡水: [121.41, 25.18], 八里: [121.38, 25.16], 頭城: [121.83, 24.86], 枋山: [120.65, 22.24], 大武: [120.9, 22.35], 東引: [120.49, 26.37], 南竿: [119.93, 26.15], 北竿: [120.0, 26.22], 莒光: [119.94, 25.97],
  金湖: [118.43, 24.44], 古寧頭: [118.31, 24.48], 關丹: [103.33, 3.81], 珍拉丁: [103.4, 4.13], 舂坎角: [114.22, 22.21], 春坎角: [114.22, 22.21], 將軍澳: [114.27, 22.3], 塘福: [113.92, 22.23],
  青島: [120.38, 36.07], 崇明: [121.7, 31.5], 南匯: [121.9, 30.9], 釜山: [129.16, 35.16], 新加坡: [103.98, 1.35], 樟宜: [103.98, 1.35], 峴港: [108.25, 16.07], 志摩: [136.85, 34.3], 千倉: [139.95, 34.95], 丸山: [139.97, 35.0],
};
const rad = Math.PI / 180;
export function km(a, b) {
  const s = Math.sin((b[1] - a[1]) * rad / 2) ** 2 + Math.cos(a[1] * rad) * Math.cos(b[1] * rad) * Math.sin((b[0] - a[0]) * rad / 2) ** 2;
  return 12742 * Math.asin(Math.sqrt(s));
}
/** accept：限定可採用的座標。國內海纜在地圖上是整個系統，需排除往其他離島的分段 */
export const segmentFilter = name => /[臺台]馬/.test(name) ? p => p[1] >= 25.2 : /[臺台]金|[臺台]澎|澎金/.test(name) ? p => p[1] < 25.2 : () => true;
export function locateFault(detail, lines, accept = () => true) {
  const m = detail.match(/距\s*(.+?)約?\s*([\d.]+)\s*公里/);
  const key = m && Object.keys(LANDMARKS).find(k => m[1].includes(k));
  if (!key || !lines?.length) return null;
  const from = LANDMARKS[key], dist = +m[2];
  let best = null;
  for (const l of lines) for (let i = 1; i < l.length; i++) {
    const n = Math.max(1, Math.min(400, Math.ceil(km(l[i - 1], l[i]) / 2)));
    for (let k = 0; k <= n; k++) {
      const p = [0, 1].map(d => l[i - 1][d] + (l[i][d] - l[i - 1][d]) * k / n);
      if (!accept(p)) continue;
      const err = Math.abs(km(from, p) - dist);
      if (!best || err < best.err) best = { err, p };
    }
  }
  return best && best.err < 40 ? best.p.map(n => Math.round(n * 100) / 100) : null;
}
