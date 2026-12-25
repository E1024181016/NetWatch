// 太空天氣與颱風的計算，不涉及畫面
const D = Math.PI / 180, R = 6371;
const vec = ([lo, la]) => { const c = Math.cos(la * D); return [c * Math.cos(lo * D), c * Math.sin(lo * D), Math.sin(la * D)]; };
export const km = (a, b) => { const p = vec(a), q = vec(b); return 2 * R * Math.asin(Math.min(1, Math.hypot(p[0] - q[0], p[1] - q[1], p[2] - q[2]) / 2)); };
/** 太陽直射點 [經度, 緯度]，誤差約 0.01 度 */
export function sunAt(ms) {
  const n = ms / 864e5 - 10957.5, g = (357.528 + .9856003 * n) * D, l = (280.46 + .9856474 * n + 1.915 * Math.sin(g) + .02 * Math.sin(2 * g)) * D, e = 23.439 * D;
  const ra = Math.atan2(Math.cos(e) * Math.sin(l), Math.cos(l)) / D, st = 280.46061837 + 360.98564736629 * n;
  return [((ra - st) % 360 + 540) % 360 - 180, Math.asin(Math.sin(e) * Math.sin(l)) / D];
}
/** 後端的極光字串展開為 [經度, 緯度, 機率]，太低的略過 */
export function aurora(grid, min = 4) {
  const out = []; if (grid?.length !== 180 * 102) return out;
  for (let r = 0; r < 102; r++) for (let c = 0; c < 180; c++) { const v = grid.charCodeAt(r * 180 + c) - 35; if (v >= min) out.push([c * 2 + 1 > 180 ? c * 2 - 359 : c * 2 + 1, r < 51 ? 40 + r : r - 141, v]); }
  return out;
}
export const G = ['沒有地磁風暴', '輕微地磁風暴', '中等地磁風暴', '強烈地磁風暴', '嚴重地磁風暴', '極端地磁風暴'];
/** 三種等級各自代表的影響 */
export const EFFECT = {
  g: ['對衛星與電網沒有影響', '低軌衛星的軌道可能略受影響', '衛星可能需要修正軌道，高緯度可見極光', '衛星定位可能間歇變差，低軌衛星阻力增加', '衛星定位可能中斷數小時，衛星與電網需要因應', '衛星與電網可能出現大範圍問題，定位可能失效數日'],
  r: ['短波通訊正常', '白天那一側的短波通訊略為減弱', '白天那一側的短波可能中斷數十分鐘', '白天那一側的短波大範圍中斷約一小時，定位略受影響', '白天那一側的短波中斷一到兩小時，定位誤差增加', '白天那一側的短波完全中斷數小時，定位失準'],
  s: ['衛星電子設備沒有額外風險', '極區短波略受影響', '衛星偶爾出現單次錯誤', '衛星可能出現錯誤，太陽能板效率略降', '衛星可能出現記憶體錯誤與定向問題', '衛星可能失效，極區短波完全中斷'],
};
/** 預報中最高的地磁風暴等級 */
export const peak = kp => Math.max(0, ...kp.filter(k => !k[2]).map(k => k[1] >= 9 ? 5 : Math.floor(k[1]) - 4));
export const grade = v => v >= 4 ? 'critical' : v >= 3 ? 'serious' : v >= 1 ? 'warning' : 'good';

