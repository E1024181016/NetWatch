// 從海纜的折線與分支中，找出台灣登陸站到目的地登陸站之間的最短區段。
const D = Math.PI / 180, STEP = .25, JOIN = .6, LAND = .5; // 皆為度
const lonDiff = (a, b) => ((a - b + 540) % 360 + 360) % 360 - 180;
export const km = (a, b) => { const s = Math.sin((b[1] - a[1]) * D / 2) ** 2 + Math.cos(a[1] * D) * Math.cos(b[1] * D) * Math.sin(lonDiff(b[0], a[0]) * D / 2) ** 2; return 12742 * Math.asin(Math.min(1, Math.sqrt(s))); };
const deg = (a, b) => Math.hypot(lonDiff(a[0], b[0]) * Math.cos((a[1] + b[1]) / 2 * D), a[1] - b[1]);

function graph(lines) {
  const at = [], line = [], adj = [], ends = [];
  const link = (a, b) => { const w = km(at[a], at[b]); adj[a].push([b, w]); adj[b].push([a, w]); };
  lines.forEach((l, li) => {
    if (l.length < 2) return;
    let prev = -1; const add = p => { const i = at.push(p) - 1; line.push(li); adj.push([]); if (prev >= 0) link(prev, i); prev = i; };
    add(l[0]); ends.push(at.length - 1);
    for (let i = 1; i < l.length; i++) { const a = l[i - 1], b = l[i], n = Math.max(1, Math.ceil(Math.hypot(b[0] - a[0], b[1] - a[1]) / STEP)); for (let k = 1; k <= n; k++) add(k === n ? b : [a[0] + (b[0] - a[0]) * k / n, a[1] + (b[1] - a[1]) * k / n]); }
    ends.push(at.length - 1);
  });
  // 分支從主幹中途接出，換日線兩側的線段也在此相連
  for (const e of ends) {
    const best = new Map();
    for (let i = 0; i < at.length; i++) { if (line[i] === line[e]) continue; const d = deg(at[e], at[i]); if (d < JOIN && d < (best.get(line[i])?.[1] ?? Infinity)) best.set(line[i], [i, d]); }
    const min = Math.min(...[...best.values()].map(x => x[1]));
    for (const [i, d] of best.values()) if (d <= min + .15) link(e, i);
  }
  return { at, adj };
}
const near = (g, p) => { let b = -1, m = LAND; g.at.forEach((q, i) => { const d = deg(p, q); if (d < m) { m = d; b = i; } }); return b; };

/** landings：[{at, region}]；city 為目的地座標，用來在多個登陸站中選較近的。找不到時回傳 null */
export function cableSegment(cable, landings, region, city) {
  const g = graph(cable.lines), pick = r => [...new Set(landings.filter(l => l.region === r).map(l => near(g, l.at)).filter(i => i >= 0))];
  const from = pick('tw'), to = pick(region); if (!from.length || !to.length) return null;
  const dist = new Float64Array(g.at.length).fill(Infinity), prev = new Int32Array(g.at.length).fill(-1), heap = [];
  const push = x => { let i = heap.push(x) - 1; while (i) { const p = (i - 1) >> 1; if (heap[p][0] <= heap[i][0]) break; [heap[p], heap[i]] = [heap[i], heap[p]]; i = p; } };
  const pop = () => { const r = heap[0], x = heap.pop(); if (heap.length) { heap[0] = x; for (let i = 0; ;) { let c = 2 * i + 1; if (c >= heap.length) break; if (c + 1 < heap.length && heap[c + 1][0] < heap[c][0]) c++; if (heap[i][0] <= heap[c][0]) break; [heap[c], heap[i]] = [heap[i], heap[c]]; i = c; } } return r; };
  for (const i of from) { dist[i] = 0; push([0, i]); }
  while (heap.length) { const [d, i] = pop(); if (d > dist[i]) continue; for (const [j, w] of g.adj[i]) if (d + w < dist[j]) { dist[j] = d + w; prev[j] = i; push([d + w, j]); } }
  const cost = i => dist[i] + (city ? km(g.at[i], city) * 1.3 : 0), end = to.reduce((a, b) => cost(b) < cost(a) ? b : a);
  if (!isFinite(dist[end])) return null;
  const path = []; for (let i = end; i >= 0; i = prev[i]) path.push(g.at[i]);
  return { path: path.reverse(), km: Math.round(dist[end]) };
}
