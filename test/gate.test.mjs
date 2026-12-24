import test from 'node:test';
import assert from 'node:assert/strict';
import { createGate, steady } from '../lib/gate.mjs';
const sleep = t => new Promise(r => setTimeout(r, t));
test('加密連線與延遲量測不重疊，量測之間可並行', async () => {
  const g = createGate(); let l = 0, h = 0, both = 0, maxL = 0;
  const light = g.light(async () => { l++; maxL = Math.max(maxL, l); if (h) both++; await sleep(60); if (h) both++; l--; });
  const heavy = () => g.heavy(async () => { h++; if (l) both++; await sleep(40); if (l) both++; h--; });
  await Promise.all([light(), light(), heavy(), (async () => { await sleep(100); await Promise.all([light(), heavy()]); })()]);
  assert.equal(both, 0); assert.equal(maxL, 2);
});
test('失敗後不會卡死，等待有上限', async () => {
  const g = createGate(100);
  await assert.rejects(g.heavy(async () => { throw new Error('x'); }));
  await g.light(async () => {})();
  const stuck = g.light(() => sleep(500))(), t0 = Date.now(); await g.heavy(async () => {}); assert.ok(Date.now() - t0 < 400); await stuck;
});
test('量測期間程式卡頓就重測', async () => {
  let n = 0; const block = t => { const e = Date.now() + t; while (Date.now() < e); };
  const run = busy => steady(async () => { n++; if (busy(n)) block(150); await sleep(30); return n; }, { pause: 10, limitMs: 90 });
  assert.equal(await run(i => i === 1), 2);
  n = 0; assert.equal(await run(() => true), 3, '次數有上限');
});