/** 台灣常用的颱風中文譯名；沒有把握的不列，直接顯示英文 */
const NAMES = Object.fromEntries('Saudel沙德爾 Nangka南卡 Etau艾陶 Atsani閃電 Krovanh科羅旺 Dujuan杜鵑 Surigae舒力基 Choi-wan彩雲 Koguma小熊 Champi薔琵 In-fa烟花 Cempaka查帕卡 Nepartak尼伯特 Lupit盧碧 Mirinae銀河 Nida妮妲 Omais奧麥斯 Chanthu璨樹 Dianmu電母 Mindulle蒲公英 Lionrock獅子山 Namtheun南修 Malou瑪瑙 Nyatoh妮亞圖 Malakas馬勒卡 Megi梅姬 Aere艾利 Songda桑達 Trases翠絲 Mulan木蘭 Meari米雷 Tokage蝎虎 Muifa梅花 Merbok莫柏 Nanmadol南瑪都 Talas塔拉斯 Kulap庫拉 Roke洛克 Sonca桑卡 Nesat尼莎 Haitang海棠 Banyan榕樹 Pakhar帕卡 Sanvu珊瑚 Mawar瑪娃 Guchol谷超 Talim泰利 Khanun卡努 Lan蘭恩 Saola蘇拉 Damrey丹瑞 Haikui海葵 Kirogi鴻雁 Koinu小犬 Bolaven布拉萬 Sanba三巴 Jelawat鯉魚 Ewiniar艾維尼 Maliksi馬力斯 Gaemi凱米 Prapiroon巴比侖 Maria瑪莉亞 Ampil安比 Wukong悟空 Jongdari雲雀 Shanshan珊珊 Jangmi薔蜜 Mekkhala米克拉 Higos無花果 Bavi巴威 Maysak梅莎 Noul紅霞 Dolphin白海豚 Chan-hom昌鴻'.split(' ').map(x => { const m = x.match(/^([A-Za-z-]+)(.+)$/); return [m[1].toLowerCase(), m[2]]; }));
export function stormName(n) { const zh = NAMES[n.toLowerCase()], en = n[0] + n.slice(1).toLowerCase(); return zh ? `${zh} ${en}` : /^(one|two|three|four|five|six|seven|eight|nine|ten|eleven|twelve|(thir|four|fif|six|seven|eigh|nine)teen|(twen|thir|for)ty(one|two|three|four|five|six|seven|eight|nine)?)$/.test(en.toLowerCase()) ? `未命名 ${en}` : en; }
export const POWER = { TD: ['熱帶低壓', '#6fc7ff'], TS: ['熱帶風暴', '#ffd35c'], HU: ['颱風', '#ff6b5e'] };
export const NEAR = 200; // 公里；大約是暴風圈會影響到的距離

/** 某時刻的位置；points 為 [時間, 經, 緯, 強度, 是否預測] */
export function stormAt(points, t) {
  if (t <= points[0][0]) return points[0]; let i = points.findIndex(p => p[0] >= t); if (i < 0) return points.at(-1);
  const a = points[i - 1], b = points[i], k = (t - a[0]) / (b[0] - a[0]); return [t, a[1] + (b[1] - a[1]) * k, a[2] + (b[2] - a[2]) * k, b[3], b[4]];
}
/** 仍在活動時只看目前位置之後的預測，已結束的看整條路徑 */
export function ahead(points, on) { if (!on) return points; const i = points.findLastIndex(p => !p[4]); return points.slice(Math.max(0, i)); }
/** 最接近某地的時間與距離 */
export function closest(points, at) {
  let best = null; const see = p => { const d = km([p[1], p[2]], at); if (!best || d < best.km) best = { km: d, t: p[0] }; };
  if (points.length === 1) see(points[0]);
  for (let i = 1; i < points.length; i++) for (let k = 0; k <= 12; k++) see(stormAt(points, points[i - 1][0] + (points[i][0] - points[i - 1][0]) * k / 12));
  return best;
}
/** 路徑附近的海纜與登陸站 */
export function around(points, cables, landings) {
  const T = []; for (let i = 0; i < points.length; i++) { const a = points[Math.max(0, i - 1)], b = points[i], n = Math.max(1, Math.ceil(km([a[1], a[2]], [b[1], b[2]]) / 30)); for (let k = 1; k <= n; k++) T.push(vec([a[1] + (b[1] - a[1]) * k / n, a[2] + (b[2] - a[2]) * k / n])); }
  const lim = 2 * Math.sin(NEAR / R / 2), hit = p => { const v = vec(p); return T.some(q => Math.abs(q[2] - v[2]) < lim && Math.hypot(q[0] - v[0], q[1] - v[1], q[2] - v[2]) < lim); };
  const cross = l => l.some((b, i) => { if (!i) return hit(b); const a = l[i - 1], n = Math.max(1, Math.ceil(Math.hypot(b[0] - a[0], b[1] - a[1]) / .4)); for (let k = 1; k <= n; k++) if (hit([a[0] + (b[0] - a[0]) * k / n, a[1] + (b[1] - a[1]) * k / n])) return true; return false; });
  return { cables: cables.filter(c => c.lines.some(cross)), landings: landings.filter(l => hit(l.at)) };
}
export const STATION = { Toucheng: '頭城', 'Pa Li': '八里', Tanshui: '淡水', Fangshan: '枋山', Dawu: '大武', Guningtou: '古寧頭', 'Lake Ci': '慈湖', Wujie: '五結', Dongyin: '東引', Nangan: '南竿', Beigan: '北竿', Xiju: '西莒', Yuanli: '苑裡', 'Jinhu Township': '金湖', 'Jincheng Township': '金城', Budai: '布袋', 'Huxi Township': '湖西', 'Xiyu Township': '西嶼', Magong: '馬公', Tainan: '臺南', Taoyuan: '桃園' };
