import { alarming } from './palette.js';
// 以 Canvas 2D 繪製的正射投影地球儀。靜態圖層（陸地、海纜）只在視角改變時重繪，每一格只更新光點與脈衝。
const D = Math.PI / 180;
const vec = ([lo, la]) => { const c = Math.cos(la * D); return [c * Math.cos(lo * D), c * Math.sin(lo * D), Math.sin(la * D)]; };
// 將長線段切成 maxDeg 以下，避免在球面上被拉成直線
function dense(line, maxDeg) {
  const out = [line[0]];
  for (let i = 1; i < line.length; i++) {
    const a = line[i - 1], b = line[i], n = Math.max(1, Math.ceil(Math.hypot(b[0] - a[0], b[1] - a[1]) / maxDeg));
    for (let k = 1; k <= n; k++) out.push([a[0] + (b[0] - a[0]) * k / n, a[1] + (b[1] - a[1]) * k / n]);
  }
  return out;
}
// 讓經度連續，跨過換日線時不會繞地球一圈
function near180(line) { let last = line[0][0]; return line.map(([x, y]) => { while (x - last > 180) x -= 360; while (x - last < -180) x += 360; last = x; return [x, y]; }); }
// 依縮放倍率選用簡化程度，誤差控制在 1 像素內，看不出差別但點數大減
const TOL = [0, .04, .08, .16];
function geo(line) {
  const dist = (a, b) => Math.hypot(a[0] - b[0], a[1] - b[1], a[2] - b[2]) / D;
  const levels = TOL.map(tol => {
    let last = line[0]; const keep = line.filter((v, i) => { if (i && i < line.length - 1 && dist(v, last) < tol) return false; last = v; return true; });
    return Float64Array.from(keep.flat());
  });
  // 外接球冠：用來整塊略過背面或畫面外的線條
  const sum = line.reduce((s, v) => [s[0] + v[0], s[1] + v[1], s[2] + v[2]], [0, 0, 0]), m = Math.hypot(...sum) || 1, c = sum.map(x => x / m);
  const far = Math.max(...line.map(v => dist(v, c) * D)); // 弦長
  return { line, levels, c, far, sin: far >= Math.SQRT2 ? 1 : far * Math.sqrt(1 - far * far / 4) };
}
let PX = new Float64Array(8192), PY = new Float64Array(8192), PZ = new Float64Array(8192);
// w0 至 w4 只用來區分全球海纜，避開代表障礙的紅、黃
const CLASSIC = { w0: '#3aa8ff', w1: '#35d6e0', w2: '#8f8cff', w3: '#4fd6a0', w4: '#c08cf0', dom: '#5be08f', land: '#1c4c64', coast: '#4b9dbd', other: 'rgba(92,150,184,.26)', grid: 'rgba(90,190,230,.10)', ok: '#3aa8ff', partial: '#fbb315', cut: '#ff5558', plan: '#7f9bad', glow: '#4cc9ff', ink: '#e4f4fb', bg: '#050d16' };
// 大氣光暈（內外兩色與濃度）、海面由中心到邊緣、登陸站外框、文字底色、流動光點
Object.assign(CLASSIC, { halo: ['58,168,255', '58,168,255', .42, .12], sea: ['#081c2c', '#061522', '#040d17'], port: '#9fd6ee', veil: 'rgba(4,13,23,.85)', spark: '#d8f3ff' });
// 全息風格：陸地以點陣呈現，海纜與大氣改用青色
const HOLO = { ...CLASSIC, halo: ['61,240,234', '140,110,255', .42, .24], land: 'rgba(30,120,150,.2)', coast: '#45d9e0', other: 'rgba(120,130,235,.27)', grid: 'rgba(61,240,234,.13)', ok: '#29dfe6', plan: '#8f8fc4', glow: '#3df0ea', bg: '#030817' };
const THEMES = { classic: CLASSIC, holo: HOLO,
  day: { land: '#2c6a80', coast: '#8ccfe0', sea: ['#124660', '#0e384f', '#0a2a3d'], bg: '#0a2a3d', ok: '#5fc0ff', other: 'rgba(150,200,225,.3)', halo: ['120,205,255', '120,205,255', .5, .16] },
  aurora: { land: '#2f2d66', coast: '#9185ea', sea: ['#17163c', '#121130', '#0c0b22'], bg: '#0c0b22', ok: '#7df0d0', dom: '#cbe86b', w0: '#7df0d0', w1: '#7fb8ff', w2: '#a89bff', w3: '#f0a3e0', w4: '#cbe86b', other: 'rgba(160,150,235,.26)', grid: 'rgba(170,160,235,.11)', glow: '#7df0d0', halo: ['125,240,208', '167,110,255', .5, .28], veil: 'rgba(12,11,34,.85)' },
  radar: { land: '#0b3a1e', coast: '#2f9c57', sea: ['#04160b', '#031008', '#020a05'], bg: '#020a05', ok: '#4dff88', dom: '#c3ea62', w0: '#4dff88', w1: '#c3ea62', w2: '#5fd7c4', w3: '#2fbf6f', w4: '#d6ffb0', other: 'rgba(77,255,136,.2)', grid: 'rgba(77,255,136,.13)', plan: '#7fa98b', glow: '#4dff88', ink: '#d2ffdd', port: '#8fe0aa', halo: ['77,255,136', '77,255,136', .3, .08], veil: 'rgba(2,10,5,.85)', spark: '#d2ffdd' },
  blueprint: { land: 'rgba(165,205,250,.2)', coast: '#c4defa', sea: ['#0d3d7a', '#0c376f', '#0a3063'], bg: '#0a2f5e', ok: '#ffffff', dom: '#8ff0b8', w0: '#ffffff', w1: '#8fe3ff', w2: '#c9b8ff', w3: '#8ff0b8', w4: '#ffd0ec', other: 'rgba(190,215,250,.3)', grid: 'rgba(190,220,255,.2)', plan: '#9db9da', cut: '#ff8783', partial: '#ffc83d', glow: '#a5e4ff', ink: '#ffffff', port: '#d3e4f7', halo: ['165,205,250', '165,205,250', .16, .03], veil: 'rgba(8,36,74,.88)', spark: '#ffffff' },
  rgb: { land: '#20222f', coast: '#8f93b5', sea: ['#0e0f17', '#0a0a11', '#07070c'], bg: '#07070c', ok: '#5ff0ff', dom: '#8dff7a', w0: '#5ff0ff', w1: '#8f8cff', w2: '#ff7ad9', w3: '#8dff7a', w4: '#c9d0ff', other: 'rgba(160,165,205,.22)', grid: 'rgba(170,175,215,.09)', glow: '#5ff0ff', ink: '#f7f7fa', halo: ['150,150,190', '150,150,190', .12, .02], veil: 'rgba(5,5,8,.86)' },
  ink: { land: '#1e1e1e', coast: '#6a6a6a', sea: ['#0a0a0a', '#060606', '#030303'], bg: '#000', ok: '#dcdcdc', dom: '#8c8c8c', w0: '#ffffff', w1: '#c9c9c9', w2: '#8a8a8a', w3: '#a8a8a8', w4: '#b5b5b5', other: 'rgba(255,255,255,.15)', grid: 'rgba(255,255,255,.07)', plan: '#7a7a7a', glow: '#ffffff', ink: '#f3f3f3', port: '#bdbdbd', halo: ['255,255,255', '255,255,255', .14, .03], veil: 'rgba(0,0,0,.88)', spark: '#ffffff' } };
const C = { ...CLASSIC };
const LEVEL = { ok: '#35d07f', partial: '#fbb315', degraded: '#f18a59', down: '#ff5558', learning: '#8aa3b3' };

// 三種衛星的顏色
export const SAT = { starlink: '#4cc9ff', oneweb: '#7dea9a', geo: '#ffcf5c', tw: '#ff8ad8' };
export const VIEWS = { tw: [121, 24.4, 6.2], asia: [122, 17, 1.02], globe: [150, 18, .46] };

