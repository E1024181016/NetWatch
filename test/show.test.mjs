import test from 'node:test';
import assert from 'node:assert/strict';
import { playlist, Player } from '../public/show.js';
test('輪播：沒有連線或在手機上時略過即時連線', () => {
  assert.deepEqual(playlist({ places: 2 }), ['world', 'nation', 'live', 'outages']);
  assert.deepEqual(playlist({ places: 0 }), ['world', 'nation', 'outages']);
  assert.deepEqual(playlist({ places: 1, sats: 9 }), ['world', 'nation', 'live', 'sats', 'outages']);
  assert.deepEqual(playlist({ places: 0, space: true, storms: 1 }), ['world', 'nation', 'space', 'storms', 'outages'], '沒有颱風時不排入');
  assert.equal(playlist({ places: 0, hosting: true }).at(-1), 'hosting');
  assert.deepEqual(playlist({ places: 2, mobile: true }), ['world', 'nation', 'outages']);
});
test('輪播：進度、暫停、前後切換與清單改變', () => {
  const p = new Player(['a', 'b', 'c'], 0);
  assert.equal(p.progress(10000), .5); p.pause(10000); assert.equal(p.progress(99000), .5); p.pause(99000); assert.equal(p.progress(104000), .75);
  p.go(-1, 0); assert.equal(p.scene, 'c'); p.go(1, 0); assert.equal(p.scene, 'a'); p.go(1, 0);
  assert.equal(p.update(['a', 'x', 'b'], 5), false); assert.equal(p.scene, 'b');
  assert.equal(p.update(['a', 'x'], 9), true); assert.equal(p.scene, 'a'); assert.equal(p.progress(9), 0);
});
