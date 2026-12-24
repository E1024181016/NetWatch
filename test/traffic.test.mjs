import test from 'node:test';
import assert from 'node:assert/strict';
import * as T from '../lib/traffic.mjs';
import { edgeSite } from '../lib/svcpath.mjs';
import { parseMs, orgOf, locate } from '../lib/routes.mjs';
test('TPIX 頁面', () => {
  const h = "<p>The statistics were last updated <b>Thursday, 24 December 2026 at 22:35</b></p>`Daily' Graph (5 Minute Average)<table><tr><td>Max</td><td>In</td><td>463.8 Gb/s (1.3%)</td><td>322.6 Gb/s (0.9%)</td><td>1.2 Tb/s (1.3%)</td></tr><tr><td>Out</td><td>1.0 Gb/s</td></tr></table>`Weekly' Graph <td>In</td><td>9 Gb/s</td>";
  const r = T.parseTpix(h); assert.deepEqual([r.max, r.avg, r.now].map(Math.round), [463.8e9, 322.6e9, 1.2e12]); assert.equal(new Date(r.at).toISOString(), '2026-12-24T14:35:00.000Z');
  assert.throws(() => T.parseTpix('<html>維護中</html>'), /格式/);
});
test('介面計數可辨識中文名稱', () => {
  const b = Buffer.concat([Buffer.from('  1500  1  7009860450  4811437610  '), Buffer.from([0xa4, 0x41, 0xa4, 0xd3, 0xba, 0xf4, 0xb8, 0xf4]), Buffer.from('\r\n')]);
  assert.deepEqual(T.parseCounters(b, '乙太網路'), { rx: 7009860450, tx: 4811437610 }); assert.equal(T.parseCounters(b, 'Wi-Fi'), null);
});
test('每日用量：速率、歸零、跨日與長時間中斷', () => {
  const c = (rx, tx, name = 'a') => ({ name, rx, tx }); let u = T.addUsage(null, c(1000, 100), 0, 'd1'); assert.equal(u.rate, null); assert.equal(u.rx, 0);
  u = T.addUsage(u, c(3000, 300), 1e4, 'd1'); assert.deepEqual([u.rx, u.tx, u.rate.rx], [2000, 200, 200]);
  u = T.addUsage(u, c(50, 5), 2e4, 'd1'); assert.deepEqual([u.rx, u.rate], [2000, null]);
  u = T.addUsage(u, c(1050, 5), 36e5, 'd1'); assert.deepEqual([u.rx, u.rate], [3000, null]);
  assert.equal(T.addUsage(u, c(1150, 5), 36e5 + 1e4, 'd2').rx, 100); assert.equal(T.addUsage(u, c(9e9, 5), 9e7, 'd2').rx, 0);
  assert.equal(T.addUsage(u, c(5000, 9, 'b'), 36e5 + 1e4, 'd1').rx, 3000);
});
test('服務機房只採用明確標示', () => {
  assert.equal(edgeSite({ 'cf-ray': 'a6f050e0cad76bb4-SJC' }).city, '聖荷西'); assert.equal(edgeSite({ 'x-amz-cf-pop': 'TPE51-P1' }).city, '台北');
  assert.equal(edgeSite({ 'x-served-by': 'cache-nrt-rjtf7700052-NRT' }).city, '東京'); assert.equal(edgeSite({}, 'edge-star-mini-shv-01-tpe1.facebook.com').city, '台北');
  assert.equal(edgeSite({ 'x-served-by': 't4_p' }, 'prod.ftl4.netflix.com'), null); assert.equal(edgeSite({ 'cf-ray': 'x-ZZZ' }).cc, null);
});
test('節點延遲與名稱', () => {
  assert.equal(parseMs('Reply from 1.1.1.1: bytes=32 time=26ms TTL=55\r\nReply: bytes=32 time=24ms TTL=55\r\nMinimum = 1ms'), 24); assert.equal(parseMs('time<1ms TTL=64'), 1); assert.equal(parseMs('timed out'), null);
  assert.equal(locate('msn-pa-gw.hinet.net').city, '帕羅奧圖'); assert.equal(locate('220-128-27-153.skc1-4111.hinet.net').cc, 'tw'); assert.equal(locate('h254.s98.ts.hinet.net').cc, 'tw'); assert.equal(locate('1-2-3-4.hinet-ip.hinet.net'), null);
  assert.equal(orgOf(32934, 'FACEBOOK - Facebook, Inc., US'), 'Meta'); assert.equal(locate('po3.owr03.tpe03.ntwk.msn.net').city, '台北');
});
