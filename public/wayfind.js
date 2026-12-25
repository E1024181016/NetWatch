// 把全球海纜與陸上骨幹走廊連成路網，找出兩地之間沿著實際線路的走法。
// 海纜走向為公開資料；陸上光纖沒有公開圖資，以主要骨幹城市相連示意。
import { km } from './cablepath.js';
const D = Math.PI / 180, STEP = .5, JOIN = .6, SHORE = .35;
const lonDiff = (a, b) => ((a - b + 540) % 360 + 360) % 360 - 180;
const deg = (a, b) => Math.hypot(lonDiff(a[0], b[0]) * Math.cos((a[1] + b[1]) / 2 * D), a[1] - b[1]);
const HUBS = {
  台北: [121.5, 25.05], 新竹: [120.97, 24.8], 台中: [120.7, 24.15], 高雄: [120.3, 22.6], 枋山: [120.65, 22.26], 頭城: [121.82, 24.86],
  東京: [139.7, 35.7], 大阪: [135.5, 34.7], 名古屋: [136.9, 35.2], 廣島: [132.5, 34.4], 福岡: [130.4, 33.6], 仙台: [140.9, 38.3], 札幌: [141.35, 43.06], 首爾: [127, 37.5], 大田: [127.4, 36.35], 釜山: [129.1, 35.2],
  香港: [114.2, 22.3], 廣州: [113.3, 23.1], 汕頭: [116.7, 23.4], 福州: [119.3, 26.1], 上海: [121.5, 31.2], 南京: [118.8, 32.05], 武漢: [114.3, 30.6], 青島: [120.4, 36.1], 北京: [116.4, 39.9], 西安: [108.9, 34.3], 長沙: [113, 28.2],
  河內: [105.8, 21], 峴港: [108.2, 16.05], 胡志明市: [106.7, 10.8], 曼谷: [100.5, 13.8], 合艾: [100.5, 7], 吉隆坡: [101.7, 3.1], 新加坡: [103.8, 1.35], 雅加達: [106.8, -6.2], 泗水: [112.75, -7.25], 馬尼拉: [121, 14.6],
  孟買: [72.8, 19], 海德拉巴: [78.5, 17.4], 清奈: [80.3, 13.1], 邦加羅爾: [77.6, 13], 德里: [77.2, 28.6], 加爾各答: [88.4, 22.6], 喀拉蚩: [67, 24.9], 杜拜: [55.3, 25.2], 富查伊拉: [56.3, 25.1], 蘇伊士: [32.55, 29.97], 開羅: [31.2, 30], 亞歷山卓: [29.9, 31.2], 特拉維夫: [34.8, 32.1], 伊斯坦堡: [29, 41],
  倫敦: [-.1, 51.5], 布里斯托: [-2.6, 51.45], 康瓦爾: [-5.5, 50.1], 曼徹斯特: [-2.2, 53.5], 都柏林: [-6.26, 53.35], 巴黎: [2.35, 48.9], 里昂: [4.85, 45.75], 馬賽: [5.4, 43.3], 波爾多: [-.6, 44.8], 雷恩: [-1.7, 48.1], 里爾: [3.06, 50.6], 布魯塞爾: [4.35, 50.85], 阿姆斯特丹: [4.9, 52.4], 法蘭克福: [8.7, 50.1], 漢堡: [10, 53.6], 柏林: [13.4, 52.5], 慕尼黑: [11.6, 48.1], 蘇黎世: [8.5, 47.4], 米蘭: [9.2, 45.5], 羅馬: [12.5, 41.9], 巴里: [16.9, 41.1], 維也納: [16.4, 48.2], 布達佩斯: [19, 47.5], 索菲亞: [23.3, 42.7], 雅典: [23.7, 38], 華沙: [21, 52.2], 哥本哈根: [12.6, 55.7], 哥特堡: [12, 57.7], 斯德哥爾摩: [18, 59.3], 奧斯陸: [10.75, 59.9], 赫爾辛基: [24.9, 60.2], 聖彼得堡: [30.3, 59.9], 莫斯科: [37.6, 55.75], 馬德里: [-3.7, 40.4], 畢爾包: [-2.9, 43.3], 巴塞隆納: [2.2, 41.4], 里斯本: [-9.1, 38.7],
  西雅圖: [-122.3, 47.6], 波特蘭: [-122.7, 45.5], 舊金山: [-122.4, 37.8], 聖荷西: [-121.9, 37.3], 帕羅奧圖: [-122.1, 37.4], 沙加緬度: [-121.5, 38.6], 聖路易奧比斯波: [-120.66, 35.28], 洛杉磯: [-118.2, 34], 聖地牙哥: [-117.1, 32.8], 拉斯維加斯: [-115.1, 36.2], 鳳凰城: [-112.1, 33.4], 艾爾帕索: [-106.5, 31.8], 鹽湖城: [-111.9, 40.8], 博伊西: [-116.2, 43.6], 丹佛: [-105, 39.7], 奧馬哈: [-96, 41.3], 堪薩斯城: [-94.6, 39.1], 達拉斯: [-96.8, 32.8], 休士頓: [-95.4, 29.8], 紐奧良: [-90.1, 30], 亞特蘭大: [-84.4, 33.7], 傑克遜維爾: [-81.7, 30.3], 邁阿密: [-80.2, 25.8], 夏洛特: [-80.8, 35.2], 華盛頓: [-77.4, 39], 維吉尼亞海灘: [-76.1, 36.8], 費城: [-75.2, 40], 紐約: [-74, 40.7], 波士頓: [-71.1, 42.4], 克里夫蘭: [-81.7, 41.5], 芝加哥: [-87.6, 41.9], 明尼亞波利斯: [-93.3, 45], 畢林斯: [-108.5, 45.8], 多倫多: [-79.4, 43.7], 蒙特婁: [-73.6, 45.5], 哈利法克斯: [-63.6, 44.65], 溫哥華: [-123.1, 49.25],
  雪梨: [151.2, -33.9], 墨爾本: [145, -37.8], 阿得雷德: [138.6, -34.9], 伯斯: [115.9, -32], 布里斯本: [153, -27.5], 奧克蘭: [174.8, -36.85], 聖保羅: [-46.6, -23.5], 里約: [-43.2, -22.9], 福塔雷薩: [-38.5, -3.7], 約翰尼斯堡: [28, -26.2], 開普敦: [18.4, -33.9], 德班: [31, -29.9],
};
// 每一列為一條走廊，相鄰的城市相連
const ROADS = `台北 新竹 台中 高雄 枋山|頭城 台北|仙台 東京 名古屋 大阪 廣島 福岡|札幌 仙台|首爾 大田 釜山|香港 廣州 長沙 武漢 北京|廣州 汕頭 福州 上海 南京 北京|南京 武漢 西安 北京|青島 南京|青島 北京|廣州 河內 峴港 胡志明市 曼谷 合艾 吉隆坡 新加坡|雅加達 泗水
孟買 海德拉巴 清奈 邦加羅爾 孟買 德里 加爾各答 海德拉巴|杜拜 富查伊拉|蘇伊士 開羅 亞歷山卓
康瓦爾 布里斯托 倫敦 曼徹斯特|倫敦 里爾 巴黎 里昂 馬賽|波爾多 巴黎 雷恩|里爾 布魯塞爾 阿姆斯特丹 漢堡 哥本哈根 哥特堡 奧斯陸 斯德哥爾摩|哥特堡 斯德哥爾摩|布魯塞爾 法蘭克福 巴黎|阿姆斯特丹 法蘭克福 柏林 華沙 莫斯科 聖彼得堡 赫爾辛基|漢堡 柏林|漢堡 法蘭克福 慕尼黑 維也納 布達佩斯 索菲亞 伊斯坦堡|索菲亞 雅典|法蘭克福 蘇黎世 米蘭 羅馬 巴里|里昂 蘇黎世|馬賽 米蘭|慕尼黑 米蘭|馬賽 巴塞隆納 馬德里 里斯本|馬德里 畢爾包 波爾多
溫哥華 西雅圖 波特蘭 沙加緬度 舊金山 帕羅奧圖 聖荷西 聖路易奧比斯波 洛杉磯 聖地牙哥 鳳凰城|沙加緬度 聖荷西|洛杉磯 鳳凰城 艾爾帕索 達拉斯 亞特蘭大 夏洛特 華盛頓 費城 紐約 波士頓 哈利法克斯|艾爾帕索 休士頓 紐奧良 亞特蘭大|達拉斯 休士頓|洛杉磯 拉斯維加斯 鹽湖城 丹佛 奧馬哈 芝加哥 克里夫蘭 紐約|克里夫蘭 華盛頓|沙加緬度 鹽湖城|波特蘭 博伊西 鹽湖城|丹佛 堪薩斯城 芝加哥|達拉斯 堪薩斯城|達拉斯 丹佛|西雅圖 畢林斯 明尼亞波利斯 芝加哥|亞特蘭大 傑克遜維爾 邁阿密|紐奧良 傑克遜維爾|華盛頓 維吉尼亞海灘|芝加哥 多倫多 蒙特婁 紐約|蒙特婁 哈利法克斯
布里斯本 雪梨 墨爾本 阿得雷德 伯斯|聖保羅 里約 福塔雷薩|開普敦 約翰尼斯堡 德班`.split(/[|\n]/).map(r => r.split(' '));

