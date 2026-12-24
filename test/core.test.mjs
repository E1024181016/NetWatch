import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import * as S from '../lib/sources.mjs';
import * as A from '../lib/analyze.mjs';
import * as P from '../lib/probes.mjs';
import { openDb } from '../lib/db.mjs';

const html = readFileSync(new URL('./fault.html', import.meta.url), 'utf8');
const rows = (n, rtt, lost = 0) => Array.from({ length: n }, () => ({ rtt, sent: 2, lost }));

test('解析數發部障礙表，含 rowspan 與除役', () => {
  const { updated, faults } = S.parseFaults(html);
  assert.equal(updated, '2026-12-24');
  assert.equal(faults.length, 9);
  assert.deepEqual(faults.slice(0, 3).map(f => [f.code, f.since, f.kind]), [['TDM2', '2025-10-07', 'partial'], ['TDM2', '2026-07-26', 'partial'], ['TDM2', '2026-10-06', 'cut']]);
  const by = c => faults.find(f => f.code === c);
  assert.equal(by('SJC2').eta, '2026-12-30');
  assert.equal(by('SJC2').name, '東南亞日本二號');
  assert.ok(by('APCN-2').retiring);
  assert.equal(by('TM3').mapId, 'taiwan-penghu-kinmen-matsu-no-3-tpkm3');
  assert.ok(by('TK2').domestic);
  assert.ok(!by('TPE').domestic);
});
test('格式變更時報錯，不會誤判為全部修復', () => {
  assert.throws(() => S.parseFaults('<html>維護中</html>'));
  assert.throws(() => S.parseFaults(html.replace(/\d{3}\/\d+\/\d+/g, '?')));
});
test('維修表為「無」時回傳空陣列', () => assert.deepEqual(S.parseMaintenance(readFileSync(new URL('./maintenance.html', import.meta.url), 'utf8')), []));
test('障礙新增、移除、改期', () => {
  const a = { name: 'A', since: '1', detail: 'x', etaText: '1' }, b = { ...a, name: 'B' };
  const d = S.diffFaults([a, b], [{ ...a, etaText: '2' }, { ...a, name: 'C' }]);
  assert.deepEqual([d.added[0].name, d.removed[0].name, d.changed[0].was], ['C', 'B', '1']);
});
test('依距離在路線上定位障礙', () => {
  const at = S.locateFault('距淡水沙崙約58公里處斷纜', [[[121.41, 25.18], [121.41, 27]]]);
  assert.ok(Math.abs(at[1] - 25.7) < 0.03, String(at));
  const two = [[[121.41, 25.18], [118.4, 24.4]], [[121.41, 25.18], [120.49, 26.37]]];
  assert.ok(S.locateFault('距淡水沙崙約150公里處', two, S.segmentFilter('臺馬二號海纜'))[1] > 25.8);
  assert.equal(S.locateFault('距某地約5公里處', [[[0, 0], [1, 1]]]), null);
});
test('端點判讀', () => {
  const base = { n: 100, value: 50 };
  assert.equal(A.evaluateTarget(rows(10, 52), base).state, 'ok');
  assert.equal(A.evaluateTarget(rows(10, 120), base).state, 'degraded');
  assert.equal(A.evaluateTarget(rows(10, 52, 1), base).state, 'degraded');
  assert.equal(A.evaluateTarget([...rows(3, null, 2), ...rows(7, 50)], base).state, 'down');
  assert.equal(A.evaluateTarget([...rows(1, null, 2), ...rows(9, 50)], base).state, 'ok');
  assert.equal(A.evaluateTarget(rows(10, 15), { n: 100, value: 5 }).state, 'ok');
  assert.equal(A.evaluateTarget([...rows(6, 52, 1), ...rows(4, 52)], { ...base, loss: 0.25 }).state, 'ok', '平時就會丟包的線路不告警');
  const some = [...rows(5, 52, 1), ...rows(5, 52)];
  assert.equal(A.evaluateTarget(some, { n: 0 }).state, 'learning', '無基準時不以輕微丟包告警');
  assert.equal(A.evaluateTarget(some, { ...base, loss: 0 }).state, 'degraded');
  assert.equal(A.evaluateTarget(rows(10, 52, 1), { n: 0 }).state, 'degraded');
  assert.equal(A.evaluateTarget(rows(4, 50), { n: 0 }).state, 'learning');
});
test('區域需過半端點異常', () => {
  assert.equal(A.evaluateRegion(['down', 'ok']), 'partial');
  assert.equal(A.evaluateRegion(['down', 'degraded']), 'degraded');
  assert.equal(A.evaluateRegion(['down', 'down']), 'down');
});
test('DNS 判讀', () => {
  const r = o => Array.from({ length: 5 }, () => ({ ok: 5, total: 5, ms: 10, freshMs: 50, hijack: false, failed: [], bogus: [], ...o }));
  assert.equal(A.evaluateDns(r({}), { n: 50, value: 10 }).state, 'ok');
  assert.equal(A.evaluateDns(r({ ok: 0, ms: null }), null).state, 'down');
  assert.equal(A.evaluateDns(r({ hijack: true }), null).state, 'degraded');
  assert.equal(A.evaluateDns(r({ bogus: ['a.com'] }), null).state, 'degraded');
  assert.equal(A.evaluateDns(r({ ms: 200 }), { n: 50, value: 10 }).state, 'degraded');
});
test('總體診斷能分辨本機、ISP、國際與 DNS', () => {
  const mk = (tw, jp, us, extra = {}) => A.diagnose({ regions: [{ id: 'tw', name: '台灣', domestic: true, state: tw }, { id: 'jp', name: '日本', state: jp }, { id: 'us', name: '美國', state: us }], dns: [{ name: 'x', group: 'tw', state: 'ok' }], gateway: true, ...extra });
  assert.match(mk('down', 'down', 'down', { gateway: false }).title, /區域網路/);
  assert.match(mk('down', 'down', 'down').title, /ISP/);
  assert.match(mk('ok', 'down', 'down').title, /海外連線全面中斷/);
  assert.match(mk('ok', 'degraded', 'degraded', { faults: [{ code: 'TPE', regions: ['us'] }] }).detail, /TPE/);
  assert.equal(mk('ok', 'degraded', 'ok').level, 'warning');
  assert.equal(mk('ok', 'ok', 'ok').level, 'good');
  assert.equal(mk('ok', 'partial', 'learning').level, 'learning', '尚有區域無基準時不可宣稱正常');
  assert.equal(mk('learning', 'down', 'learning').level, 'critical');
  assert.match(mk('ok', 'ok', 'ok', { dns: [{ name: 'x', group: 'tw', state: 'down' }] }).title, /DNS 全面失效/);
});
test('DNS 封包解析', () => {
  const q = P.encodeQuery(7, 'a.tw', 1, true);
  const res = Buffer.concat([q, Buffer.from([0xc0, 12, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4, 1, 2, 3, 4])]);
  res.writeUInt16BE(0x8180, 2); res.writeUInt16BE(1, 6);
  assert.deepEqual(P.decodeResponse(res), { id: 7, rcode: 'NOERROR', a: ['1.2.3.4'], truncated: false });
  assert.throws(() => P.decodeResponse(Buffer.from([0, 1])));
  assert.ok(P.isBogon('10.1.1.1') && P.isBogon('198.18.0.5') && !P.isBogon('8.8.8.8'));
});
test('tracert 解析不受語系影響', () => assert.deepEqual(P.parseTracert('xx\r\n  1    <1 ms    <1 ms    <1 ms  192.168.1.1 \r\n  2     *        *        *     ???\r\n  3    30 ms    28 ms    29 ms  1.2.3.4 \r\n'),
  [{ hop: 1, ms: 1, ip: '192.168.1.1' }, { hop: 2, ms: null, ip: null }, { hop: 3, ms: 28, ip: '1.2.3.4' }]));
test('IODA 取最後一個非空值', () => {
  const [x] = S.parseIoda({ data: [[{ datasource: 'bgp', from: 0, step: 300, values: [100, 100, 100, 70, null] }]] });
  assert.equal(x.value, 70); assert.equal(x.at, 900000); assert.equal(x.state, 'down');
});
test('資料庫基準值與歷史', () => {
  const db = openDb(':memory:');
  const t = Date.now() - 3600e3;
  for (let i = 0; i < 30; i++) db.addProbe(t + i * 1000, 'a', { rtt: i, sent: 2, lost: 0 });
  assert.deepEqual(db.probeBaseline('a'), { n: 30, value: 15, loss: 0 });
  assert.ok(db.history('a', t - 1, 60000).length >= 1);
  db.close();
});
