// 自訂風格：由底稿、重點色與背景色推算整套配色，並保證文字看得清楚
const hex = s => [1, 3, 5].map(i => parseInt(s.slice(i, i + 2), 16)), out = c => '#' + c.map(v => Math.round(Math.max(0, Math.min(255, v))).toString(16).padStart(2, '0')).join('');
export const mix = (a, b, k) => { const x = hex(a), y = hex(b); return out(x.map((v, i) => v + (y[i] - v) * k)); };
const lum = s => { const [r, g, b] = hex(s).map(v => (v /= 255) <= .04045 ? v / 12.92 : ((v + .055) / 1.055) ** 2.4); return .2126 * r + .7152 * g + .0722 * b; };
export const contrast = (a, b) => { const x = lum(a), y = lum(b); return (Math.max(x, y) + .05) / (Math.min(x, y) + .05); };
const rgba = (c, a) => `rgba(${hex(c)},${a})`;
/** 往 to 的方向調整，直到符合條件 */
const until = (c, to, ok) => { for (let k = 0; k < 1; k += .02) { const x = mix(c, to, k); if (ok(x)) return x; } return to; };
/** 紅、橙、黃保留給海纜障礙 */
export const alarming = c => { const [r, g, b] = hex(c), hi = Math.max(r, g, b), d = hi - Math.min(r, g, b); if (d < 50) return false; const h = (hi === r ? (g - b) / d : hi === g ? 2 + (b - r) / d : 4 + (r - g) / d) * 60; return h < 68 && h > -42 || h > 318; };
const HEX = /^#[0-9a-f]{6}$/i, within = (v, a, b, d) => typeof v === 'number' && v >= a && v <= b ? v : d;
/** 讀出的設定可能不完整，補上預設值；styles 為內建風格 */
export function clean(o, styles) {
  o = o && typeof o === 'object' ? o : {}; const base = Object.hasOwn(styles, o.base ?? '') ? o.base : 'rgb', s = styles[base];
  return { base, glow: HEX.test(o.glow) ? o.glow : s[5], bg: HEX.test(o.bg) ? o.bg : s[2], light: o.light === 'duo' ? 'duo' : 'rainbow', a: HEX.test(o.a) ? o.a : '#00e5ff', b: HEX.test(o.b) ? o.b : '#ff2bd6', speed: within(o.speed, .3, 3, 1), lit: within(o.lit, .2, 1, 1) };
}
/** 回傳 CSS 變數、地球配色，以及為了看得清楚而做的調整 */
export function derive(o) {
  const day = o.base === 'day', notes = [], cap = o.base === 'blueprint' ? .034 : .018;
  const bg = day ? until(o.bg, '#ffffff', c => lum(c) >= .84) : until(o.bg, '#000000', c => lum(c) <= cap);
  if (bg !== o.bg.toLowerCase()) notes.push(day ? '背景已調淡，深色文字才看得清楚。' : '背景已調暗，淺色文字才看得清楚。');
  const surface = day ? mix(bg, '#ffffff', .75) : mix(bg, '#ffffff', .03), ink = day ? '#10232f' : '#f2f5f9', far = day ? '#000000' : '#ffffff';
  const clear = (c, n) => contrast(c, surface) >= n && contrast(c, bg) >= n, glow = until(o.glow, far, c => clear(c, 4.6));
  if (glow !== o.glow.toLowerCase()) notes.push(`重點色已調${day ? '深' : '亮'}，文字才看得清楚。`);
  const soft = (k, n) => until(mix(ink, bg, k), ink, c => clear(c, n)), on = contrast(glow, '#05080c') > contrast(glow, '#ffffff') ? '#05080c' : '#ffffff';
  const vars = { plane: bg, surface: o.base === 'aurora' ? rgba(surface, .72) : surface, ink, ink2: soft(.42, 6), ink3: soft(.2, 8), grid: mix(bg, ink, .12), axis: mix(bg, ink, .36), glow, border: day ? mix(bg, ink, .16) : rgba(glow, .28), pop: day ? '#ffffff' : mix(bg, '#ffffff', .05), on, fa: o.a, fb: o.b, spd: o.speed, lit: o.lit };
  if (day) return { vars, globe: { speed: o.speed, lit: o.lit }, notes }; // 晴日的地圖維持深色
  vars.veil = rgba(bg, .86);
  const warm = alarming(glow), tone = warm ? '#d5dbe6' : glow, duo = o.light === 'duo' && [o.a, o.b];
  if (warm) notes.push('海纜維持底稿的顏色，避免和代表障礙的紅、黃色混淆。');
  if (duo && duo.some(alarming)) notes.push('海纜上的光點不使用紅、黃色，避免和障礙混淆。');
  const globe = { land: mix(bg, tone, .2), coast: mix(bg, tone, .55), sea: [mix(bg, tone, .06), mix(bg, tone, .035), bg], bg, grid: rgba(tone, .1), other: rgba(tone, .22), glow, ink, veil: rgba(bg, .88), halo: [hex(glow).join(), hex(glow).join(), o.base === 'rgb' ? .12 : .4, o.base === 'rgb' ? .02 : .12], speed: o.speed, lit: o.lit, flow: duo || null };
  if (!warm) { globe.ok = vars.cable = glow; globe.spark = mix(glow, '#ffffff', .7); }
  return { vars, globe, notes };
}
