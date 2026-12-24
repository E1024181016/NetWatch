import test from 'node:test';
import assert from 'node:assert/strict';
import * as B from '../lib/blocking.mjs';
const R = [{ name: 'H', ip: 'h', group: 'tw' }, { name: 'Q', ip: 'q', group: 'tw' }, { name: 'C', ip: 'c', group: 'global' }];
const A = ip => ({ status: 'NOERROR', a: ip ? [ip] : [] }), BL = A('182.173.0.181'), NX = { status: 'NXDOMAIN', a: [] }, TO = { status: 'TIMEOUT', a: [] };
const by = m => async ip => m[ip];
test('網域輸入', () => {
  assert.equal(B.cleanDomain(' https://User@Www.Example.com:8080/a?b=1 '), 'www.example.com');
  assert.equal(B.cleanDomain('測試.tw'), 'xn--g6w251d.tw');
  for (const x of ['', 'localhost', '192.168.1.1', 'a b.com', '-a.com', 'x'.repeat(64) + '.com', '[::1]', null]) assert.equal(B.cleanDomain(x), null, String(x));
});
test('單一網域判斷', async () => {
  const s = async m => (await B.checkDomain('x.com', R, by(m))).state;
  assert.equal(await s({ h: BL, q: BL, c: A('1.2.3.4') }), 'blocked');
  assert.equal(await s({ h: BL, q: A('1.2.3.4'), c: A('1.2.3.4') }), 'blocked');
  assert.equal(await s({ h: A('5.6.7.8'), q: A('1.2.3.4'), c: A('1.2.3.4') }), 'ok', 'CDN 位址不同不算封鎖');
  assert.equal(await s({ h: NX, q: NX, c: A('1.2.3.4') }), 'differs');
  assert.equal(await s({ h: NX, q: NX, c: NX }), 'none');
  assert.equal(await s({ h: TO, q: TO, c: A('1.2.3.4') }), 'unknown');
});
test('共用平台：封鎖立即通知，解除需兩回合，斷網不算解除', async () => {
  const p = [{ name: 'CF', domain: 'cloudfront.net' }], tw = R.slice(0, 2), run = m => B.checkPlatforms(p, tw, by(m));
  const bad = await run({ h: BL, q: A() }), clean = await run({ h: A(), q: A() }), off = await run({ h: TO, q: TO });
  assert.deepEqual(bad[0].by, ['H']);
  let s = B.updateBlocks({}, clean, 0); assert.equal(s.alerts.length, 0);
  s = B.updateBlocks({}, bad, 0); assert.equal(s.alerts.length, 1);
  assert.equal(B.updateBlocks(s.next, bad, 1).alerts.length, 0);
  assert.ok(B.updateBlocks(B.updateBlocks(s.next, off, 1).next, off, 2).next['cloudfront.net']);
  s = B.updateBlocks(s.next, clean, 60e3); assert.equal(s.alerts.length, 0);
  s = B.updateBlocks(s.next, clean, 94 * 60e3); assert.match(s.alerts[0].detail, /94 分鐘/); assert.deepEqual(s.next, {});
});
test('只有子網域被封時不誤報整個平台', async () => {
  const r = await B.checkPlatforms([{ name: 'P', domain: 'pages.dev' }], R.slice(0, 1), async (ip, n) => n === 'bad.pages.dev' ? BL : NX);
  assert.deepEqual(r[0].by, []);
});
test('官方清單', () => {
  const csv = '\ufeff民國年月,網域,網站性質,法律依據,聲請單位\r\n' + Array.from({ length: 1000 }, (_, i) => `11412,a${i}.com,金融保險,x,y`).join('\r\n') + '\r\n11512,cloudfront.net,資訊服務,x,y\r\n';
  const rows = B.parseList(csv), s = B.listStats(rows, [{ domain: 'cloudfront.net' }]);
  assert.deepEqual([s.total, s.first, s.last, s.lastCount, s.shared], [1001, '11412', '11512', 1, ['cloudfront.net']]);
  assert.throws(() => B.parseList('<html>')); assert.throws(() => B.parseList(csv.slice(0, 100)));
  assert.deepEqual(B.parents('a.b.com'), ['a.b.com', 'b.com']);
});
