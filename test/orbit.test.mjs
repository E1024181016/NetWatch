import test from 'node:test';
import assert from 'node:assert/strict';
import { sgp4, gmst, parse, place, look, leaves, compass, Fleet, KM } from '../public/orbit.js';
test('SGP4 與 Spacetrack Report No. 3 的範例相符', () => {
  const run = sgp4({ n: 16.05824518, e: .0086731, i: 72.8435, node: 115.9689, peri: 52.6988, m: 110.5714, bstar: .66816e-4 });
  for (const [t, want] of [[0, [2328.97048951, -5995.22076416, 1719.97067261]], [360, [2456.10705566, -6071.93853760, 1222.89727783]], [720, [2567.56195068, -6112.50384522, 713.96397400]]])
    run(t).forEach((x, k) => assert.ok(Math.abs(x - want[k]) < .05, `${t} 分 第 ${k} 軸：${x} 應為 ${want[k]}`));
});
test('恆星時：2000/1/1 12:00 為 280.46 度', () => assert.ok(Math.abs(gmst(Date.UTC(2000, 0, 1, 12)) * 180 / Math.PI - 280.4606) < .001));
test('仰角與方位', () => {
  const z = look([121, 24], [121, 24].length && (([a, b]) => [1.1 * Math.cos(b) * Math.cos(a), 1.1 * Math.cos(b) * Math.sin(a), 1.1 * Math.sin(b)])([121 * Math.PI / 180, 24 * Math.PI / 180]));
  assert.ok(Math.abs(z.up - 90) < .001 && Math.abs(z.km - .1 * KM) < .01);
  const g = look([0, 45], [6.6, 0, 0]); assert.ok(Math.abs(g.dir - 180) < .001 && g.up > 37 && g.up < 39);
  assert.deepEqual([0, 44, 180, 350].map(compass), ['北', '東北', '南', '北']);
});
test('解析、分批推算與直接推算一致', () => {
  const at = '2026-12-25T05:26:41.610336', t0 = Date.parse(at + 'Z');
  const rows = Array.from({ length: 700 }, (_, k) => `SAT-${k},${at},15.7420909,.00039973,53.1421,${k % 360},114.2537,${k * 7 % 360},.98E-3`);
  const s = parse(rows.join('\n') + '\n壞掉的一行\n', 'starlink'); assert.equal(s.length, 700);
  const f = new Fleet(s);
  for (const ms of [t0, t0 + 400, t0 + 9900, t0 + 25000, t0 + 26000, t0 + 9e6]) { f.tick(ms); for (const i of [0, 299, 300, 699]) { const p = place(s[i], ms), q = f.at(i); assert.ok(Math.hypot(...p.map((x, k) => x - q[k])) * KM < .3, `${i} ${ms}`); } }
  const up = f.above([121, 23.8], new Set(['starlink'])); assert.ok(up.length > 0 && up.every((x, k) => x.up >= 25 && (!k || up[k - 1].up >= x.up)));
  const m = leaves(s[up[0].i], [121, 23.8], t0 + 9e6); assert.ok(m > 0 && m < 10);
  assert.equal(f.above([121, 23.8], new Set(['geo'])).length, 0);
});