export function network(cables, land) {
  const at = [], owner = [], adj = [], shores = [], names = Object.keys(HUBS), grid = new Map();
  const add = (p, o) => { at.push(p); owner.push(o); adj.push([]); return at.length - 1; };
  const link = (a, b, w, o) => { adj[a].push([b, w, o]); adj[b].push([a, w, o]); };
  const cell = p => [Math.floor(p[0] / 2), Math.floor(p[1] / 2)];
  // 海岸線的點，用來判斷線段末端是登陸站，還是海中的分歧點
  for (const r of land) for (let i = 1; i < r.length; i++) {
    const a = r[i - 1], b = r[i], n = Math.max(1, Math.ceil(Math.hypot(b[0] - a[0], b[1] - a[1]) / .3));
    for (let k = 0; k < n; k++) { const p = [a[0] + (b[0] - a[0]) * k / n, a[1] + (b[1] - a[1]) * k / n], c = cell(p).join(); grid.has(c) ? grid.get(c).push(p) : grid.set(c, [p]); }
  }
  // 陸地遮罩：每 0.25 度一格，逐列找出與海岸線的交點後填滿
  const mask = new Uint8Array(1440 * 720), rows = Array.from({ length: 720 }, () => []);
  for (const r of land) for (let i = 0, j = r.length - 1; i < r.length; j = i++) {
    const [a, b] = r[i][1] < r[j][1] ? [r[i], r[j]] : [r[j], r[i]];
    for (let y = Math.max(0, Math.ceil((a[1] + 90) * 4 - .5)); y < 720 && (y + .5) / 4 - 90 < b[1]; y++) rows[y].push(a[0] + (b[0] - a[0]) * ((y + .5) / 4 - 90 - a[1]) / (b[1] - a[1]));
  }
  rows.forEach((xs, y) => { xs.sort((a, b) => a - b); for (let i = 0; i + 1 < xs.length; i += 2) for (let x = Math.max(0, Math.ceil((xs[i] + 180) * 4 - .5)); x < 1440 && (x + .5) / 4 - 180 < xs[i + 1]; x++) mask[y * 1440 + x] = 1; });
  const dry = p => mask[Math.min(719, Math.max(0, Math.floor((p[1] + 90) * 4))) * 1440 + (Math.floor((p[0] + 180) * 4) + 1440) % 1440] === 1;
  const coastal = p => { const [x, y] = cell(p); for (let i = -1; i < 2; i++) for (let j = -1; j < 2; j++) if (grid.get(`${x + i},${y + j}`)?.some(q => deg(p, q) < SHORE)) return true; return dry(p); };
  /** 陸上連線：很近的直接相連，較遠的必須大多在陸地上，避免憑空跨海 */
  const overland = (a, b, max) => { const d = km(a, b); if (d > max) return null; if (d > 60) { let n = 0; for (let k = 1; k < 10; k++) n += dry([a[0] + lonDiff(b[0], a[0]) * k / 10, a[1] + (b[1] - a[1]) * k / 10]); if (n < 7) return null; } return d * 1.2 + 15; };

  names.forEach(n => add(HUBS[n], null));
  const no = new Map(names.map((n, i) => [n, i]));
  for (const r of ROADS) for (let i = 1; i < r.length; i++) link(no.get(r[i - 1]), no.get(r[i]), km(HUBS[r[i - 1]], HUBS[r[i]]) * 1.2, null);
  for (const c of cables) {
    // 規劃中的，以及只連離島的國內海纜不列入
    if (c.planned || c.id === 'cross-straits-cable-network-cscn' || c.regions?.length === 0) continue;
    const first = at.length, line = [], ends = [];
    c.lines.forEach((l, li) => {
      if (l.length < 2) return;
      let prev = add(l[0], c.id); line.push(li); ends.push(prev);
      for (let i = 1; i < l.length; i++) { const a = l[i - 1], b = l[i], n = Math.max(1, Math.ceil(Math.hypot(b[0] - a[0], b[1] - a[1]) / STEP)); for (let k = 1; k <= n; k++) { const q = add(k === n ? b : [a[0] + (b[0] - a[0]) * k / n, a[1] + (b[1] - a[1]) * k / n], c.id); line.push(li); link(prev, q, km(at[prev], at[q]), c.id); prev = q; } }
      ends.push(prev);
    });
    for (const e of ends) {
      const best = new Map();
      for (let i = first; i < at.length; i++) { const li = line[i - first]; if (li === line[e - first]) continue; const d = deg(at[e], at[i]); if (d < JOIN && d < (best.get(li)?.[1] ?? Infinity)) best.set(li, [i, d]); }
      const min = Math.min(...[...best.values()].map(x => x[1]));
      for (const [i, d] of best.values()) if (d <= min + .15) link(e, i, km(at[e], at[i]), c.id);
      if (Math.abs(at[e][0]) < 179.5 && coastal(at[e])) shores.push(e);
    }
  }
  // 不同海纜在同一處登陸時可以轉接
  shores.forEach((a, i) => {
    for (let j = i + 1; j < shores.length; j++) { const b = shores[j]; if (owner[a] !== owner[b] && Math.abs(at[a][1] - at[b][1]) < .3 && deg(at[a], at[b]) < .3) link(a, b, km(at[a], at[b]) + 40, null); }
    names.forEach((n, h) => { const w = overland(at[a], HUBS[n], 350); if (w != null) link(a, h, w, null); });
  });

  const trees = new Map();
  /** 由一點出發到所有節點的最短走法 */
  function tree(from, cut) {
    const key = `${from}|${[...cut].sort()}`; if (trees.has(key)) return trees.get(key);
    const N = at.length, dist = new Float64Array(N).fill(Infinity), prev = new Int32Array(N).fill(-1), by = new Array(N).fill(null), heap = [];
    const push = x => { let i = heap.push(x) - 1; while (i) { const p = (i - 1) >> 1; if (heap[p][0] <= heap[i][0]) break; [heap[p], heap[i]] = [heap[i], heap[p]]; i = p; } };
    const pop = () => { const r = heap[0], x = heap.pop(); if (heap.length) { heap[0] = x; for (let i = 0; ;) { let c = 2 * i + 1; if (c >= heap.length) break; if (c + 1 < heap.length && heap[c + 1][0] < heap[c][0]) c++; if (heap[i][0] <= heap[c][0]) break; [heap[c], heap[i]] = [heap[i], heap[c]]; i = c; } } return r; };
    for (const [i, w] of reach(from)) if (w < dist[i]) { dist[i] = w; push([w, i]); }
    while (heap.length) { const [d, i] = pop(); if (d > dist[i]) continue; for (const [j, w, o] of adj[i]) { const e = d + (cut.has(o) ? w * 4 : w); if (e < dist[j]) { dist[j] = e; prev[j] = i; by[j] = o; push([e, j]); } } }
    if (trees.size > 40) trees.clear();
    const t = { dist, prev, by }; trees.set(key, t); return t;
  }
  const near = new Map();
  function reach(p) {
    const key = String(p); if (near.has(key)) return near.get(key);
    const out = [];
    names.forEach((n, i) => { const w = overland(p, HUBS[n], 700); if (w != null) out.push([i, km(p, HUBS[n]) < 25 ? 0 : w]); });
    for (const i of shores) { const w = overland(p, at[i], 200); if (w != null) out.push([i, w]); }
    near.set(key, out); return out;
  }
  /** 回傳 {path, cables}；cut 為斷線的海纜代號，會盡量避開。找不到走法時為 null */
  return function route(a, b, cut = new Set()) {
    if (km(a, b) < 25) return null;
    const direct = overland(a, b, 150), t = tree(a, cut);
    let end = -1, cost = direct ?? Infinity;
    for (const [i, w] of reach(b)) if (t.dist[i] + w < cost) { cost = t.dist[i] + w; end = i; }
    if (end < 0) return direct == null ? null : { path: [a, b], cables: [] };
    const path = [b], used = [];
    for (let i = end; i >= 0; i = t.prev[i]) { path.push(at[i]); if (t.by[i] && used.at(-1) !== t.by[i]) used.push(t.by[i]); }
    path.push(a);
    return { path: path.reverse().filter((p, i, l) => !i || deg(p, l[i - 1]) > .01), cables: used.reverse() };
  };
}
