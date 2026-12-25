import test from 'node:test';
import assert from 'node:assert/strict';
import { COLO, REGIONS, azureIn, cities, loose } from '../public/clouds.js';
test('每個地區都有對應的城市，代號不重複', () => {
  for (const p in REGIONS) { const ids = REGIONS[p].map(r => r[0]); assert.equal(new Set(ids).size, ids.length, p); }
  assert.ok(cities(null).every(c => c.cc && c.at.every(Number.isFinite) && Math.abs(c.at[1]) < 70)); assert.equal(cities(null)[0].cc, 'tw');
  assert.ok(COLO.size > 340 && [...COLO.values()].every(c => c.at.every(Number.isFinite))); assert.equal(COLO.get('TPE').cc, 'tw');
});
test('Azure 由文字找出地區，相近的名稱不混淆', () => {
  assert.deepEqual(azureIn('Virtual Machines - East US 2 and North Central US'), ['North Central US', 'East US 2']);
  assert.deepEqual(azureIn('Impact in Southeast Asia, Taiwan North.').sort(), ['Southeast Asia', 'Taiwan North']); assert.deepEqual(azureIn('Global issue'), []);
});
test('通報併入城市，中斷的排最前，已恢復的不算', () => {
  const d = { aws: [{ r: ['me-south-1'], lv: 'critical', title: '', text: '' }, { r: ['ap-east-2'], lv: 'warning', title: '', text: '', end: 5 }], gcp: [{ r: ['global'], lv: 'warning', title: '', text: '' }], azure: [{ title: 'Storage - Japan East', text: '', lv: 'warning', r: [] }] };
  const c = cities(d); assert.deepEqual(c.slice(0, 2).map(x => [x.name, x.level]), [['巴林', 'critical'], ['東京', 'warning']]);
  assert.deepEqual([c.find(x => x.name === '台北').level, c.find(x => x.name === '台北').past], ['good', 1]);
  assert.deepEqual(loose(d).map(e => e.p), ['gcp']); assert.equal(cities(d, 'azure').filter(x => x.level !== 'good').length, 1);
});
