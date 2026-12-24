import test from 'node:test';
import assert from 'node:assert/strict';
import { cableSegment } from '../public/cablepath.js';
import { landingRegion } from '../lib/sources.mjs';
const L = [{ at: [121.8, 24.9], region: 'tw' }, { at: [140, 35], region: 'jp' }, { at: [130, 31], region: 'jp' }, { at: [-124, 43], region: 'us' }, { at: [104, 1.3], region: 'sg' }];
test('只取台灣到目的地的區段，包含主幹中途的分支與換日線', () => {
  const c = { lines: [[[104, 1.3], [118, 20], [126, 24], [145, 33], [180, 40]], [[121.8, 24.9], [126.05, 24.05]], [[140, 35], [145, 33.05]], [[-180, 40], [-124, 43]]] };
  const jp = cableSegment(c, L, 'jp', [139.7, 35.7]); assert.deepEqual(jp.path[0], [121.8, 24.9]); assert.deepEqual(jp.path.at(-1), [140, 35]); assert.ok(jp.path.every(p => p[0] > 121 && p[0] < 146)); assert.ok(jp.km > 2300 && jp.km < 3300, String(jp.km));
  const us = cableSegment(c, L, 'us', [-118, 34]); assert.deepEqual(us.path.at(-1), [-124, 43]); assert.ok(us.km > 9000 && us.km < 12500, String(us.km));
  assert.equal(cableSegment(c, L, 'kr'), null); assert.equal(cableSegment({ lines: [[[0, 0], [1, 1]]] }, L, 'jp'), null);
});
test('多個登陸站時選靠近目的城市的', () => {
  const c = { lines: [[[121.8, 24.9], [130, 31], [140, 35]]] };
  assert.deepEqual(cableSegment(c, L, 'jp', [139.7, 35.7]).path.at(-1), [140, 35]); assert.deepEqual(cableSegment(c, L, 'jp', [130.4, 31.6]).path.at(-1), [130, 31]);
});
test('離島登陸站不算本島', () => {
  assert.equal(landingRegion({ id: 'toucheng-taiwan', at: [121.8, 24.9] }), 'tw'); assert.equal(landingRegion({ id: 'lake-ci-taiwan', at: [118.3, 24.5] }), null); assert.equal(landingRegion({ id: 'dongyin-taiwan', at: [120.5, 26.4] }), null); assert.equal(landingRegion({ id: 'chikura-japan', at: [140, 35] }), 'jp');
});
