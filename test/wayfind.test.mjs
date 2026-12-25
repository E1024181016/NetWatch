import test from 'node:test';
import assert from 'node:assert/strict';
import { network } from '../public/wayfind.js';
import { km } from '../public/cablepath.js';
const box = (w, s, e, n) => [[w, s], [e, s], [e, n], [w, n], [w, s]];
const land = [box(120.1, 22, 121.9, 25.2), box(135, 34, 141, 37), box(-124.4, 25, -70, 49), box(-5, 42, 25, 54)];
const pacific = { id: 'pac', lines: [[[121.8, 24.9], [130, 28], [160, 42], [180, 44]], [[-180, 44], [-150, 42], [-120.6, 34.6]]] };
const TPE = [121.5, 25.05], LAX = [-118.2, 34], DFW = [-96.8, 32.8], IAD = [-77.4, 39], PAR = [2.35, 48.9];
const total = p => p.slice(1).reduce((s, v, i) => s + km(p[i], v), 0);
test('跨海沿著海纜，並能跨過換日線', () => {
  const r = network([pacific], land)(TPE, LAX);
  assert.deepEqual(r.cables, ['pac']); assert.deepEqual([r.path[0], r.path.at(-1)], [TPE, LAX]);
  assert.ok(r.path.some(p => p[1] > 41)); assert.ok(total(r.path) > 10500 && total(r.path) < 13500, String(total(r.path)));
});
test('陸上沿著骨幹城市，不憑空跨海', () => {
  const go = network([pacific], land), r = go(LAX, IAD);
  assert.ok(r.path.length > 4 && !r.cables.length); assert.equal(go(IAD, PAR), null); assert.equal(go(TPE, TPE), null);
  assert.ok(go(LAX, DFW).path.some(p => km(p, [-112.1, 33.4]) < 5));
});
test('避開斷線的海纜，規劃中與國內的不列入', () => {
  const detour = { id: 'b', lines: [[[121.8, 24.9], [130, 20], [165, 25], [180, 28]], [[-180, 28], [-150, 30], [-120.6, 34.6]]] };
  assert.deepEqual(network([pacific, detour], land)(TPE, LAX, new Set(['pac'])).cables, ['b']);
  assert.equal(network([{ ...pacific, planned: true }], land)(TPE, LAX), null); assert.equal(network([{ ...pacific, regions: [] }], land)(TPE, LAX), null);
});
