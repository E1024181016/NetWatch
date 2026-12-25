// 衛星位置：以 SGP4（近地部分，WGS-72 常數）由公開軌道參數推算。
// 同步衛星沿用同一組公式，未計入日月引力，參數一天內的誤差在畫面上看不出來
const D = Math.PI / 180, TAU = 2 * Math.PI, RE = 6378.135, XKE = 60 / Math.sqrt(RE ** 3 / 398600.8), J2 = .001082616, J3J2 = -.00000253881 / J2, J4 = -.00000165597, T3 = 2 / 3;
export const KM = 6378.137;

/** 由平均軌道參數建立推算函式；角度單位為度，n 為每日圈數。回傳 (分鐘) => TEME 座標（公里） */
export function sgp4({ n, e, i, node, peri, m, bstar }) {
  const inc = i * D, om = node * D, w = peri * D, mo = m * D, no0 = n * TAU / 1440;
  const e2 = 1 - e * e, re2 = Math.sqrt(e2), c = Math.cos(inc), s = Math.sin(inc), c2 = c * c, c4 = c2 * c2;
  const ak = (XKE / no0) ** T3, d1 = .75 * J2 * (3 * c2 - 1) / (re2 * e2); let del = d1 / (ak * ak);
  const adel = ak * (1 - del * del - del * (1 / 3 + 134 * del * del / 81)); del = d1 / (adel * adel);
  const no = no0 / (1 + del), ao = (XKE / no) ** T3, po = ao * e2, con42 = 1 - 5 * c2, con41 = -con42 - 2 * c2, pinv = 1 / (po * po), rp = ao * (1 - e);
  let sf = 78 / RE + 1, q = ((120 - 78) / RE) ** 4; const alt = (rp - 1) * RE;
  if (alt < 156) { const h = alt < 98 ? 20 : alt - 78; q = ((120 - h) / RE) ** 4; sf = h / RE + 1; }
  const tsi = 1 / (ao - sf), eta = ao * e * tsi, et2 = eta * eta, ee = e * eta, psi = Math.abs(1 - et2), k = q * tsi ** 4, k1 = k / psi ** 3.5;
  const cc2 = k1 * no * (ao * (1 + 1.5 * et2 + ee * (4 + et2)) + .375 * J2 * tsi / psi * con41 * (8 + 3 * et2 * (8 + et2))), cc1 = bstar * cc2;
  const cc3 = e > 1e-4 ? -2 * k * tsi * J3J2 * no * s / e : 0, x1 = 1 - c2;
  const cc4 = 2 * no * k1 * ao * e2 * (eta * (2 + .5 * et2) + e * (.5 + 2 * et2) - J2 * tsi / (ao * psi) * (-3 * con41 * (1 - 2 * ee + et2 * (1.5 - .5 * ee)) + .75 * x1 * (2 * et2 - ee * (1 + et2)) * Math.cos(2 * w)));
  const cc5 = 2 * k1 * ao * e2 * (1 + 2.75 * (et2 + ee) + ee * et2);
  const t1 = 1.5 * J2 * pinv * no, t2 = .5 * t1 * J2 * pinv, t3 = -.46875 * J4 * pinv * pinv * no;
  const mdot = no + .5 * t1 * re2 * con41 + .0625 * t2 * re2 * (13 - 78 * c2 + 137 * c4), wdot = -.5 * t1 * con42 + .0625 * t2 * (7 - 114 * c2 + 395 * c4) + t3 * (3 - 36 * c2 + 49 * c4);
  const xh = -t1 * c, odot = xh + (.5 * t2 * (4 - 19 * c2) + 2 * t3 * (3 - 7 * c2)) * c;
  const wcof = bstar * cc3 * Math.cos(w), mcof = e > 1e-4 ? -T3 * k * bstar / ee : 0, ocof = 3.5 * e2 * xh * cc1, l2 = 1.5 * cc1;
  const lcof = -.25 * J3J2 * s * (3 + 5 * c) / Math.max(1.5e-12, 1 + c), acof = -.5 * J3J2 * s, dm0 = (1 + eta * Math.cos(mo)) ** 3, sm = Math.sin(mo), x7 = 7 * c2 - 1, simple = rp < 220 / RE + 1;
  let d2 = 0, d3 = 0, d4 = 0, l3 = 0, l4 = 0, l5 = 0;
  if (!simple) {
    const q1 = cc1 * cc1; d2 = 4 * ao * tsi * q1; const u = d2 * tsi * cc1 / 3; d3 = (17 * ao + sf) * u; d4 = .5 * u * ao * tsi * (221 * ao + 31 * sf) * cc1;
    l3 = d2 + 2 * q1; l4 = .25 * (3 * d3 + cc1 * (12 * d2 + 10 * q1)); l5 = .2 * (3 * d4 + 12 * cc1 * d3 + 6 * d2 * d2 + 15 * q1 * (2 * d2 + q1));
  }
  return t => {
    const md = mo + mdot * t, tt = t * t; let mm = md, ww = w + wdot * t; const oo = om + odot * t + ocof * tt;
    let a = 1 - cc1 * t, de = bstar * cc4 * t, l = l2 * tt;
    if (!simple) { const x = wcof * t + mcof * ((1 + eta * Math.cos(md)) ** 3 - dm0); mm += x; ww -= x; const t3 = tt * t, t4 = t3 * t; a -= d2 * tt + d3 * t3 + d4 * t4; de += bstar * cc5 * (Math.sin(mm) - sm); l += l3 * t3 + t4 * (l4 + t * l5); }
    const am = ao * a * a, em = Math.min(.999, Math.max(1e-6, e - de)); mm += no * l;
    const ax = em * Math.cos(ww), p0 = 1 / (am * (1 - em * em)), ay = em * Math.sin(ww) + p0 * acof, u = (mm + ww + p0 * lcof * ax) % TAU;
    let E = u, se, ce; for (let j = 0; j < 10; j++) { se = Math.sin(E); ce = Math.cos(E); const x = Math.max(-.95, Math.min(.95, (u - ay * ce + ax * se - E) / (1 - ce * ax - se * ay))); E += x; if (Math.abs(x) < 1e-12) break; }
    se = Math.sin(E); ce = Math.cos(E);
    const es = ax * se - ay * ce, el = ax * ax + ay * ay, pl = am * (1 - el), rl = am * (1 - ax * ce - ay * se), be = Math.sqrt(1 - el), y = es / (1 + be);
    const su = am / rl * (se - ay - ax * y), cu = am / rl * (ce - ax + ay * y), s2 = 2 * su * cu, k2 = 1 - 2 * su * su, g1 = .5 * J2 / pl, g2 = g1 / pl;
    const r = (rl * (1 - 1.5 * g2 * be * con41) + .5 * g1 * x1 * k2) * RE, U = Math.atan2(su, cu) - .25 * g2 * x7 * s2, O = oo + 1.5 * g2 * c * s2, I = inc + 1.5 * g2 * c * s * k2;
    const sU = Math.sin(U), cU = Math.cos(U), sO = Math.sin(O), cO = Math.cos(O), cI = Math.cos(I);
    return [r * (cO * cU - sO * cI * sU), r * (sO * cU + cO * cI * sU), r * Math.sin(I) * sU];
  };
}
/** 格林威治平恆星時（弧度） */
export function gmst(ms) { const d = ms / 86400000 - 10957.5, c = d / 36525; return ((280.46061837 + 360.98564736629 * d + .000387933 * c * c) % 360) * D; }

