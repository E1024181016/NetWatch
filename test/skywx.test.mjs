import test from 'node:test';
import assert from 'node:assert/strict';
import { ahead, around, aurora, closest, grade, km, peak, stormAt, stormName, sunAt } from '../public/skywx.js';
test('太陽直射點：至日與分日', () => {
  const [lo, la] = sunAt(Date.UTC(2026, 5, 21, 12)); assert.ok(Math.abs(la - 23.44) < .02 && Math.abs(lo) < 1, `${lo} ${la}`);
  const e = sunAt(Date.UTC(2026, 2, 20, 14, 46)); assert.ok(Math.abs(e[1]) < .02, `${e}`); // 2026 春分 14:46 UTC
  assert.ok(Math.abs(sunAt(Date.UTC(2026, 11, 26, 4))[0] - 120) < 1);
});
test('極光格點還原成經緯度', () => {
  const g = Array(180 * 102).fill('#'); g[25 * 180 + 5] = String.fromCharCode(75); g[71 * 180 + 179] = String.fromCharCode(125); g[3] = '%';
  assert.deepEqual(aurora(g.join('')), [[11, 65, 40], [-1, -70, 90]]); assert.deepEqual(aurora('x'), []);
});
test('颱風：位置內插、最接近時間、附近的海纜', () => {
  const P = [[0, 130, 20, 'TS', 0], [100, 126, 22, 'HU', 0], [200, 122, 24, 'HU', 1]];
  assert.deepEqual(stormAt(P, 50).slice(0, 3), [50, 128, 21]); assert.equal(stormAt(P, 999)[1], 122); assert.equal(stormAt(P, -5)[1], 130);
  assert.deepEqual([ahead(P, true).length, ahead(P, false).length], [2, 3]);
  const c = closest(P, [126.1, 22]); assert.ok(c.km < 12 && Math.abs(c.t - 100) < 9);
  const r = around(P, [{ id: 'a', lines: [[[110, 21], [140, 21]]] }, { id: 'b', lines: [[[100, 5], [110, 5]]] }], [{ at: [121.8, 24.8] }, { at: [120, 22] }]);
  assert.deepEqual([r.cables.map(x => x.id), r.landings.length], [['a'], 1]);
  assert.ok(Math.abs(km([121.5, 25], [139.7, 35.7]) - 2100) < 60);
});
test('名稱與等級', () => { assert.deepEqual([peak([[0, 7, true], [1, 4.9, false]]), peak([[0, 1, true], [1, 6.33, false]])], [0, 2]); assert.equal(stormName('TWENTYTHREE'), '未命名 Twentythree'); assert.deepEqual([stormName('SAUDEL'), stormName('BANG-LANG'), grade(0), grade(2), grade(3), grade(5)], ['沙德爾 Saudel', 'Bang-lang', 'good', 'warning', 'serious', 'critical']); });
