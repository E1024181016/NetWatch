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
const C = { land: '#1c4c64', coast: '#4b9dbd', other: 'rgba(92,150,184,.26)', grid: 'rgba(90,190,230,.10)', ok: '#3aa8ff', partial: '#fbb315', cut: '#ff5558', plan: '#7f9bad', ink: '#e4f4fb', bg: '#050d16' };
const LEVEL = { ok: '#35d07f', partial: '#fbb315', degraded: '#f18a59', down: '#ff5558', learning: '#8aa3b3' };

export const VIEWS = { tw: [121, 24.4, 6.2], asia: [122, 17, 1.02], globe: [150, 18, .46] };

export class Globe {
  constructor(canvas, { land, cables, landings, onHover, motion }) {
    this.cv = canvas; this.cx = canvas.getContext('2d'); this.layer = document.createElement('canvas'); this.onHover = onHover;
    this.land = land.map(r => { const p = dense(r, 5); return p.map(vec); });
    this.cables = cables.map(c => ({ ...c, v: c.lines.filter(l => l.length > 1).map(l => dense(l, 1.5).map(vec)) }));
    this.landings = landings.map(l => ({ name: l.name, v: vec(l.at) }));
    this.mine = this.cables.filter(c => c.tw);
    this.flow = this.mine.filter(c => !c.planned).flatMap(c => c.v.map(line => {
      const len = [0]; for (let i = 1; i < line.length; i++) len.push(len[i - 1] + Math.hypot(...line[i].map((x, k) => x - line[i - 1][k])) / D);
      return { c, line, len, total: len.at(-1), seed: Math.random() };
    })).filter(f => f.total > .4);
    this.faults = []; this.nodes = []; this.status = {}; this.hot = null; this.dirty = true;
    [this.lon, this.lat, this.z] = VIEWS.asia;
    this.still = { matches: !motion };
    this.bind();
    new ResizeObserver(() => { this.dirty = true; }).observe(canvas);
    let last = 0;
    const loop = t => { if (t - last > 40) { last = t; this.frame(t); } requestAnimationFrame(loop); };
    requestAnimationFrame(loop);
  }
  setData({ status, faults, nodes }) {
    this.status = status;
    this.faults = faults.filter(f => f.at).map(f => ({ ...f, v: vec(f.at) }));
    this.nodes = nodes.map(n => ({ ...n, v: vec(n.at) }));
    this.dirty = true;
  }
  fly(name) { this.goto(VIEWS[name]); }
  goto([lon, lat, z]) {
    const from = [this.lon, this.lat, this.z], d = ((lon - from[0] + 540) % 360) - 180;
    if (this.still.matches) { [this.lon, this.lat, this.z] = [lon, lat, z]; this.dirty = true; return; }
    this.anim = { t0: performance.now(), from, d, to: [lon, lat, z] };
  }
  setMotion(on) { this.still.matches = !on; this.dirty = true; }
  /** 以拱起的大圓弧畫出一條路由；pts：[{name, at}] */
  setRoute(pts, fly) {
    const key = pts && JSON.stringify(pts); if (key === this.routeKey && !fly) return;
    this.routeKey = key; this.route = null; this.dirty = true; if (!pts || pts.length < 2) return;
    const V = pts.map(p => vec(p.at)), line = [];
    for (let i = 1; i < V.length; i++) {
      const a = V[i - 1], b = V[i], w = Math.acos(Math.max(-1, Math.min(1, a[0] * b[0] + a[1] * b[1] + a[2] * b[2]))), n = Math.max(2, Math.ceil(w / D / 1.5));
      for (let k = i > 1 ? 1 : 0; k <= n; k++) { const q = k / n, s = Math.sin(w) || 1, f = Math.sin((1 - q) * w) / s, h = Math.sin(q * w) / s, up = 1 + Math.min(.16, w * .16) * Math.sin(Math.PI * q); line.push(a.map((x, d) => (x * f + b[d] * h) * up)); }
    }
    this.route = { line, stops: pts.map((p, i) => ({ name: p.name, v: V[i] })) };
    if (!fly) return;
    const c = V.reduce((s, v) => s.map((x, d) => x + v[d]), [0, 0, 0]), m = Math.hypot(...c) || 1;
    const spread = Math.max(...V.map(v => Math.acos(Math.max(-1, Math.min(1, (v[0] * c[0] + v[1] * c[1] + v[2] * c[2]) / m)))));
    this.goto([Math.atan2(c[1], c[0]) / D, Math.asin(c[2] / m) / D, Math.max(.44, Math.min(1.6, .36 / Math.sin(Math.min(1.5, spread))))]);
  }
  zoom(f) { this.anim = null; this.z = Math.max(.4, Math.min(30, this.z * f)); this.dirty = true; }
  basis() {
    const lo = this.lon * D, la = this.lat * D, sl = Math.sin(lo), cl = Math.cos(lo), sp = Math.sin(la), cp = Math.cos(la);
    this.R = this.h * this.z; this.e = [-sl, cl, 0]; this.n = [-sp * cl, -sp * sl, cp]; this.u = [cp * cl, cp * sl, sp];
  }
  pr(v) {
    const { e, n, u, R } = this;
    return [this.w / 2 + (v[0] * e[0] + v[1] * e[1]) * R, this.h / 2 - (v[0] * n[0] + v[1] * n[1] + v[2] * n[2]) * R, v[0] * u[0] + v[1] * u[1] + v[2] * u[2]];
  }
  path(g, line, keep) {
    let pen = false;
    for (const v of line) {
      const p = this.pr(v);
      if (p[2] <= 0) { pen = false; keep?.push(null); continue; }
      pen ? g.lineTo(p[0], p[1]) : g.moveTo(p[0], p[1]); pen = true; keep?.push(p);
    }
  }
  drawStatic() {
    const dpr = Math.min(2, devicePixelRatio || 1), b = this.cv.getBoundingClientRect();
    this.w = b.width; this.h = b.height; if (!this.w || !this.h) return;
    for (const c of [this.cv, this.layer]) { const W = Math.round(this.w * dpr), H = Math.round(this.h * dpr); if (c.width !== W || c.height !== H) { c.width = W; c.height = H; } }
    this.dpr = dpr; this.basis();
    const g = this.layer.getContext('2d'), { w, h, R } = this, X = w / 2, Y = h / 2;
    g.setTransform(dpr, 0, 0, dpr, 0, 0); g.clearRect(0, 0, w, h);
    if (R < Math.hypot(w, h)) { // 大氣光暈
      const a = g.createRadialGradient(X, Y, R * .96, X, Y, R * 1.14);
      a.addColorStop(0, 'rgba(58,168,255,.42)'); a.addColorStop(.35, 'rgba(58,168,255,.12)'); a.addColorStop(1, 'rgba(58,168,255,0)');
      g.fillStyle = a; g.fillRect(0, 0, w, h);
    }
    const sea = g.createRadialGradient(X - R * .3, Y - R * .4, 0, X, Y, R);
    sea.addColorStop(0, '#081c2c'); sea.addColorStop(.75, '#061522'); sea.addColorStop(1, '#040d17');
    g.fillStyle = sea; g.beginPath(); g.arc(X, Y, R, 0, 7); g.fill();
    // 經緯線
    g.strokeStyle = C.grid; g.lineWidth = 1; g.beginPath();
    const st = this.z > 3 ? 2 : 15, near = this.z > 3 ? 12 : 180, la0 = Math.round(this.lat / st) * st, lo0 = Math.round(this.lon / st) * st;
    const lim = Math.min(near, 90), seg = st / 4;
    for (let a = la0 - lim; a <= la0 + lim; a += st) if (Math.abs(a) < 90) { const l = []; for (let o = lo0 - near; o <= lo0 + near; o += seg) l.push(vec([o, a])); this.path(g, l); }
    for (let o = lo0 - near; o < lo0 + near; o += st) { const l = []; for (let a = Math.max(-85, la0 - lim); a <= Math.min(85, la0 + lim); a += seg) l.push(vec([o, a])); this.path(g, l); }
    g.stroke();
    // 陸地：略過背面的點，離開與回到正面之間沿球緣走較短的弧。
    // 若把背面的點直接推到球緣，包含對蹠點的大陸（台灣對面是南美洲）會繞滿整圈，使陸海反色。
    g.beginPath();
    for (const ring of this.land) {
      const ps = ring.map(v => this.pr(v)), first = ps.findIndex((p, i) => p[2] > 0 && ps[(i + ps.length - 1) % ps.length][2] <= 0);
      if (first < 0) { if (ps[0][2] > 0) { ps.forEach((p, i) => i ? g.lineTo(p[0], p[1]) : g.moveTo(p[0], p[1])); g.closePath(); } continue; }
      const ang = p => Math.atan2(p[1] - Y, p[0] - X); let exit = null, enter0 = null;
      const arc = (from, to) => { const d = ((to - from + 3 * Math.PI) % (2 * Math.PI)) - Math.PI, n = Math.ceil(Math.abs(d) / .05); for (let k = 0; k <= n; k++) { const q = from + d * (n ? k / n : 0); g.lineTo(X + R * Math.cos(q), Y + R * Math.sin(q)); } };
      for (let i = 0; i < ps.length; i++) {
        const p = ps[(first + i) % ps.length], prev = ps[(first + i - 1 + ps.length) % ps.length];
        if (p[2] > 0) {
          if (prev[2] <= 0) { if (enter0 === null) { enter0 = ang(p); g.moveTo(X + R * Math.cos(enter0), Y + R * Math.sin(enter0)); } else arc(exit, ang(p)); }
          g.lineTo(p[0], p[1]);
        } else if (prev[2] > 0) exit = ang(prev);
      }
      arc(exit, enter0); g.closePath();
    }
    g.fillStyle = C.land; g.fill(); g.strokeStyle = C.coast; g.lineWidth = .8; g.stroke();
    g.strokeStyle = C.other; g.lineWidth = .8; g.beginPath();
    for (const c of this.cables) if (!c.tw) for (const l of c.v) this.path(g, l);
    g.stroke();
    g.lineJoin = 'round';
    const rank = { plan: 0, ok: 1, partial: 2, cut: 3 };
    for (const c of [...this.mine].sort((a, b) => rank[this.status[a.id] ?? 'ok'] - rank[this.status[b.id] ?? 'ok'])) {
      const s = this.status[c.id] ?? 'ok'; c.px = [];
      g.beginPath(); for (const l of c.v) { const k = []; this.path(g, l, k); c.px.push(k); }
      g.strokeStyle = C[s]; g.setLineDash(s === 'plan' ? [4, 5] : []);
      const dim = this.route ? .3 : 1;
      if (s !== 'plan') { g.globalAlpha = .16 * dim; g.lineWidth = 7; g.stroke(); }
      g.globalAlpha = (s === 'plan' ? .7 : .95) * dim; g.lineWidth = s === 'ok' ? 1.4 : s === 'plan' ? 1 : 2.2; g.stroke();
      g.globalAlpha = 1;
    }
    g.setLineDash([]);
    if (this.z > 3) for (const l of this.landings) { const p = this.pr(l.v); l.p = p; if (p[2] > 0) { g.beginPath(); g.arc(p[0], p[1], 3.5, 0, 7); g.fillStyle = C.bg; g.fill(); g.strokeStyle = '#9fd6ee'; g.lineWidth = 1.2; g.stroke(); } }
    this.labels(g);
  }
  labels(g) {
    const boxes = [], hit = r => boxes.some(b => r[0] < b[2] && r[2] > b[0] && r[1] < b[3] && r[3] > b[1]);
    const on = p => p[2] > .08 && p[0] > 8 && p[0] < this.w - 8 && p[1] > 8 && p[1] < this.h - 8;
    const put = (x, y, text, color, gap, force) => {
      const tw = g.measureText(text).width;
      for (const [dx, dy] of [[gap, 4], [-gap - tw, 4], [-tw / 2, -gap - 3], [-tw / 2, gap + 11]]) {
        const r = [x + dx - 3, y + dy - 12, x + dx + tw + 3, y + dy + 4];
        if (r[0] < 0 || r[2] > this.w || r[1] < 0 || r[3] > this.h || hit(r)) continue;
        boxes.push(r); g.lineWidth = 4; g.strokeStyle = 'rgba(4,13,23,.85)'; g.strokeText(text, x + dx, y + dy); g.fillStyle = color; g.fillText(text, x + dx, y + dy); return true;
      }
      return !force;
    };
    g.font = '600 13px Bahnschrift, "Microsoft JhengHei UI", sans-serif'; g.lineJoin = 'round';
    // 路由停靠點優先標示，並暫時隱藏其他標籤
    if (this.route) {
      const on2 = this.route.stops.map(s => ({ s, p: this.pr(s.v) })).filter(x => on(x.p));
      for (const { p } of on2) boxes.push([p[0] - 6, p[1] - 6, p[0] + 6, p[1] + 6]);
      for (const { s, p } of on2) put(p[0], p[1], s.name, '#ecd9ff', 11);
      this.spots = []; this.shown = []; return;
    }
    this.spots = this.faults.map(f => ({ f, p: this.pr(f.v) })).filter(s => on(s.p));
    for (const s of this.spots) boxes.push([s.p[0] - 9, s.p[1] - 9, s.p[0] + 9, s.p[1] + 9]);
    this.shown = this.z < 3 ? this.nodes.map(n => ({ n, p: this.pr(n.v) })).filter(s => on(s.p)) : [];
    for (const s of this.shown) boxes.push([s.p[0] - 6, s.p[1] - 6, s.p[0] + 6, s.p[1] + 6]);
    const groups = [];
    for (const s of this.spots) { const q = groups.find(q => Math.hypot(q.p[0] - s.p[0], q.p[1] - s.p[1]) < 34); q ? q.n.add(s.f.code ?? s.f.name) : groups.push({ p: s.p, n: new Set([s.f.code ?? s.f.name]) }); }
    for (const q of groups) put(q.p[0], q.p[1], [...q.n].join('、'), C.ink, 14);
    for (const s of this.shown) put(s.p[0], s.p[1], `${s.n.name} ${s.n.rtt == null ? '無回應' : Math.round(s.n.rtt) + ' ms'}`, C.ink, 11);
  }
  frame(t) {
    if (this.anim) {
      const a = this.anim, k = Math.min(1, (t - a.t0) / 1100), s = k < 0 ? 0 : k * k * (3 - 2 * k);
      this.lon = a.from[0] + a.d * s; this.lat = a.from[1] + (a.to[1] - a.from[1]) * s; this.z = a.from[2] * (a.to[2] / a.from[2]) ** s;
      this.dirty = true; if (k >= 1) this.anim = null;
    }
    const moved = this.dirty; if (moved) { this.dirty = false; this.drawStatic(); }
    if (!this.w || (this.still.matches && !moved && !this.repaint)) return;
    this.repaint = false;
    const g = this.cx, still = this.still.matches;
    g.setTransform(1, 0, 0, 1, 0, 0); g.clearRect(0, 0, this.cv.width, this.cv.height); g.drawImage(this.layer, 0, 0); g.setTransform(this.dpr, 0, 0, this.dpr, 0, 0);
    if (this.hot) { const c = this.mine.find(x => x.id === this.hot); g.beginPath(); for (const k of c.px) { let pen = false; for (const p of k) { if (!p) { pen = false; continue; } pen ? g.lineTo(p[0], p[1]) : g.moveTo(p[0], p[1]); pen = true; } } g.strokeStyle = '#fff'; g.lineWidth = 2.5; g.stroke(); }
    if (this.route) this.drawRoute(g, t, still);
    if (!still && !this.route) {
      const speed = Math.min(9, 5 / this.z), gap = Math.max(1.6, 16 / this.z);
      g.fillStyle = '#d8f3ff'; g.shadowColor = '#3aa8ff'; g.shadowBlur = 0;
      for (const f of this.flow) {
        if ((this.status[f.c.id] ?? 'ok') !== 'ok') continue;
        for (let d = (t / 1000 * speed + f.seed * gap) % gap; d < f.total; d += gap) {
          let lo = 0, hi = f.len.length - 1; while (hi - lo > 1) { const m = (lo + hi) >> 1; f.len[m] <= d ? lo = m : hi = m; }
          const k = (d - f.len[lo]) / (f.len[hi] - f.len[lo] || 1), a = f.line[lo], b = f.line[hi], p = this.pr([a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k, a[2] + (b[2] - a[2]) * k]);
          if (p[2] > 0) { g.globalAlpha = .28; g.beginPath(); g.arc(p[0], p[1], 3.6, 0, 7); g.fill(); g.globalAlpha = 1; g.beginPath(); g.arc(p[0], p[1], 1.4, 0, 7); g.fill(); }
        }
      }
    }
    for (const { n, p } of this.shown ?? []) { g.strokeStyle = LEVEL[n.state]; g.lineWidth = 2; g.fillStyle = C.bg; g.beginPath(); g.arc(p[0], p[1], 4.5, 0, 7); g.fill(); g.stroke(); }
    (this.spots ?? []).forEach(({ f, p }, i) => {
      const col = f.kind === 'cut' ? C.cut : C.partial;
      if (!still) for (const o of [0, .5]) { const k = (t / 2600 + o + i * .17) % 1; g.globalAlpha = (1 - k) * .75; g.strokeStyle = col; g.lineWidth = 1.5; g.beginPath(); g.arc(p[0], p[1], 7 + k * 26, 0, 7); g.stroke(); }
      g.globalAlpha = 1; g.fillStyle = C.bg; g.strokeStyle = col; g.lineWidth = 2; g.beginPath(); g.arc(p[0], p[1], 7, 0, 7); g.fill(); g.stroke();
      g.beginPath(); g.moveTo(p[0] - 2.5, p[1] - 2.5); g.lineTo(p[0] + 2.5, p[1] + 2.5); g.moveTo(p[0] + 2.5, p[1] - 2.5); g.lineTo(p[0] - 2.5, p[1] + 2.5); g.stroke();
    });
  }
  drawRoute(g, t, still) {
    // 拱起的弧可能超出球緣，仍在畫面上可見
    const P = this.route.line.map(v => { const p = this.pr(v); return p[2] > 0 || Math.hypot(p[0] - this.w / 2, p[1] - this.h / 2) > this.R ? p : null; });
    g.beginPath(); let pen = false; for (const p of P) { if (!p) { pen = false; continue; } pen ? g.lineTo(p[0], p[1]) : g.moveTo(p[0], p[1]); pen = true; }
    g.lineJoin = g.lineCap = 'round'; g.strokeStyle = '#c48cff'; g.globalAlpha = .25; g.lineWidth = 8; g.stroke(); g.globalAlpha = 1; g.lineWidth = 2.4; g.stroke();
    if (!still) { const n = P.length, head = Math.floor(t / 45 % (n + 14)); for (let k = 0; k < 14; k++) { const p = P[head - k]; if (p) { g.globalAlpha = 1 - k / 14; g.fillStyle = '#fff'; g.beginPath(); g.arc(p[0], p[1], 3.4 - k * .2, 0, 7); g.fill(); } } g.globalAlpha = 1; }
    for (const s of this.route.stops) { const p = this.pr(s.v); if (p[2] > 0) { g.fillStyle = C.bg; g.strokeStyle = '#c48cff'; g.lineWidth = 2; g.beginPath(); g.arc(p[0], p[1], 4.5, 0, 7); g.fill(); g.stroke(); } }
  }
  pick(x, y) {
    const near = (p, r) => p && p[2] > 0 && Math.hypot(p[0] - x, p[1] - y) < r;
    const f = this.spots?.find(s => near(s.p, 12)); if (f) return { fault: f.f };
    const n = this.shown?.find(s => near(s.p, 11)); if (n) return { node: n.n };
    if (this.z > 3) { const l = this.landings.find(l => near(l.p, 8)); if (l) return { landing: l }; }
    let best = 7, id = null;
    for (const c of this.mine) for (const k of c.px ?? []) for (let i = 1; i < k.length; i++) {
      const a = k[i - 1], b = k[i]; if (!a || !b) continue;
      const dx = b[0] - a[0], dy = b[1] - a[1], q = Math.max(0, Math.min(1, ((x - a[0]) * dx + (y - a[1]) * dy) / (dx * dx + dy * dy || 1))), d = Math.hypot(a[0] + dx * q - x, a[1] + dy * q - y);
      if (d < best) { best = d; id = c.id; }
    }
    return id ? { cable: id } : null;
  }
  bind() {
    const c = this.cv; let drag = null;
    c.addEventListener('wheel', e => { if (!e.ctrlKey) return; e.preventDefault(); this.zoom(e.deltaY > 0 ? 1 / 1.18 : 1.18); }, { passive: false });
    c.addEventListener('pointerdown', e => { drag = [e.clientX, e.clientY]; this.anim = null; c.setPointerCapture(e.pointerId); this.set(null); this.onHover(null, e); });
    for (const n of ['pointerup', 'pointercancel']) c.addEventListener(n, () => { drag = null; });
    c.addEventListener('pointerleave', e => { this.set(null); this.onHover(null, e); });
    c.addEventListener('pointermove', e => {
      if (drag) {
        const k = 1 / (this.R * D);
        this.lon = ((this.lon - (e.clientX - drag[0]) * k / Math.max(.3, Math.cos(this.lat * D)) + 540) % 360) - 180;
        this.lat = Math.max(-80, Math.min(80, this.lat + (e.clientY - drag[1]) * k));
        drag = [e.clientX, e.clientY]; this.dirty = true; return;
      }
      const b = c.getBoundingClientRect(), h = this.pick(e.clientX - b.left, e.clientY - b.top);
      this.set(h?.cable ?? null); this.onHover(h, e);
    });
  }
  set(id) { if (id !== this.hot) { this.hot = id; this.repaint = true; } }
}