export const KINDS = { starlink: 'Starlink', oneweb: 'OneWeb', geo: '同步衛星', tw: '台灣衛星' };
export const LOW = 25; // 仰角高於此值才算在上空，低於這個角度通常會被建築或地形擋住
const STEP = 10000, BLOCK = 300;
/** 解析後端精簡過的文字：名稱,時間,每日圈數,離心率,傾角,升交點,近地點,平近點角,阻力 */
export function parse(text, kind) {
  const out = [];
  for (const row of text.split('\n')) {
    const f = row.split(','); if (f.length < 9) continue;
    const [n, e, i, node, peri, m, bstar] = f.slice(-7).map(Number), at = Date.parse(f.at(-8) + 'Z');
    if (!(n > 0) || !at || !(e < 1)) continue;
    out.push({ name: f.slice(0, -8).join(','), kind, at, n, i, run: sgp4({ n, e, i, node, peri, m, bstar }) });
  }
  return out;
}
/** 轉成跟著地球轉的座標，單位為地球半徑 */
export function place(s, ms) { const [x, y, z] = s.run((ms - s.at) / 60000), a = gmst(ms), c = Math.cos(a), k = Math.sin(a); return [(x * c + y * k) / KM, (y * c - x * k) / KM, z / KM]; }
/** 從地面某處看過去的仰角、方位（度）與距離（公里） */
export function look([lon, lat], v) {
  const a = lon * D, b = lat * D, u = [Math.cos(b) * Math.cos(a), Math.cos(b) * Math.sin(a), Math.sin(b)], d = v.map((x, k) => x - u[k]), r = Math.hypot(...d);
  const e = -d[0] * Math.sin(a) + d[1] * Math.cos(a), n = -d[0] * Math.sin(b) * Math.cos(a) - d[1] * Math.sin(b) * Math.sin(a) + d[2] * Math.cos(b);
  return { up: Math.asin((d[0] * u[0] + d[1] * u[1] + d[2] * u[2]) / r) / D, dir: (Math.atan2(e, n) / D + 360) % 360, km: r * KM };
}
export const compass = d => ['北', '東北', '東', '東南', '南', '西南', '西', '西北'][Math.round(d / 45) % 8];
/** 還有幾分鐘離開上空；半小時內不會離開時為 null */
export function leaves(s, home, ms) { for (let k = 1; k <= 180; k++) if (look(home, place(s, ms + k * 10000)).up < LOW) return k / 6; return null; }

