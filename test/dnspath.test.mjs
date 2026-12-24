import test from 'node:test';
import assert from 'node:assert/strict';
import * as N from '../lib/dnspath.mjs';
test('機房代號', () => {
  const s = x => { const r = N.siteOf(x); return r && [r.city, r.cc]; };
  assert.deepEqual(s('tpe03'), ['台北', 'tw']); assert.deepEqual(s('ns1.tw-tpe.k.ripe.net'), ['台北', 'tw']); assert.deepEqual(s('M-KHH-1'), ['高雄', 'tw']);
  assert.deepEqual(s('nnn1-jptyo-1b'), ['東京', 'jp']); assert.deepEqual(s('res725.qsin6'), ['新加坡', 'sg']); assert.deepEqual(s('r4.nrt'), ['東京', 'jp']);
  assert.deepEqual(s('1.twix.dns.tw'), [null, 'tw']); assert.deepEqual(s('unknown'), [null, null]); assert.equal(s(null), null);
});
test('Google 機房對照表以網段比對', () => {
  const t = '173.194.170.0/24 grq 173.194.171.0/25 tpe 173.194.171.128/26 del';
  assert.equal(N.findRange(t, '173.194.171.24'), 'tpe'); assert.equal(N.findRange(t, '173.194.171.130'), 'del'); assert.equal(N.findRange(t, '9.9.9.9'), null);
});
test('TXT 解析與損壞封包', () => {
  const b = Buffer.concat([Buffer.from([0, 1, 0x84, 0, 0, 1, 0, 1, 0, 0, 0, 0, 1, 97, 0, 0, 16, 0, 3, 0xc0, 12, 0, 16, 0, 3, 0, 0, 0, 0, 0, 6, 5]), Buffer.from('tpe03')]);
  assert.deepEqual(N.parseTxt(b), ['tpe03']); assert.deepEqual(N.parseTxt(b.subarray(0, 20)), []); assert.equal(N.parseTxt(Buffer.alloc(3)), null);
});
test('可能海纜：以第一個境外地點為準，斷纜分開列', () => {
  const c = [{ id: 'a', tw: true, regions: ['jp', 'us'] }, { id: 'b', tw: true, regions: ['jp'] }, { id: 'p', tw: true, planned: true, regions: ['jp'] }, { id: 'x', regions: ['jp'] }, { id: 's', tw: true, regions: ['sg'] }], cut = new Set(['b']);
  const seg = cc => [{ places: [{ cc: 'tw' }] }, { places: [{ cc }] }];
  assert.deepEqual(N.possibleCables({ segments: seg('jp'), place: { cc: 'sg' } }, c, cut), { via: 'jp', basis: 'trace', ok: ['a'], cut: ['b'] });
  assert.deepEqual(N.possibleCables({ segments: [], place: { cc: 'sg' } }, c, cut), { via: 'sg', basis: 'site', ok: ['s'], cut: [] });
  assert.equal(N.possibleCables({ place: { cc: 'tw' } }, c, cut).via, 'tw'); assert.equal(N.possibleCables({}, c, cut).via, null);
  assert.equal(N.possibleCables({ dest: 'us' }, c, cut).basis, 'dest');
});
test('機房換國家需連續兩次', () => {
  const tw = { cc: 'tw' }, jp = { cc: 'jp' }; let r = N.updateSite(null, tw, 0); assert.equal(r.change, null);
  r = N.updateSite(r.state, jp, 1); assert.equal(r.change, null); assert.equal(r.state.site.cc, 'tw');
  assert.equal(N.updateSite(N.updateSite(r.state, tw, 2).state, jp, 3).change, null);
  r = N.updateSite(r.state, null, 2); r = N.updateSite(r.state, jp, 3); assert.deepEqual([r.change.from.cc, r.change.to.cc], ['tw', 'jp']);
});