export class Globe {
  constructor(canvas, { land, cables, landings, onHover, motion, style }) {
    this.cv = canvas; this.cx = canvas.getContext('2d'); this.layer = document.createElement('canvas'); this.onHover = onHover;
    this.land = land.map(r => { const p = dense(r, 5); return geo(p.map(vec)); });
    this.cables = cables.map(c => ({ ...c, v: c.lines.filter(l => l.length > 1).map(l => geo(dense(l, 1.5).map(vec))) }));
    this.home = { ids: new Set(this.cables.filter(c => c.tw).map(c => c.id)), landings };
    this.faults = []; this.nodes = []; this.status = {}; this.hot = null; this.dirty = true;
    this.choose(null);
    [this.lon, this.lat, this.z] = VIEWS.asia;
    this.still = { matches: !motion };
    this.w = this.h = 0; this.slots = new Map(); this.widths = new Map(); this.sort();
    this.bind(); this.setStyle(style);
    new ResizeObserver(([e]) => { this.box = [e.contentRect.width, e.contentRect.height]; this.fit(); }).observe(canvas);
    let last = 0;
    const loop = t => {
      requestAnimationFrame(loop);
      // 操作中每次螢幕更新都重畫；閒置時最多約 60 幀，避免高更新率螢幕白白耗電
      const busy = this.dirty || this.anim || this.vel || this.zTo;
      // 自轉時每一格都要重畫，約每秒 30 格已足夠
      if (!busy && t - last < (this.auto || this.pace ? this.pace ?? 31 : 12)) return;
      this.frame(t, Math.min(50, t - last)); last = t;
    };
    requestAnimationFrame(loop);
  }
  /** 全螢幕展示時把文字與線條一起放大；k 為放大倍率 */
  fit() { if (!this.box) return; this.k = this.big ? Math.max(1, Math.min(2, this.box[1] / 880)) : 1; [this.w, this.h] = this.box.map(x => x / this.k); this.dirty = true; }
  setBig(on) { this.big = on; this.auto = null; this.fit(); }
  /** 自動轉動：turn 為每秒幾度；sway 為左右擺動的幅度 */
  setAuto(a) { this.auto = a; }
  sort() {
    const rank = { plan: 0, dom: 1, ok: 2, partial: 3, cut: 4 };
    this.order = [...this.mine].sort((a, b) => (rank[this.status[a.id]] ?? 2) - (rank[this.status[b.id]] ?? 2));
  }
  /** 突顯哪些海纜與登陸站：{ids, landings, places, all}，all 為全球海纜，mix 為台灣（同時保留延遲與障礙標籤）；null 為台灣；places 為其他國家畫面上的國名標籤 */
  choose(set) {
    const { ids, landings, places } = set ?? this.home; this.all = !!set?.all; this.mix = !!set?.mix;
    this.landings = landings.map(l => ({ ...l, v: vec(l.at) })); this.setPlaces(places);
    this.mine = this.cables.filter(c => ids.has(c.id)); this.others = this.cables.filter(c => !ids.has(c.id));
    this.flow = this.mine.flatMap(c => c.v.map(({ line }) => {
      const len = [0]; for (let i = 1; i < line.length; i++) len.push(len[i - 1] + Math.hypot(...line[i].map((x, k) => x - line[i - 1][k])) / D);
      return { c, line, len, total: len.at(-1), seed: Math.random() };
    })).filter(f => f.total > .4);
    this.hot = null; this.pxView = null; this.sort(); this.dirty = true;
  }
  setPlaces(places) { this.places = places?.map(p => ({ ...p, v: vec(p.at) })) ?? null; this.dirty = true; }
  /** 飛到能看見這些地點的位置 */
  frameOn(points) {
    const V = points.map(vec), c = V.reduce((s, v) => s.map((x, d) => x + v[d]), [0, 0, 0]), m = Math.hypot(...c) || 1;
    // 本土以外的零星島嶼不應把畫面拉太遠，取九成的範圍
    const far = V.map(v => Math.acos(Math.max(-1, Math.min(1, (v[0] * c[0] + v[1] * c[1] + v[2] * c[2]) / m)))).sort((a, b) => a - b), r = Math.max(.06, far[Math.floor((far.length - 1) * .9)]);
    // 範圍很大的國家不從極區正上方看，否則方位難以辨認
    const z = Math.max(.55, Math.min(5, .3 / Math.sin(Math.min(1.5, r)))), top = z < 1 ? 48 : 80;
    this.goto([Math.atan2(c[1], c[0]) / D, Math.max(-top, Math.min(top, Math.asin(c[2] / m) / D)), z]);
  }
  /** 是否顯示海纜；看 DNS 時整層關閉，兩種畫面不混在一起 */
  showCables(on) { if (this.bare === !on) return; this.bare = !on; this.hot = null; this.dirty = true; }
  /** 單獨突顯一條海纜，null 取消；points 為它的登陸站代號 */
  focusCable(id, points) { if (this.focus === id) return; this.focus = id; this.ends = id && points ? new Set(points) : null; this.dirty = true; }
  setData({ status, faults, nodes }) {
    this.status = status; this.sort();
    this.faults = faults.filter(f => f.at).map(f => ({ ...f, v: vec(f.at) }));
    this.nodes = nodes.map(n => ({ ...n, v: vec(n.at) }));
    this.dirty = true;
  }
  fly(name) { this.goto(VIEWS[name]); }
  goto([lon, lat, z]) {
    this.vel = this.zTo = null;
    const from = [this.lon, this.lat, this.z], d = ((lon - from[0] + 540) % 360) - 180;
    if (this.still.matches) { [this.lon, this.lat, this.z] = [lon, lat, z]; this.dirty = true; return; }
    this.anim = { t0: performance.now(), from, d, to: [lon, lat, z] };
  }
  /** own：自訂風格蓋在底稿上的顏色與燈光 */
  setStyle(name, own) { this.style = name; this.holo = name === 'holo'; Object.assign(C, CLASSIC, { speed: 1, lit: 1, flow: null }, THEMES[name], own); if (this.holo && !this.dots) this.scatter(); this.stars ??= Array.from({ length: 150 }, () => [Math.random(), Math.random(), Math.random()]); this.dirty = this.repaint = true; }
  /** 在陸地上平均撒點（費氏螺旋），以縮小的平面地圖判斷是不是陸地 */
  scatter() {
    const W = 1440, H = 720, c = document.createElement('canvas'); c.width = W; c.height = H;
    const g = c.getContext('2d', { willReadFrequently: true }); g.beginPath();
    for (const { line } of this.land) line.forEach((v, i) => { const x = (Math.atan2(v[1], v[0]) / D + 180) * 4, y = (90 - Math.asin(v[2]) / D) * 4; i ? g.lineTo(x, y) : g.moveTo(x, y); });
    g.fill('evenodd');
    const px = g.getImageData(0, 0, W, H).data, N = 26000, out = [];
    for (let i = 0; i < N; i++) {
      const z = 1 - 2 * (i + .5) / N, lo = (i * 137.50776405) % 360 - 180, r = Math.sqrt(1 - z * z);
      if (px[(Math.min(H - 1, Math.floor((90 - Math.asin(z) / D) * 4)) * W + Math.min(W - 1, Math.floor((lo + 180) * 4))) * 4 + 3] > 127) out.push(r * Math.cos(lo * D), r * Math.sin(lo * D), z);
    }
    this.dots = { levels: TOL.map(() => Float64Array.from(out)) };
  }
  /** 地球後方的星點，全息風格另有外圈刻度環 */
  drawBack(g, t, still) {
    const { w, h, R } = this, X = w / 2, Y = h / 2;
    g.fillStyle = '#cfeeff';
    for (const [a, b, s] of this.stars) {
      const x = ((a - this.lon / 360 * (.4 + s)) % 1 + 1) % 1 * w, y = ((b + this.lat / 360 * (.4 + s)) % 1 + 1) % 1 * h;
      if (Math.hypot(x - X, y - Y) < R) continue;
      g.globalAlpha = .2 + .6 * s * (still ? .7 : .5 + .5 * Math.sin(t / 700 + a * 40)); const q = .8 + s; g.fillRect(x, y, q, q);
    }
    if (this.holo && R < Math.hypot(w, h) / 1.7) {
      const ring = (r, width, dash, turn, color, alpha) => { g.beginPath(); g.setLineDash(dash.map(d => d * r * D)); g.lineDashOffset = still ? 0 : -t / 1000 * turn * r * D; g.lineWidth = width; g.strokeStyle = color; g.globalAlpha = alpha; g.arc(X, Y, r, 0, 2 * Math.PI); g.stroke(); };
      ring(R * 1.03, 4, [.3, 2.7], 1.5, C.glow, .55); ring(R * 1.052, 1.5, [70, 20, 10, 20], -7, '#9a7bff', .8); ring(R * 1.075, 2, [24, 156], 16, '#fff', .75);
      g.setLineDash([]);
    }
    g.globalAlpha = 1;
  }
  /** 全息風格：掃描經線、閃動的斷纜與光柱 */
  drawHolo(g, t, still) {
    if (!still) {
      g.lineWidth = 2; g.strokeStyle = C.glow;
      const lead = this.lon - 100 + (t / 38) % 200; // 由西往東掃過面向我們的半球
      for (let k = 0; k < 16; k++) {
        const lo = (lead - k * .9) * D, cl = Math.cos(lo), sl = Math.sin(lo); let pen = false; g.beginPath();
        for (let a = -88; a <= 88; a += 4) { const c = Math.cos(a * D), p = this.pr([c * cl, c * sl, Math.sin(a * D)]); if (p[2] <= 0) { pen = false; continue; } pen ? g.lineTo(p[0], p[1]) : g.moveTo(p[0], p[1]); pen = true; }
        g.globalAlpha = (k ? .15 : .6) * (1 - k / 16); g.stroke();
      }
      if (this.cutPath) { g.globalAlpha = .04 + .18 * (.5 + .5 * Math.sin(t / 260)); g.strokeStyle = C.cut; g.lineWidth = 6; g.stroke(this.cutPath); }
    }
    const beam = (v, color, tall) => {
      const a = this.pr(v), b = this.pr(v.map(x => x * (1 + tall / Math.max(.6, this.z)))); if (a[2] <= 0) return;
      const q = g.createLinearGradient(a[0], a[1], b[0], b[1] + .01); q.addColorStop(0, color); q.addColorStop(1, 'rgba(0,0,0,0)');
      g.strokeStyle = q; g.lineWidth = 3; g.globalAlpha = .9; g.beginPath(); g.moveTo(a[0], a[1]); g.lineTo(b[0], b[1]); g.stroke();
    };
    g.lineCap = 'round';
    if (!this.route && !this.bare) {
      if (this.places && !this.mix) for (const l of this.landings) if (l.own && (!this.ends || this.ends.has(l.id))) beam(l.v, C.glow, .05);
      for (const { n } of this.shown ?? []) beam(n.v, LEVEL[n.state], .13);
      for (const { f } of this.spots ?? []) beam(f.v, f.kind === 'cut' ? C.cut : C.partial, still ? .16 : .16 + .03 * Math.sin(t / 400));
      for (const { n, p } of this.shown ?? []) { const r = still ? 0 : t / 900; g.globalAlpha = .9; g.strokeStyle = LEVEL[n.state]; g.lineWidth = 1.5; g.beginPath(); for (const o of [0, 2.1, 4.2]) { g.moveTo(p[0] + 9 * Math.cos(r + o), p[1] + 9 * Math.sin(r + o)); g.arc(p[0], p[1], 9, r + o, r + o + 1.2); } g.stroke(); }
    }
    g.lineCap = 'butt'; g.globalAlpha = .85; g.fillStyle = C.glow; g.font = '12px Consolas, monospace'; g.textAlign = 'left';
    g.fillText(`${Math.abs(this.lat).toFixed(1)}°${this.lat < 0 ? 'S' : 'N'}  ${Math.abs(this.lon).toFixed(1)}°${this.lon < 0 ? 'W' : 'E'}  ×${this.z.toFixed(2)}`, 10, this.h - 12);
    g.globalAlpha = 1;
  }
  /** 雷達風格：距離圈、十字線與繞著圓心轉的掃描 */
  drawRadar(g, t, still) {
    const { w, h, R } = this, X = w / 2, Y = h / 2, r = Math.min(R, Math.hypot(w, h) / 2);
    g.save(); g.beginPath(); g.arc(X, Y, r, 0, 7); g.clip();
    g.strokeStyle = C.glow; g.lineWidth = 1; g.globalAlpha = .16; g.beginPath();
    for (const k of [.25, .5, .75]) { g.moveTo(X + r * k, Y); g.arc(X, Y, r * k, 0, 7); } g.moveTo(X - r, Y); g.lineTo(X + r, Y); g.moveTo(X, Y - r); g.lineTo(X, Y + r); g.stroke();
    if (!still) { const a = t / 900 % (2 * Math.PI), q = g.createConicGradient(a, X, Y); q.addColorStop(0, 'rgba(77,255,136,0)'); q.addColorStop(.8, 'rgba(77,255,136,0)'); q.addColorStop(1, 'rgba(77,255,136,.3)'); g.globalAlpha = 1; g.fillStyle = q; g.fillRect(0, 0, w, h); g.globalAlpha = .7; g.beginPath(); g.moveTo(X, Y); g.lineTo(X + Math.cos(a) * r, Y + Math.sin(a) * r); g.stroke(); }
    g.restore();
  }
  /** 極光風格：球緣外起伏的光幕，畫在地球後方 */
  drawCurtain(g, t, still) {
    const { w, h, R } = this, X = w / 2, Y = h / 2; if (R > Math.hypot(w, h) / 2) return;
    const s = still ? 3 : t * C.speed / 1000, f = C.flow?.map(c => [1, 3, 5].map(i => parseInt(c.slice(i, i + 2), 16)).join()); g.globalCompositeOperation = 'lighter'; g.globalAlpha = C.lit;
    [['70,245,190', .5, .30, 1], ['130,85,255', .42, .42, -.8], ['245,90,200', .28, .5, .6]].forEach(([c, al, tall, dir], n) => {
      if (f) c = f[n % 2];
      const q = g.createRadialGradient(X, Y, R * .98, X, Y, R * (1 + tall)); q.addColorStop(0, `rgba(${c},${al})`); q.addColorStop(.3, `rgba(${c},${al * .4})`); q.addColorStop(1, `rgba(${c},0)`);
      g.beginPath(); for (let i = 0; i <= 120; i++) { const a = i * Math.PI / 60, k = .5 + .28 * Math.sin(a * 3 + s * .9 * dir + n * 2) + .22 * Math.sin(a * 7 - s * 1.5 * dir + n), r = R * (1 + tall * Math.max(.04, k)); g[i ? 'lineTo' : 'moveTo'](X + r * Math.cos(a), Y + r * Math.sin(a)); }
      g.closePath(); g.fillStyle = q; g.fill();
    });
    g.globalAlpha = 1;
    g.globalCompositeOperation = 'source-over';
  }
  /** 掃過地圖的色光；亮度壓低，不影響判讀障礙的顏色 */
  drawWash(g, t, still, rgb) {
    const { w, h, R } = this, X = w / 2, Y = h / 2, s = still ? 2 : t * C.speed / 1000, F = C.flow, f = F?.map(c => [1, 3, 5].map(i => parseInt(c.slice(i, i + 2), 16)).join());
    g.save(); g.globalAlpha = C.lit; g.beginPath(); g.arc(X, Y, R, 0, 7); g.clip(); g.globalCompositeOperation = 'lighter';
    if (rgb) { const o = (s / 5) % 1, q = g.createLinearGradient(-w * o, 0, w * (2 - o), h * .35); for (let i = 0; i <= 12; i++) q.addColorStop(i / 12, f ? `rgba(${f[(i >> 1) % 2]},.12)` : `hsla(${i * 60 % 360},100%,50%,.12)`); g.fillStyle = q; g.fillRect(0, 0, w, h); }
    else for (const [c, a, b, p] of [['60,240,180', .5, .37, 0], ['140,90,255', .41, .53, 2.1], ['240,85,195', .33, .45, 4]].map((x, i) => f ? [f[i % 2], ...x.slice(1)] : x)) { // 斜向的長條光帶來回擺動
      const x = X + Math.sin(s * a + p) * w * .5, y = Y + Math.cos(s * b + p) * h * .22, r = Math.max(w, h) * .55, q = g.createRadialGradient(0, 0, 0, 0, 0, r); q.addColorStop(0, `rgba(${c},.34)`); q.addColorStop(1, `rgba(${c},0)`);
      g.save(); g.translate(x, y); g.rotate(.35 + Math.sin(s * .3 + p) * .25); g.scale(.34, 1.2); g.fillStyle = q; g.fillRect(-r, -r, 2 * r, 2 * r); g.restore();
    }
    g.restore();
  }
  /** RGB 風格：繞著球緣轉的彩虹光圈 */
  drawRainbow(g, t, still) {
    const { w, h, R } = this, X = w / 2, Y = h / 2; if (R > Math.hypot(w, h) / 2) return;
    const q = g.createConicGradient(still ? 0 : t * C.speed / 900 % (2 * Math.PI), X, Y); for (let i = 0; i <= 12; i++) q.addColorStop(i / 12, C.flow ? C.flow[(i >> 1) % 2] : `hsl(${i * 30},100%,58%)`);
    g.strokeStyle = q; for (const [wd, al] of [[54, .07], [34, .11], [18, .2], [5, 1]]) { g.lineWidth = wd; g.globalAlpha = al * C.lit; g.beginPath(); g.arc(X, Y, R + 2, 0, 7); g.stroke(); } g.globalAlpha = 1;
  }
  /** 藍圖風格：球緣外的角度刻度 */
  drawTicks(g) {
    const { w, h, R } = this, X = w / 2, Y = h / 2; g.strokeStyle = C.coast; g.fillStyle = C.coast; g.lineWidth = 1; g.globalAlpha = .7; g.font = '10px Consolas, monospace'; g.textAlign = 'center'; g.beginPath();
    for (let a = 0; a < 360; a += 5) { const c = Math.cos(a * D), s = Math.sin(a * D), o = a % 30 ? a % 10 ? 4 : 7 : 12; g.moveTo(X + c * (R + 5), Y - s * (R + 5)); g.lineTo(X + c * (R + 5 + o), Y - s * (R + 5 + o)); if (a % 30 === 0) g.fillText(a + '°', X + c * (R + 28), Y - s * (R + 28) + 3); }
    g.moveTo(X + R + 5, Y); g.arc(X, Y, R + 5, 0, 7); g.stroke(); g.globalAlpha = 1; g.textAlign = 'left';
  }
  setMotion(on) { this.still.matches = !on; this.dirty = true; }
  /**
   * 以拱起的大圓弧畫出路徑。routes：[[{name, at, icons, dash, skip}]]，同名地點合併；
   * dash 表示到這一點是推估，skip 表示這一段改由海纜區段表示。
   * via：從上一點過來的實際走法（經緯度清單），沒有時畫成弧線。
   * segs：[{id, path, cut}]，可能經過的海纜區段；其他海纜變暗。
   */
  setRoutes(routes, fly, segs = [], live = false) {
    routes = routes?.filter(r => r.length) ?? [];
    const key = routes.length ? JSON.stringify([routes, segs.map(s => [s.id, s.cut, s.path.at(-1)])], (k, v) => k === 'via' && v ? [v.length, v[v.length >> 1]] : v) : null; if (key === this.routeKey && !fly) return;
    const old = live && this.route?.live ? this.route : null, now = performance.now();
    this.routeKey = key; this.route = null; this.dirty = true; if (!key) return;
    const stops = new Map(), lines = new Map();
    for (const pts of routes) {
      const V = pts.map(p => vec(p.at)); let line = [], name = '';
      const flush = dash => { if (line.length) lines.set(name + !!dash + (pts[0].tone ?? ''), { line, dash: !!dash, tone: pts[0].tone, wide: pts[0].wide, pace: pts.some(p => p.via) ? 3 : 1 }); line = []; name = ''; };
      const tone = pts[0].tone, lift = tone ? pts[0].lift : 1; // 比較前後路徑時以顏色與弧高區分
      pts.forEach((p, i) => { const s = stops.get(p.name) ?? { name: p.name, v: V[i], icons: [] }; for (const k of p.icons ?? []) if (!s.icons.includes(k)) s.icons.push(k); stops.set(p.name, s); });
      for (let i = 1; i < V.length; i++) {
        if (i > 1 && !!pts[i].dash !== !!pts[i - 1].dash) flush(pts[i - 1].dash);
        if (pts[i].skip) { flush(pts[i].dash); continue; }
        const a = V[i - 1], b = V[i], w = Math.acos(Math.max(-1, Math.min(1, a[0] * b[0] + a[1] * b[1] + a[2] * b[2]))), n = Math.max(2, Math.ceil(w / D / 1.5));
        name += `${pts[i - 1].name}>${pts[i].name}|`;
        if (pts[i].via) { const v = dense(near180(pts[i].via), .7).map(vec); for (const p of line.length ? v.slice(1) : v) line.push(p.map(x => x * 1.002)); continue; }
        for (let k = line.length ? 1 : 0; k <= n; k++) { const q = k / n, s = Math.sin(w) || 1, f = Math.sin((1 - q) * w) / s, h = Math.sin(q * w) / s, up = 1 + Math.min(.16, w * .16) * lift * Math.sin(Math.PI * q); line.push(a.map((x, d) => (x * f + b[d] * h) * up)); }
      }
      flush(pts.at(-1).dash);
    }
    this.route = { lines: [...lines.values()], stops: [...stops.values()], segs: segs.map(s => ({ ...s, g: geo(s.path.map(vec)) })) };
    if (live) { // 新出現的線由起點長出來，結束的線淡出
      const was = new Map(old?.lines.map(l => [l.key, l.born]));
      this.route.live = true;
      this.route.lines = [...lines].map(([key, l]) => ({ ...l, key, born: was.get(key) ?? now }));
      this.route.gone = old ? [...old.gone.filter(l => now - l.end < 1500), ...old.lines.filter(l => !lines.has(l.key)).map(l => ({ ...l, end: now }))] : [];
    }
    const V = [...this.route.stops.map(s => s.v), ...this.route.lines.flatMap(l => l.pace > 1 ? l.line.filter((_, k) => k % 24 === 12) : [])];
    if (!fly) return;
    const c = V.reduce((s, v) => s.map((x, d) => x + v[d]), [0, 0, 0]), m = Math.hypot(...c) || 1;
    const spread = Math.max(.12, ...V.map(v => Math.acos(Math.max(-1, Math.min(1, (v[0] * c[0] + v[1] * c[1] + v[2] * c[2]) / m)))));
    this.goto([Math.atan2(c[1], c[0]) / D, Math.asin(c[2] / m) / D, Math.max(.44, Math.min(1.6, .36 / Math.sin(Math.min(1.5, spread))))]);
  }
  zoom(f) {
    this.anim = null; const z = Math.max(.4, Math.min(30, (this.zTo ?? this.z) * f));
    if (this.still.matches) this.z = z; else this.zTo = z;
    this.dirty = true;
  }
  basis() {
    const lo = this.lon * D, la = this.lat * D, sl = Math.sin(lo), cl = Math.cos(lo), sp = Math.sin(la), cp = Math.cos(la);
    this.R = this.h * this.z; this.e = [-sl, cl, 0]; this.n = [-sp * cl, -sp * sl, cp]; this.u = [cp * cl, cp * sl, sp];
  }
  pr(v) {
    const { e, n, u, R } = this;
    return [this.w / 2 + (v[0] * e[0] + v[1] * e[1]) * R, this.h / 2 - (v[0] * n[0] + v[1] * n[1] + v[2] * n[2]) * R, v[0] * u[0] + v[1] * u[1] + v[2] * u[2]];
  }
  /** 整條線都在背面或畫面外就不必處理 */
  hidden(o) {
    const { c, far, sin } = o, { e, n, u, R } = this;
    if (c[0] * u[0] + c[1] * u[1] + c[2] * u[2] < -sin) return true;
    const x = (c[0] * e[0] + c[1] * e[1]) * R, y = (c[0] * n[0] + c[1] * n[1] + c[2] * n[2]) * R, r = far * R + 8;
    return Math.abs(x) > this.w / 2 + r || Math.abs(y) > this.h / 2 + r;
  }
  /** 投影到共用緩衝區，避免每一幀配置數萬個小陣列 */
  project(o) {
    const a = o.levels[this.lod], N = a.length / 3, { e, n, u, R } = this, X = this.w / 2, Y = this.h / 2;
    if (N > PX.length) { PX = new Float64Array(N * 2); PY = new Float64Array(N * 2); PZ = new Float64Array(N * 2); }
    for (let i = 0, k = 0; i < N; i++, k += 3) {
      const x = a[k], y = a[k + 1], z = a[k + 2];
      PX[i] = X + (x * e[0] + y * e[1]) * R; PY[i] = Y - (x * n[0] + y * n[1] + z * n[2]) * R; PZ[i] = x * u[0] + y * u[1] + z * u[2];
    }
    return N;
  }
  path(g, o) {
    if (this.hidden(o)) return;
    const N = this.project(o); let pen = false;
    for (let i = 0; i < N; i++) { if (PZ[i] <= 0) pen = false; else if (pen) g.lineTo(PX[i], PY[i]); else { g.moveTo(PX[i], PY[i]); pen = true; } }
  }
  drawStatic() {
    if (!this.w || !this.h) return; let dpr = Math.min(2, devicePixelRatio || 1) * (this.k ?? 1);
    if (this.big) dpr = Math.min(dpr, Math.sqrt(4.2e6 / (this.w * this.h))); // 高解析度螢幕上避免每格重畫太多像素
    for (const c of [this.cv, this.layer]) { const W = Math.round(this.w * dpr), H = Math.round(this.h * dpr); if (c.width !== W || c.height !== H) { c.width = W; c.height = H; } }
    this.dpr = dpr; this.basis(); this.view = (this.view ?? 0) + 1;
    this.lod = 0; for (let i = 1; i < TOL.length; i++) if (TOL[i] * this.R * D < .9) this.lod = i;
    const g = this.layer.getContext('2d'), { w, h, R } = this, X = w / 2, Y = h / 2;
    g.setTransform(dpr, 0, 0, dpr, 0, 0); g.clearRect(0, 0, w, h);
    if (R < Math.hypot(w, h)) { // 大氣光暈
      const a = g.createRadialGradient(X, Y, R * .96, X, Y, R * 1.14);
      const [p, q, i, o] = C.halo;
      a.addColorStop(0, `rgba(${p},${i})`); a.addColorStop(.35, `rgba(${q},${o})`); a.addColorStop(1, `rgba(${q},0)`);
      g.fillStyle = a; g.fillRect(0, 0, w, h);
      if (this.style === 'blueprint') this.drawTicks(g);
    }
    const sea = g.createRadialGradient(X - R * .3, Y - R * .4, 0, X, Y, R);
    sea.addColorStop(0, C.sea[0]); sea.addColorStop(.75, C.sea[1]); sea.addColorStop(1, C.sea[2]);
    g.fillStyle = sea; g.beginPath(); g.arc(X, Y, R, 0, 7); g.fill();
    // 經緯線
    g.strokeStyle = C.grid; g.lineWidth = 1; g.beginPath();
    const st = this.z > 3 ? 2 : 15, near = this.z > 3 ? 12 : 180, la0 = Math.round(this.lat / st) * st, lo0 = Math.round(this.lon / st) * st;
    const gk = `${st},${la0},${lo0}`;
    if (gk !== this.gridKey) {
      this.gridKey = gk; this.grid = []; const lim = Math.min(near, 90), seg = st / 4, add = l => this.grid.push({ levels: TOL.map(() => Float64Array.from(l.flat())), c: [0, 0, 0], far: 2, sin: 1 });
      for (let a = la0 - lim; a <= la0 + lim; a += st) if (Math.abs(a) < 90) { const l = []; for (let o = lo0 - near; o <= lo0 + near; o += seg) l.push(vec([o, a])); add(l); }
      for (let o = lo0 - near; o < lo0 + near; o += st) { const l = []; for (let a = Math.max(-85, la0 - lim); a <= Math.min(85, la0 + lim); a += seg) l.push(vec([o, a])); add(l); }
    }
    for (const l of this.grid) this.path(g, l);
    g.stroke();
    // 陸地：略過背面的點，離開與回到正面之間沿球緣走較短的弧。
    // 若把背面的點直接推到球緣，包含對蹠點的大陸（台灣對面是南美洲）會繞滿整圈，使陸海反色。
    g.beginPath();
    for (const ring of this.land) {
      if (this.hidden(ring)) continue;
      const N = this.project(ring); let first = -1;
      for (let i = 0; i < N; i++) if (PZ[i] > 0 && PZ[i ? i - 1 : N - 1] <= 0) { first = i; break; }
      if (first < 0) { if (PZ[0] > 0) { g.moveTo(PX[0], PY[0]); for (let i = 1; i < N; i++) g.lineTo(PX[i], PY[i]); g.closePath(); } continue; }
      const ang = i => Math.atan2(PY[i] - Y, PX[i] - X); let exit = null, enter0 = null;
      const arc = (from, to) => { const d = ((to - from + 3 * Math.PI) % (2 * Math.PI)) - Math.PI, n = Math.ceil(Math.abs(d) / .05); for (let k = 0; k <= n; k++) { const q = from + d * (n ? k / n : 0); g.lineTo(X + R * Math.cos(q), Y + R * Math.sin(q)); } };
      for (let k = 0; k < N; k++) {
        const i = (first + k) % N, prev = i ? i - 1 : N - 1;
        if (PZ[i] > 0) {
          if (PZ[prev] <= 0) { if (enter0 === null) { enter0 = ang(i); g.moveTo(X + R * Math.cos(enter0), Y + R * Math.sin(enter0)); } else arc(exit, ang(i)); }
          g.lineTo(PX[i], PY[i]);
        } else if (PZ[prev] > 0) exit = ang(prev);
      }
      arc(exit, enter0); g.closePath();
    }
    g.fillStyle = C.land; g.fill(); g.strokeStyle = C.coast; g.lineWidth = .8; g.stroke();
    if (this.holo && this.z < 4) {
      const N = this.project(this.dots), q = Math.max(1.1, Math.min(2.6, R / 330));
      for (const [lo, hi, al] of [[.02, .45, .4], [.45, 1.1, .85]]) { g.beginPath(); for (let i = 0; i < N; i++) if (PZ[i] > lo && PZ[i] <= hi && PX[i] > 0 && PX[i] < w && PY[i] > 0 && PY[i] < h) g.rect(PX[i] - q / 2, PY[i] - q / 2, q, q); g.globalAlpha = al; g.fillStyle = '#38c6d2'; g.fill(); }
      g.globalAlpha = 1;
    }
    this.cutPath = null;
    if (this.bare) return this.labels(g);
    if (this.holo && !this.route) { this.cutPath = new Path2D(); for (const c of this.order) if (this.status[c.id] === 'cut' && (!this.focus || c.id === this.focus)) for (const l of c.v) this.path(this.cutPath, l); }
    g.strokeStyle = C.other; g.lineWidth = .8; g.beginPath();
    for (const c of this.others) for (const l of c.v) this.path(g, l);
    g.stroke();
    g.lineJoin = 'round';
    // 全球海纜有數百條，同色的合併成一次描繪，拖曳時才順暢
    const sets = [], same = new Map();
    for (const c of this.order) {
      const s = this.status[c.id] ?? 'ok';
      if (!this.all || c.id === this.focus || s === 'cut' || s === 'partial') sets.push([s, [c], c.id]);
      else if (same.has(s)) same.get(s).push(c); else { const list = [c]; same.set(s, list); sets.push([s, list, null]); }
    }
    if (this.all && this.focus) sets.sort((a, b) => (a[2] === this.focus) - (b[2] === this.focus));
    for (const [s, list, id] of sets) {
      g.beginPath(); for (const c of list) for (const l of c.v) this.path(g, l);
      g.strokeStyle = C[s]; g.setLineDash(s === 'plan' ? [4, 5] : []);
      const dim = this.focus ? (id === this.focus ? 1 : .13) : this.route ? .13 : 1;
      if (s !== 'plan' || this.all && id && id === this.focus) { g.globalAlpha = (this.all ? .1 : .16) * dim; g.lineWidth = this.all ? 5 : 7; g.stroke(); }
      g.globalAlpha = (s === 'plan' ? .7 : .95) * dim; if (this.all && id && id === this.focus) { g.globalAlpha = 1; if (s === 'plan') g.strokeStyle = '#e4f4fb'; g.lineWidth = 2.6; } else g.lineWidth = s === 'plan' ? 1 : s === 'cut' || s === 'partial' ? 2.2 : this.all && id !== this.focus ? 1.1 : 1.4; g.stroke();
      g.globalAlpha = 1;
    }
    g.setLineDash([]);
    if (this.places) this.drawPorts(g);
    else if (this.z > 3) for (const l of this.landings) { const p = this.pr(l.v); l.p = p; if (p[2] > 0) { g.beginPath(); g.arc(p[0], p[1], 3.5, 0, 7); g.fillStyle = C.bg; g.fill(); g.strokeStyle = C.port; g.lineWidth = 1.2; g.stroke(); } }
    this.labels(g);
  }
  /** 選其他國家時，不論遠近都畫出登陸站；自家的較亮 */
  drawPorts(g) {
    const q = Math.max(1.6, Math.min(3.6, 2 * this.z + .8));
    for (const own of [false, true]) {
      g.beginPath();
      for (const l of this.landings) { if (!!l.own !== own || this.ends && !this.ends.has(l.id)) continue; const p = l.p = this.pr(l.v); if (p[2] > 0) { g.moveTo(p[0] + q, p[1]); g.arc(p[0], p[1], q, 0, 7); } }
      g.fillStyle = own ? '#eafcff' : C.bg; g.fill(); g.strokeStyle = own ? C.glow : '#8fb4c8'; g.lineWidth = 1.3; g.stroke();
    }
  }
  image(id) {
    this.images ??= new Map(); let im = this.images.get(id);
    if (!im) { im = new Image(); im.onload = () => { this.dirty = true; }; im.src = `icons/${id}.png`; this.images.set(id, im); }
    return im;
  }
  labels(g) {
    const boxes = [], hit = r => boxes.some(b => r[0] < b[2] && r[2] > b[0] && r[1] < b[3] && r[3] > b[1]);
    const on = p => p[2] > .08 && p[0] > 8 && p[0] < this.w - 8 && p[1] > 8 && p[1] < this.h - 8;
    const put = (x, y, text, color, gap, key = text, icons = []) => {
      let tw = this.widths.get(text); if (tw === undefined) { if (this.widths.size > 500) this.widths.clear(); this.widths.set(text, tw = g.measureText(text).width); }
      // 優先沿用上一幀的方位，拖曳時標籤才不會跳來跳去
      const text0 = tw, extra = icons.length ? 23 : 0; tw = Math.max(tw, icons.length * 22 - 2);
      const at = [[gap, 4], [-gap - tw, 4], [-tw / 2, -gap - 3 - extra], [-tw / 2, gap + 11]], was = this.slots.get(key) ?? 0;
      for (const i of [was, 0, 1, 2, 3]) {
        const [dx, dy] = at[i];
        const r = [x + dx - 3, y + dy - 12, x + dx + tw + 3, y + dy + 4 + extra];
        if (r[0] < 0 || r[2] > this.w || r[1] < 0 || r[3] > this.h || hit(r)) continue;
        boxes.push(r); g.lineWidth = 4; g.strokeStyle = C.veil; g.strokeText(text, x + dx, y + dy); g.fillStyle = color; g.fillText(text, x + dx, y + dy); this.slots.set(key, i);
        icons.forEach((id, k) => { const im = this.image(id); if (im.complete && im.naturalWidth) g.drawImage(im, x + dx + k * 22, y + dy + 6, 20, 20); });
        return;
      }
    };
    g.font = '600 13px Bahnschrift, "Microsoft JhengHei UI", sans-serif'; g.lineJoin = 'round';
    // 路由停靠點優先標示，並暫時隱藏其他標籤
    if (this.route) {
      const on2 = this.route.stops.map(s => ({ s, p: this.pr(s.v) })).filter(x => on(x.p));
      for (const { p } of on2) boxes.push([p[0] - 6, p[1] - 6, p[0] + 6, p[1] + 6]);
      for (const { s, p } of on2) put(p[0], p[1], s.name, '#ecd9ff', 11, 'r:' + s.name, s.icons);
      this.spots = []; this.shown = []; return;
    }
    if (this.marks) for (const { m, p } of this.marks.filter(m => m.name && (!m.near || this.z >= m.near)).sort((a, b) => (a.near ?? 0) - (b.near ?? 0)).map(m => ({ m, p: this.pr(m.v) })).filter(x => on(x.p))) { boxes.push([p[0] - 8, p[1] - 8, p[0] + 8, p[1] + 8]); put(p[0], p[1], m.name, C.ink, 13, 'm:' + m.key); }
    if (this.bare) { this.spots = []; this.shown = []; return; }
    this.spots = this.faults.map(f => ({ f, p: this.pr(f.v) })).filter(s => on(s.p));
    for (const s of this.spots) boxes.push([s.p[0] - 9, s.p[1] - 9, s.p[0] + 9, s.p[1] + 9]);
    const tagFaults = () => {
      const groups = [];
      for (const s of this.spots) { const q = groups.find(q => Math.hypot(q.p[0] - s.p[0], q.p[1] - s.p[1]) < 34); q ? q.n.add(s.f.code ?? s.f.name) : groups.push({ p: s.p, n: new Set([s.f.code ?? s.f.name]) }); }
      for (const q of groups) put(q.p[0], q.p[1], [...q.n].join('、'), C.ink, 14);
    };
    const tagNodes = () => { for (const s of this.shown) { const k = this.mix && this.places.find(p => p.node === s.n.id)?.count; put(s.p[0], s.p[1], `${s.n.name} ${s.n.rtt == null ? '無回應' : Math.round(s.n.rtt) + ' ms'}${k ? `・${k} 條` : ''}`, C.ink, 11, s.n.name); } };
    this.shown = (!this.places || this.mix) && this.z < 3 ? this.nodes.map(n => ({ n, p: this.pr(n.v) })).filter(s => on(s.p)) : [];
    for (const s of this.shown) boxes.push([s.p[0] - 6, s.p[1] - 6, s.p[0] + 6, s.p[1] + 6]);
    if (this.mix) { tagFaults(); tagNodes(); }
    if (this.places) { // 國名優先，再由剩下的空間標登陸站
      const font = g.font, tagged = new Set(this.mix ? this.shown.map(s => s.n.id) : []);
      for (const s of this.places.map(s => ({ s, p: this.pr(s.v) })).filter(x => on(x.p) && !tagged.has(x.s.node))) if (!this.ends || s.s.own || this.landings.some(l => l.in === s.s.id && this.ends.has(l.id))) { g.font = s.s.own ? '700 17px Bahnschrift, "Microsoft JhengHei UI", sans-serif' : font; this.widths.delete(s.s.text); put(s.p[0], s.p[1], s.s.text, s.s.own ? '#fff' : '#ffd9a0', 7, 'c:' + s.s.id); }
      g.font = '12px Bahnschrift, "Microsoft JhengHei UI", sans-serif'; let left = this.mix && this.z <= 3 && !this.ends ? 0 : this.ends ? 40 : Math.round(8 + 14 * this.z);
      for (const l of this.landings) { if (left <= 0) break; if (this.ends ? !this.ends.has(l.id) : !l.own) continue; const p = this.pr(l.v); if (!on(p) || p[2] < .25) continue; const n = boxes.length; put(p[0], p[1], l.short, 'rgba(207,235,247,.85)', 7, 'l:' + l.id); if (boxes.length > n) left--; }
      g.font = font;
    }
    if (!this.mix) { tagFaults(); tagNodes(); }
  }
  /** 慣性滑動與平滑縮放，依實際經過時間計算，幀率高低手感一致 */
  glide(dt) {
    if (this.vel) {
      const v = this.vel; this.turn(v[0] * dt, v[1] * dt);
      const f = Math.exp(-dt / 260); v[0] *= f; v[1] *= f; if (Math.hypot(v[0], v[1]) < .012) this.vel = null;
    }
    if (this.zTo) {
      const r = Math.log(this.zTo / this.z);
      if (Math.abs(r) < .002) { this.z = this.zTo; this.zTo = null; } else this.z *= Math.exp(r * (1 - Math.exp(-dt / 75)));
      this.dirty = true;
    }
  }
  /** 依畫面像素轉動 */
  turn(dx, dy) {
    const k = 1 / (this.h * this.z * D);
    this.lon = ((this.lon - dx * k / Math.max(.3, Math.cos(this.lat * D)) + 540) % 360) - 180;
    this.lat = Math.max(-80, Math.min(80, this.lat + dy * k)); this.dirty = true;
  }
  frame(t, dt = 16) {
    if (!this.w || !this.h) return; // 分頁隱藏時不繪製
    this.glide(dt);
    if (this.anim) {
      const a = this.anim, k = Math.min(1, (t - a.t0) / 1100), s = k < 0 ? 0 : k * k * (3 - 2 * k);
      this.lon = ((a.from[0] + a.d * s + 540) % 360) - 180; this.lat = a.from[1] + (a.to[1] - a.from[1]) * s; this.z = a.from[2] * (a.to[2] / a.from[2]) ** s;
      this.dirty = true; if (k >= 1) this.anim = null;
    }
    if (this.auto && !this.anim && !this.vel && !this.still.matches) {
      const a = this.auto; a.t = (a.t ?? 0) + dt; a.base ??= this.lon;
      this.lon = ((a.base + (a.turn ? a.turn * a.t / 1000 : a.sway * Math.sin(a.t / 5000)) + 540) % 360 + 360) % 360 - 180; this.dirty = true;
    }
    const moved = this.dirty; if (moved) { this.dirty = false; this.drawStatic(); }
    if ((this.still.matches && !moved && !this.repaint)) return;
    this.repaint = false;
    const g = this.cx, still = this.still.matches;
    g.setTransform(1, 0, 0, 1, 0, 0); g.clearRect(0, 0, this.cv.width, this.cv.height);
    if (this.holo || this.style === 'aurora' || this.style === 'rgb') { g.setTransform(this.dpr, 0, 0, this.dpr, 0, 0); if (this.style === 'rgb') this.drawRainbow(g, t, still); else this.drawBack(g, t, still); if (this.style === 'aurora') this.drawCurtain(g, t, still); g.setTransform(1, 0, 0, 1, 0, 0); }
    g.drawImage(this.layer, 0, 0); g.setTransform(this.dpr, 0, 0, this.dpr, 0, 0);
    if (this.holo) this.drawHolo(g, t, still); if (this.style === 'radar') this.drawRadar(g, t, still); if (this.style === 'aurora' || this.style === 'rgb') this.drawWash(g, t, still, this.style === 'rgb');
    if (this.hot) { const c = this.mine.find(x => x.id === this.hot); g.beginPath(); for (const l of c.v) this.path(g, l); g.strokeStyle = '#fff'; g.lineWidth = 2.5; g.stroke(); }
    if (this.route) this.drawRoute(g, t, still);
    if (this.sky) this.drawSky(g);
    if (this.storms) this.drawStorms(g, t, still);
    if (this.marks) this.drawMarks(g, t, still);
    if (this.sats) this.drawSats(g, still);
    if (!still && !this.bare) {
      const speed = Math.min(9, 5 / this.z), gap = Math.max(1.6, 16 / this.z);
      const halo = new Path2D(), core = new Path2D(), W = this.w, H = this.h; // 合併成兩次填色
      const hues = this.style === 'rgb' && Array.from({ length: 12 }, () => new Path2D()); // 光點依畫面位置變色，像燈條一樣掃過；紅、黃留給障礙
      const tail = this.holo ? [new Path2D(), new Path2D(), new Path2D()] : null, back = Math.min(1.1, .9 / this.z);
      const at = (f, d) => { let lo = 0, hi = f.len.length - 1; while (hi - lo > 1) { const m = (lo + hi) >> 1; f.len[m] <= d ? lo = m : hi = m; } const k = (d - f.len[lo]) / (f.len[hi] - f.len[lo] || 1), a = f.line[lo], b = f.line[hi]; return this.pr([a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k, a[2] + (b[2] - a[2]) * k]); };
      for (const f of this.flow) {
        if (['plan', 'partial', 'cut'].includes(this.status[f.c.id]) || (this.focus ? f.c.id !== this.focus : this.route)) continue;
        for (let d = (t / 1000 * speed + f.seed * gap) % gap; d < f.total; d += gap) {
          const p = at(f, d);
          if (hues) { if (p[2] > 0 && p[0] > -4 && p[1] > -4 && p[0] < W + 4 && p[1] < H + 4) { const k = hues[Math.floor((((p[0] / W - t * C.speed / 2500) % 1 + 1) % 1) * 12)], r = this.pr2(at, f, d, back * 2.4); k.moveTo(p[0], p[1]); k.lineTo(r[0], r[1]); } continue; }
          if (p[2] > 0 && p[0] > -4 && p[1] > -4 && p[0] < W + 4 && p[1] < H + 4) { halo.moveTo(p[0] + 3.6, p[1]); halo.arc(p[0], p[1], 3.6, 0, 7); core.moveTo(p[0] + 1.4, p[1]); core.arc(p[0], p[1], 1.4, 0, 7);
            if (tail) { let q = p; for (let j = 0; j < 3; j++) { const e = d - (j + 1) * back; if (e < 0) break; const r = at(f, e); if (r[2] <= 0) break; tail[j].moveTo(q[0], q[1]); tail[j].lineTo(r[0], r[1]); q = r; } }
          }
        }
      }
      if (tail) { g.strokeStyle = '#d6fffb'; tail.forEach((p, j) => { g.globalAlpha = .85 - j * .3; g.lineWidth = 2.8 - j * .7; g.stroke(p); }); }
      if (hues) { g.lineCap = 'round'; hues.forEach((p, i) => { g.strokeStyle = C.flow ? alarming(C.flow[i % 6 < 3 ? 0 : 1]) ? C.ok : C.flow[i % 6 < 3 ? 0 : 1] : `hsl(${95 + i * 20},100%,66%)`; g.lineWidth = 7; g.globalAlpha = .25; g.stroke(p); g.lineWidth = 3; g.globalAlpha = 1; g.stroke(p); }); g.lineCap = 'butt'; }
      g.fillStyle = C.spark; g.globalAlpha = .28; g.fill(halo); g.globalAlpha = 1; g.fill(core);
    }
    if (this.places && !(this.mix && this.z <= 3) && !still && !this.bare && !this.route) { // 自家登陸站輪流發出波紋
      g.strokeStyle = C.glow; g.lineWidth = 1.2;
      this.landings.forEach((l, i) => { if (!l.own || !l.p || l.p[2] <= 0 || this.ends && !this.ends.has(l.id)) return; const k = (t / 3200 + i * .37) % 1; g.globalAlpha = (1 - k) * .6; g.beginPath(); g.arc(l.p[0], l.p[1], 3 + k * 13, 0, 7); g.stroke(); }); g.globalAlpha = 1;
    }
    for (const { n, p } of this.shown ?? []) { g.strokeStyle = LEVEL[n.state]; g.lineWidth = 2; g.fillStyle = C.bg; g.beginPath(); g.arc(p[0], p[1], 4.5, 0, 7); g.fill(); g.stroke(); }
    (this.spots ?? []).forEach(({ f, p }, i) => {
      const col = f.kind === 'cut' ? C.cut : C.partial;
      if (!still) for (const o of [0, .5]) { const k = (t / 2600 + o + i * .17) % 1; g.globalAlpha = (1 - k) * .75; g.strokeStyle = col; g.lineWidth = 1.5; g.beginPath(); g.arc(p[0], p[1], 7 + k * 26, 0, 7); g.stroke(); }
      g.globalAlpha = 1; g.fillStyle = C.bg; g.strokeStyle = col; g.lineWidth = 2; g.beginPath(); g.arc(p[0], p[1], 7, 0, 7); g.fill(); g.stroke();
      g.beginPath(); g.moveTo(p[0] - 2.5, p[1] - 2.5); g.lineTo(p[0] + 2.5, p[1] + 2.5); g.moveTo(p[0] + 2.5, p[1] - 2.5); g.lineTo(p[0] - 2.5, p[1] + 2.5); g.stroke();
    });
  }
  /** 光點後方 back 處的位置，轉到背面時退回光點本身 */
  pr2(at, f, d, back) { const r = at(f, Math.max(0, d - back)); return r[2] > 0 ? r : at(f, d); }
  drawRoute(g, t, still) {
    // 拱起的弧可能超出球緣，仍在畫面上可見
    // 可能的海纜區段：虛線往目的地方向流動
    const one = this.route.segs.length === 1;
    for (const s of this.route.segs) {
      g.beginPath(); this.path(g, s.g); g.lineJoin = 'round'; g.strokeStyle = s.cut ? C.cut : one ? C.glow : C.ok;
      g.globalAlpha = s.cut ? .12 : .22; g.lineWidth = one ? 9 : 6; g.stroke();
      g.setLineDash([10, 6]); g.lineDashOffset = still ? 0 : -t / 45; g.globalAlpha = s.cut && !one ? .55 : 1; g.lineWidth = one ? 3 : 2; g.stroke();
      g.setLineDash([]); g.globalAlpha = 1;
    }
    if (!still) for (const l of this.route.gone ?? []) {
      const k = 1 - (t - l.end) / 1500; if (k <= 0) continue;
      g.beginPath(); let pen = false; for (const v of l.line) { const p = this.pr(v); if (p[2] <= 0) { pen = false; continue; } pen ? g.lineTo(p[0], p[1]) : g.moveTo(p[0], p[1]); pen = true; }
      g.globalAlpha = k * .7; g.strokeStyle = '#c48cff'; g.lineWidth = 2; g.stroke(); g.globalAlpha = 1;
    }
    this.route.lines.forEach(({ line: all, dash, tone, wide, pace, born }, i) => {
      const grow = born == null || still ? 1 : Math.min(1, Math.max(0, (t - born) / 1100)), line = grow < 1 ? all.slice(0, Math.max(2, Math.ceil(all.length * grow))) : all;
      const P = line.map(v => { const p = this.pr(v); return p[2] > 0 || Math.hypot(p[0] - this.w / 2, p[1] - this.h / 2) > this.R ? p : null; });
      g.beginPath(); let pen = false; for (const p of P) { if (!p) { pen = false; continue; } pen ? g.lineTo(p[0], p[1]) : g.moveTo(p[0], p[1]); pen = true; }
      g.lineJoin = g.lineCap = 'round'; g.strokeStyle = tone ?? '#c48cff'; g.globalAlpha = dash ? .12 : .25; g.lineWidth = wide ? 13 : 8; g.stroke(); g.globalAlpha = 1; g.lineWidth = wide ? 7 : 2.4; if (dash) g.setLineDash([3, 8]); g.stroke(); g.setLineDash([]);
      if (born != null && !still && t - born < 2400) { g.globalAlpha = 1 - Math.max(0, t - born - 1100) / 1300; g.strokeStyle = '#fff'; g.lineWidth = 3.4; g.stroke(); g.globalAlpha = 1; }
      if (!still && !dash) { const n = Math.ceil(P.length / pace), head = Math.floor((t / 45 + i * 9) % (n + 14)); for (let k = 0; k < 14; k++) { const p = P[(head - k) * pace]; if (p) { g.globalAlpha = 1 - k / 14; g.fillStyle = '#fff'; g.beginPath(); g.arc(p[0], p[1], 3.4 - k * .2, 0, 7); g.fill(); } } g.globalAlpha = 1; }
    });
    g.lineCap = 'butt';
    for (const s of this.route.stops) { const p = this.pr(s.v); if (p[2] > 0) { g.fillStyle = C.bg; g.strokeStyle = '#c48cff'; g.lineWidth = 2; g.beginPath(); g.arc(p[0], p[1], 4.5, 0, 7); g.fill(); g.stroke(); } }
  }
  /** 衛星圖層：{fleet, all, kinds, near:[{i}], pick, home, orbit}；null 關閉。all 顯示全部，否則只畫台灣上空的 */
  setSats(s) { this.sats = s; this.dirty = true; }
  /** 同步衛星遠在 6.6 個地球半徑外，拉近到 1.5 以便與地球同時看見 */
  lift(v) { const r = Math.hypot(v[0], v[1], v[2]); return r > 3 ? v.map(x => x * 1.5 / r) : v; }
  /** 沒有被地球擋住時回傳畫面座標 */
  satAt(v) { if (!v[0] && !v[1]) return null; const p = this.pr(this.lift(v)); return p[2] > 0 || Math.hypot(p[0] - this.w / 2, p[1] - this.h / 2) > this.R ? p : null; }
  drawSats(g, still) {
    const S = this.sats, F = S.fleet, { w, h, e, n, u, R } = this, X = w / 2, Y = h / 2, P = F.pos;
    F.tick(Date.now()); g.lineCap = 'round';
    if (S.all) { // 上萬個點，同色一次畫完
      const q = Math.max(1.3, Math.min(2.6, R / 260)), R2 = R * R, spare = {};
      for (const k in SAT) spare[k] = new Path2D();
      for (let i = 0, k = 0; i < F.sats.length; i++, k += 3) {
        const kind = F.sats[i].kind; if (!S.kinds.has(kind)) continue;
        let a = P[k], b = P[k + 1], c = P[k + 2]; if (!a && !b) continue;
        if (kind === 'geo') { const m = 1.5 / Math.sqrt(a * a + b * b + c * c); a *= m; b *= m; c *= m; }
        const x = (a * e[0] + b * e[1]) * R, y = (a * n[0] + b * n[1] + c * n[2]) * R;
        if (a * u[0] + b * u[1] + c * u[2] <= 0 && x * x + y * y < R2) continue;
        if (x < -X || x > X || y < -Y || y > Y) continue;
        const z = kind === 'geo' ? q * 1.5 : q; spare[kind].rect(X + x - z / 2, Y - y - z / 2, z, z);
      }
      g.globalAlpha = .9; for (const k in SAT) { g.fillStyle = SAT[k]; g.fill(spare[k]); } g.globalAlpha = 1;
    }
    const H = this.pr(vec(S.home)), line = (pts, color, width, alpha, dash = []) => { g.beginPath(); let pen = false; for (const v of pts) { const p = this.satAt(v); if (!p) { pen = false; continue; } pen ? g.lineTo(p[0], p[1]) : g.moveTo(p[0], p[1]); pen = true; } g.strokeStyle = color; g.lineWidth = width; g.globalAlpha = alpha; g.setLineDash(dash); g.stroke(); g.setLineDash([]); g.globalAlpha = 1; };
    if (S.orbit) line(S.orbit, '#fff', 1.4, .75, [6, 5]);
    const list = S.near.map(x => ({ i: x.i, kind: F.sats[x.i].kind, p: this.satAt(F.at(x.i)) })).filter(x => x.p);
    if (!S.all) {
      if (S.ring) line(S.ring, C.glow, 1.2, .5, [3, 6]);
      if (H[2] > 0) for (const x of list) if (x.kind !== 'geo') { g.beginPath(); g.moveTo(H[0], H[1]); g.lineTo(x.p[0], x.p[1]); g.strokeStyle = SAT[x.kind]; g.lineWidth = 1; g.globalAlpha = .16; g.stroke(); g.globalAlpha = 1; }
      for (const x of list) { // 尾巴為過去一分多鐘走過的路
        const k = x.i * 3, back = (F.a[k] - F.b[k]), t = [back * 8, (F.a[k + 1] - F.b[k + 1]) * 8, (F.a[k + 2] - F.b[k + 2]) * 8], q = x.kind === 'geo' ? null : this.satAt(F.at(x.i).map((v, d) => v + t[d]));
        if (q) { const c = g.createLinearGradient(x.p[0], x.p[1], q[0], q[1] + .01); c.addColorStop(0, SAT[x.kind]); c.addColorStop(1, 'rgba(0,0,0,0)'); g.strokeStyle = c; g.lineWidth = 2; g.beginPath(); g.moveTo(x.p[0], x.p[1]); g.lineTo(q[0], q[1]); g.stroke(); }
        g.fillStyle = SAT[x.kind]; g.beginPath(); g.arc(x.p[0], x.p[1], x.kind === 'geo' ? 2.4 : 3.4, 0, 7); g.fill();
      }
    }
    if (S.names) { const used = [H[2] > 0 && H, S.pick != null && this.satAt(F.at(S.pick))].filter(Boolean); F.sats.forEach((s, i) => { if (s.kind !== 'tw' || i === S.pick) return; const p = this.satAt(F.at(i)); if (!p || p[0] < 0 || p[1] < 0 || p[0] > w || p[1] > h) return; g.fillStyle = SAT.tw; g.beginPath(); g.arc(p[0], p[1], 4.2, 0, 7); g.fill(); if (used.some(q => Math.abs(q[0] - p[0]) < 90 && Math.abs(q[1] - p[1]) < 17)) return; used.push(p); this.tag(g, p, s.name); }); }
    if (H[2] > 0) { g.fillStyle = C.bg; g.strokeStyle = '#fff'; g.lineWidth = 2; g.beginPath(); g.arc(H[0], H[1], 4.5, 0, 7); g.fill(); g.stroke(); this.tag(g, H, '台灣'); }
    const p = S.pick != null && this.satAt(F.at(S.pick));
    if (p) {
      if (S.linked && H[2] > 0) { g.beginPath(); g.moveTo(H[0], H[1]); g.lineTo(p[0], p[1]); g.strokeStyle = '#fff'; g.lineWidth = 1.8; g.globalAlpha = .85; g.stroke(); g.globalAlpha = 1; }
      g.fillStyle = SAT[F.sats[S.pick].kind]; g.beginPath(); g.arc(p[0], p[1], 5, 0, 7); g.fill(); g.strokeStyle = '#fff'; g.lineWidth = 2; g.beginPath(); g.arc(p[0], p[1], 9, 0, 7); g.stroke(); this.tag(g, p, F.sats[S.pick].name);
    }
    g.lineCap = 'butt';
  }
  tag(g, p, text) { g.font = '600 13px Bahnschrift, "Microsoft JhengHei UI", sans-serif'; g.lineJoin = 'round'; const w = g.measureText(text).width, x = p[0] + 14 + w > this.w ? p[0] - 14 - w : p[0] + 14; g.lineWidth = 4; g.strokeStyle = C.veil; g.strokeText(text, x, p[1] + 4); g.fillStyle = C.ink; g.fillText(text, x, p[1] + 4); }
  pickSat(x, y) {
    const S = this.sats, F = S.fleet; let best = 11, id = null;
    const test = i => { const p = this.satAt(F.at(i)); if (p) { const d = Math.hypot(p[0] - x, p[1] - y); if (d < best) { best = d; id = i; } } };
    if (S.all) F.sats.forEach((s, i) => S.kinds.has(s.kind) && test(i)); else S.near.forEach(s => test(s.i));
    if (S.pick != null) test(S.pick);
    return id == null ? null : { sat: id };
  }
  /** 夜晚的範圍與極光：{sun: [經, 緯], cells: [[經, 緯, 機率]]} */
  setSky(s) { this.sky = s && { sun: vec(s.sun), cells: s.cells.map(c => [vec(c), c[2]]) }; this.dirty = true; }
  drawSky(g) {
    const { e, n, u, R, w, h } = this, X = w / 2, Y = h / 2, s = this.sky.sun, dot = (a, b) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2], x = dot(s, e), y = dot(s, n), z = dot(s, u), r = Math.hypot(x, y) || 1e-6;
    // 晨昏線在正面是半個橢圓，另一邊沿球緣繞過背光側
    g.beginPath(); for (let k = 0; k <= 60; k++) { const a = k * Math.PI / 60, c = Math.cos(a), q = Math.sin(a); g[k ? 'lineTo' : 'moveTo'](X + (-y / r * c - x * z / r * q) * R, Y - (x / r * c - y * z / r * q) * R); }
    const from = Math.atan2(-x, y); for (let k = 1; k <= 60; k++) { const a = from + k * Math.PI / 60; g.lineTo(X + Math.cos(a) * R, Y - Math.sin(a) * R); }
    g.closePath(); g.fillStyle = 'rgba(0,4,12,.5)'; g.fill();
    const tone = [[8, '#1f8f6a', .55], [20, '#2fd08c', .7], [45, '#8dffb0', .8], [101, '#ffe27a', .9]], lots = tone.map(() => new Path2D()), size = Math.max(2.5, R * D * 1.25);
    for (const [v, p] of this.sky.cells) { const q = this.pr(v); if (q[2] <= .02 || q[0] < -9 || q[1] < -9 || q[0] > w + 9 || q[1] > h + 9) continue; const i = tone.findIndex(t => p < t[0]), c = size * (.55 + .45 * q[2]); lots[i].moveTo(q[0] + c, q[1]); lots[i].arc(q[0], q[1], c, 0, 7); }
    lots.forEach((p, i) => { g.fillStyle = tone[i][1]; g.globalAlpha = tone[i][2]; g.fill(p); }); g.globalAlpha = 1;
    const T = this.pr(vec([121, 23.8])); if (T[2] > 0) { g.fillStyle = '#fff'; g.beginPath(); g.arc(T[0], T[1], 4, 0, 7); g.fill(); this.tag(g, T, '台灣'); }
  }
  /** 颱風路徑：[{name, on, points: [[經, 緯, 顏色, 是否預測]], cone, winds, at, cables, stations, pick}] */
  setStorms(list) { this.storms = list?.map(s => ({ ...s, points: s.points.map(p => [vec(p), p[2], p[3]]), cone: s.cone.map(r => r.map(vec)), winds: s.winds.map(r => r.map(vec)), at: vec(s.at), cables: s.cables.map(c => ({ own: c.own, v: c.lines.map(l => l.map(vec)) })), stations: s.stations.map(x => [vec(x[0]), x[1]]) })) ?? null; this.dirty = true; }
  drawStorms(g, t, still) {
    const trace = (pts, close) => { let pen = false, whole = true; for (const v of pts) { const p = this.pr(v); if (p[2] <= 0) { pen = false; whole = false; continue; } pen ? g.lineTo(p[0], p[1]) : g.moveTo(p[0], p[1]); pen = true; } if (close && whole) g.closePath(); return whole; };
    g.lineJoin = g.lineCap = 'round';
    for (const s of this.storms) {
      for (const own of [false, true]) { g.beginPath(); for (const c of s.cables) if (c.own === own) for (const l of c.v) trace(l); g.strokeStyle = C.ok; g.lineWidth = own ? 1.6 : 1; g.globalAlpha = own ? .75 : .3; g.stroke(); } // 連到台灣的畫得較亮
      s.winds.forEach((r, i) => { g.beginPath(); if (trace(r, true)) { g.fillStyle = i ? '#ff6b5e' : '#ffd35c'; g.globalAlpha = i ? .16 : .1; g.fill(); } });
      for (const r of s.cone) { g.beginPath(); const whole = trace(r, true); g.globalAlpha = .13; g.fillStyle = '#fff'; if (whole) g.fill(); g.globalAlpha = .6; g.strokeStyle = '#fff'; g.lineWidth = 1; g.setLineDash([4, 5]); g.stroke(); g.setLineDash([]); }
      g.globalAlpha = 1; g.lineWidth = 3;
      for (let i = 1; i < s.points.length; i++) { const b = s.points[i]; g.beginPath(); trace([s.points[i - 1][0], b[0]]); g.strokeStyle = b[1]; g.setLineDash(b[2] ? [3, 7] : []); g.stroke(); } g.setLineDash([]);
      for (const [v, c, ahead] of s.points) { const p = this.pr(v); if (p[2] <= 0) continue; g.beginPath(); g.arc(p[0], p[1], ahead ? 3.6 : 2.6, 0, 7); g.fillStyle = ahead ? C.bg : c; g.fill(); if (ahead) { g.strokeStyle = c; g.lineWidth = 2; g.stroke(); g.lineWidth = 3; } }
      for (const [v, name] of s.stations) { const p = this.pr(v); if (p[2] <= 0) continue; g.fillStyle = C.bg; g.strokeStyle = C.glow; g.lineWidth = 2; g.beginPath(); g.arc(p[0], p[1], 4, 0, 7); g.fill(); g.stroke(); if (this.z > 2.4) this.tag(g, p, name); }
      const p = this.pr(s.at); if (p[2] <= 0) continue;
      g.save(); g.translate(p[0], p[1]); if (!still) g.rotate(-t / 700); g.strokeStyle = '#fff'; g.lineWidth = 3; // 北半球逆時針旋轉
      for (const a of [0, Math.PI]) { g.rotate(a); g.beginPath(); g.moveTo(6, 0); g.quadraticCurveTo(12, 6, 9, 14); g.stroke(); g.rotate(-a); }
      g.beginPath(); g.arc(0, 0, 6, 0, 7); g.fillStyle = s.points.findLast(x => !x[2])?.[1] ?? '#fff'; g.fill(); g.stroke(); g.restore(); this.tag(g, [p[0] + 4, p[1]], s.name);
    }
    g.lineCap = 'butt';
  }
  /** 在地球上標示地點：[{key, name, at, tone, live}]，live 會閃動；null 清除 */
  setMarks(list) {
    const key = JSON.stringify(list); if (key === this.markKey) return;
    this.markKey = key; this.marks = list?.map(m => ({ ...m, v: vec(m.at) })) ?? null; this.dirty = true;
  }
  drawMarks(g, t, still) {
    this.marks.forEach((m, i) => {
      const p = this.pr(m.v); if (p[2] <= 0) return;
      if (m.dot) { g.globalAlpha = m.dot < 2 ? .7 : 1; g.fillStyle = m.tone; g.beginPath(); g.arc(p[0], p[1], m.dot * Math.min(1.5, Math.max(1, this.z)), 0, 7); g.fill(); g.globalAlpha = 1; return; }
      if (m.live && !still) for (const o of [0, .5]) { const k = (t / 2400 + o + i * .17) % 1; g.globalAlpha = (1 - k) * .8; g.strokeStyle = m.tone; g.lineWidth = 2; g.beginPath(); g.arc(p[0], p[1], 8 + k * 34, 0, 7); g.stroke(); }
      if (m.live) { const q = g.createRadialGradient(p[0], p[1], 0, p[0], p[1], 26); q.addColorStop(0, m.tone); q.addColorStop(1, 'rgba(0,0,0,0)'); g.globalAlpha = .5; g.fillStyle = q; g.beginPath(); g.arc(p[0], p[1], 26, 0, 7); g.fill(); }
      g.globalAlpha = 1; g.fillStyle = m.live ? m.tone : C.bg; g.strokeStyle = m.tone; g.lineWidth = 2; g.beginPath(); g.arc(p[0], p[1], m.live ? 6 : 4.5, 0, 7); g.fill(); g.stroke();
    });
  }
  /** 滑鼠附近的連線終點 */
  pickLive(x, y) {
    const near = p => p[2] > 0 ? Math.hypot(p[0] - x, p[1] - y) : 1e9;
    const s = this.route.stops.map(s => [near(this.pr(s.v)), s.name]).sort((a, b) => a[0] - b[0])[0]; if (s?.[0] < 13) return { stop: s[1] };
    let best = 8, to = null;
    for (const l of this.route.lines) { const k = l.pace; for (let i = 0; i < l.line.length; i += Math.max(1, k - 1)) { const d = near(this.pr(l.line[i])); if (d < best) { best = d; to = l.key.split('|')[0].split('>')[1]; } } }
    return to ? { stop: to } : null;
  }
  pick(x, y) {
    x /= this.k ?? 1; y /= this.k ?? 1;
    const near = (p, r) => p && p[2] > 0 && Math.hypot(p[0] - x, p[1] - y) < r;
    if (this.sats) return this.pickSat(x, y);
    if (this.storms) { const i = this.storms.findIndex(s => near(this.pr(s.at), 18)); return i < 0 ? null : { storm: this.storms[i].id }; }
    if (this.marks) { let best = 14, id = null; for (const m of this.marks) { const p = this.pr(m.v); if (p[2] <= 0) continue; const d = Math.hypot(p[0] - x, p[1] - y) + (m.dot < 2 ? 3 : 0); if (d < best) { best = d; id = m.key; } } return id ? { mark: id } : null; }
    if (this.route?.live) return this.pickLive(x, y);
    const f = this.spots?.find(s => near(s.p, 12)); if (f) return { fault: f.f };
    const n = this.shown?.find(s => near(s.p, 11)); if (n) return { node: n.n };
    if (this.bare) return null;
    if (this.z > 3 || this.places) { const l = this.landings.find(l => near(l.p, 8)); if (l) return { landing: l }; }
    // 海纜的畫面座標只在滑鼠移動時才需要，視角沒變就沿用
    if (this.pxView !== this.view) {
      this.pxView = this.view;
      for (const c of this.mine) c.px = c.v.filter(l => !this.hidden(l)).map(l => { const N = this.project(l), k = []; for (let i = 0; i < N; i++) k.push(PZ[i] > 0 ? [PX[i], PY[i]] : null); return k; });
    }
    let best = 7, id = null;
    for (const c of this.mine) for (const k of c.px ?? []) for (let i = 1; i < k.length; i++) {
      const a = k[i - 1], b = k[i]; if (!a || !b) continue;
      const dx = b[0] - a[0], dy = b[1] - a[1], q = Math.max(0, Math.min(1, ((x - a[0]) * dx + (y - a[1]) * dy) / (dx * dx + dy * dy || 1))), d = Math.hypot(a[0] + dx * q - x, a[1] + dy * q - y);
      if (d < best) { best = d; id = c.id; }
    }
    return id ? { cable: id } : null;
  }
  bind() {
    const c = this.cv; let drag = null, trail = [], down = null, pinch = 0;
    const touches = new Map(), gap = () => { const [a, b] = touches.values(); return Math.hypot(a[0] - b[0], a[1] - b[1]); };
    c.addEventListener('wheel', e => { if (!e.ctrlKey) return; e.preventDefault(); this.zoom(e.deltaY > 0 ? 1 / 1.18 : 1.18); }, { passive: false });
    c.addEventListener('pointerdown', e => { down = [e.clientX, e.clientY]; if (e.pointerType === 'touch') { touches.set(e.pointerId, down); if (touches.size === 2) { pinch = gap(); down = drag = null; return; } } drag = [e.clientX, e.clientY]; trail = [[e.timeStamp, ...drag]]; this.anim = this.vel = this.auto = null; c.setPointerCapture(e.pointerId); this.set(null); this.onHover(null, e); });
    for (const n of ['pointerup', 'pointercancel']) c.addEventListener(n, e => {
      touches.delete(e.pointerId); if (touches.size < 2) pinch = 0;
      // 觸控沒有滑過的動作，改以輕點顯示說明
      if (n === 'pointerup' && e.pointerType === 'touch' && down && Math.hypot(e.clientX - down[0], e.clientY - down[1]) < 8) { const b = c.getBoundingClientRect(), h = this.pick(e.clientX - b.left, e.clientY - b.top); this.set(h?.cable ?? null); this.onHover(h, e); this.onClick?.(h); }
      if (n === 'pointerup' && e.pointerType !== 'touch' && down && Math.hypot(e.clientX - down[0], e.clientY - down[1]) < 5) { const b = c.getBoundingClientRect(); this.onClick?.(this.pick(e.clientX - b.left, e.clientY - b.top)); }
      // 以放開前約 80 毫秒的平均速度滑行；停住再放開則不滑
      const a = trail.find(p => e.timeStamp - p[0] < 80), b = trail.at(-1);
      if (drag && n === 'pointerup' && !this.still.matches && a && b && b[0] - a[0] > 8 && e.timeStamp - b[0] < 60) this.vel = [1, 2].map(i => Math.max(-4, Math.min(4, (b[i] - a[i]) / (b[0] - a[0]))));
      drag = null;
    });
    c.addEventListener('pointerleave', e => { if (e.pointerType === 'touch') return; this.set(null); this.onHover(null, e); });
    c.addEventListener('pointermove', e => {
      if (touches.has(e.pointerId)) { touches.set(e.pointerId, [e.clientX, e.clientY]); if (pinch) { const g = gap(); if (Math.abs(g / pinch - 1) > 0.04) { this.zoom(g / pinch); pinch = g; } return; } if (!drag) return; }
      if (drag) {
        this.turn(e.clientX - drag[0], e.clientY - drag[1]);
        drag = [e.clientX, e.clientY]; trail.push([e.timeStamp, ...drag]); if (trail.length > 40) trail.shift(); return;
      }
      const b = c.getBoundingClientRect(), h = this.pick(e.clientX - b.left, e.clientY - b.top);
      this.set(h?.cable ?? null); this.onHover(h, e);
    });
  }
  set(id) { if (id !== this.hot) { this.hot = id; this.repaint = true; } }
}