/** 上萬顆衛星不必每一格都重算：每顆 10 秒算一次，其間以直線內插（誤差約 0.1 公里），並分批錯開 */
export class Fleet {
  constructor(sats) { this.sats = sats; const n = sats.length; this.a = new Float64Array(n * 3); this.b = new Float64Array(n * 3); this.due = new Float64Array(Math.ceil(n / BLOCK)); this.pos = new Float64Array(n * 3); }
  fill(buf, from, to, ms) {
    const g = gmst(ms), c = Math.cos(g), k = Math.sin(g);
    for (let i = from; i < to; i++) { const s = this.sats[i], [x, y, z] = s.run((ms - s.at) / 60000); const ok = x * x + y * y + z * z > 6500 ** 2 ? 1 / KM : 0; // 即將墜落的衛星會算出地表以下的位置，不顯示
      buf[i * 3] = ok && (x * c + y * k) * ok; buf[i * 3 + 1] = ok && (y * c - x * k) * ok; buf[i * 3 + 2] = ok && z * ok; }
  }
  /** 更新到指定時間，結果在 pos */
  tick(ms) {
    const { a, b, pos, due, sats } = this;
    for (let q = 0; q < due.length; q++) {
      const from = q * BLOCK, to = Math.min(sats.length, from + BLOCK), end = due[q];
      if (ms >= end || ms < end - STEP) {
        if (ms >= end && ms < end + STEP) { a.set(b.subarray(from * 3, to * 3), from * 3); due[q] = end + STEP; }
        else { due[q] = Math.floor(ms) + STEP * (q + 1) / due.length; this.fill(a, from, to, due[q] - STEP); }
        this.fill(b, from, to, due[q]);
      }
      const f = (ms - due[q]) / STEP + 1; for (let i = from * 3; i < to * 3; i++) pos[i] = a[i] + (b[i] - a[i]) * f;
    }
  }
  at(i) { return [this.pos[i * 3], this.pos[i * 3 + 1], this.pos[i * 3 + 2]]; }
  /** 目前在某地上空的衛星，由高到低 */
  above(home, kinds) {
    const [lo, la] = home.map(x => x * D), u = [Math.cos(la) * Math.cos(lo), Math.cos(la) * Math.sin(lo), Math.sin(la)], P = this.pos, out = [];
    for (let i = 0, k = 0; i < this.sats.length; i++, k += 3) { if (P[k] * u[0] + P[k + 1] * u[1] + P[k + 2] * u[2] < 1 || !kinds.has(this.sats[i].kind)) continue; const l = look(home, [P[k], P[k + 1], P[k + 2]]); if (l.up >= LOW) out.push({ i, ...l }); }
    return out.sort((x, y) => y.up - x.up);
  }
}
