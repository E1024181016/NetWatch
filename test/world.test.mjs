import test from 'node:test'; import assert from 'node:assert/strict';
import { CENTER, byPlace, countryName } from '../public/world.js';
test('各國中心都在合理範圍', () => {
  const v = Object.entries(CENTER); assert.ok(v.length > 220);
  for (const [k, [x, y]] of v) assert.ok(k.length === 2 && Math.abs(x) <= 180 && Math.abs(y) <= 90, k);
  assert.deepEqual([countryName('TW'), countryName('hk')], ['台灣', '香港']);
});
test('連線依地點合併', () => {
  const i = (ip, x) => ({ ip, n: 1, lan: false, place: null, at: null, cc: null, ms: null, ...x });
  const r = byPlace([
    { name: 'a.exe', items: [i('1', { place: '東京', cc: 'jp', at: [139.7, 35.7], n: 3 }), i('2', { ms: 3 }), i('3', { ms: 60 }), i('4', { lan: true })] },
    { name: 'b.exe', items: [i('5', { place: '東京', cc: 'jp', at: [139.7, 35.7] }), i('6', { place: '台北', cc: 'tw', at: [121.5, 25] }), i('7', { place: '德國', cc: 'de' })] },
  ], ms => ms != null && ms < 8);
  assert.deepEqual(r.spots.map(s => [s.name, s.n, s.list.length]), [['台灣', 2, 2], ['東京', 4, 2], ['德國', 1, 1]]);
  assert.equal(r.spots[0].list[0].guess, true);
  assert.deepEqual(r.lost.map(x => x.item.ip), ['3']);
});
