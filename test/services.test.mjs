import test from 'node:test';
import assert from 'node:assert/strict';
import * as V from '../lib/services.mjs';
const ok = { err: null, total: 200 }, bad = { err: '建立連線逾時', total: null }, base = { n: 50, value: 200 };
test('服務判讀', () => {
  assert.equal(V.evaluateService([ok, ok, ok], base).state, 'ok');
  assert.equal(V.evaluateService([bad, bad, ok], base).state, 'ok');
  assert.equal(V.evaluateService([bad, bad, bad, ok], base).state, 'down');
  assert.equal(V.evaluateService([ok, bad, ok, bad, ok, bad], base).state, 'degraded');
  assert.equal(V.evaluateService(Array(5).fill({ err: null, total: 3000 }), base).state, 'degraded');
});
test('官方狀態解析', () => {
  const inc = [{ name: 'API errors', status: 'investigating' }, { name: 'old', status: 'resolved' }];
  assert.deepEqual(V.parseStatuspage({ status: { indicator: 'critical' }, incidents: inc }), { level: 'major', items: ['API errors'] });
  assert.equal(V.parseStatuspage({ status: { indicator: 'none' } }).level, 'none');
  assert.throws(() => V.parseStatuspage({}));
  const m = s => [{ id: 'messenger', name: 'Messenger Platform', services: [{ name: 'Platform Status', status: s }] }];
  assert.equal(V.parseMeta(m('No known issues'), ['messenger']).level, 'none');
  assert.deepEqual(V.parseMeta(m('High disruptions'), ['messenger']), { level: 'major', items: ['Messenger Platform（High disruptions）'] });
  assert.throws(() => V.parseMeta(m('x'), ['gone']));
  const g = [{ service_name: 'Gmail', status_impact: 'SERVICE_OUTAGE', external_desc: 'down' }, { service_name: 'Gmail', end: 'x', status_impact: 'SERVICE_OUTAGE' }];
  assert.deepEqual(V.parseGoogle(g, 'Gmail'), { level: 'major', items: ['down'] });
  assert.equal(V.parseGoogle(g, 'Google Drive').level, 'none');
});
const svc = (id, state, level) => { const probe = { state }, official = level ? { level, items: [] } : null; return { id, name: id, probe, official, ...V.combine(probe, official) }; };
test('實測與官方合併', () => {
  assert.equal(svc('a', 'down').label, '從這裡連不上');
  assert.equal(svc('a', 'down', 'major').label, '障礙，官方已通報');
  assert.equal(svc('a', 'ok', 'major').state, 'degraded');
  assert.equal(svc('a', 'ok', 'minor').state, 'partial');
  assert.equal(svc('a', 'ok', 'unknown').state, 'ok');
});
test('通知只在狀態改變時發送，自己斷網時不洗版', () => {
  const rest = ['b', 'c', 'd', 'e'].map(i => svc(i, 'ok'));
  const a = V.diffAlerts({}, [svc('fb', 'down'), ...rest]); assert.equal(a.alerts.length, 1);
  assert.equal(V.diffAlerts(a.next, [svc('fb', 'down'), ...rest]).alerts.length, 0);
  assert.equal(V.diffAlerts(a.next, [svc('fb', 'learning'), ...rest]).alerts.length, 0);
  const wobbly = V.diffAlerts(a.next, [svc('fb', 'degraded'), ...rest]); assert.equal(wobbly.alerts.length, 0, '不穩定不算恢復');
  assert.equal(V.diffAlerts(wobbly.next, [svc('fb', 'ok'), ...rest]).alerts.length, 1);
  assert.match(V.diffAlerts(a.next, [svc('fb', 'ok'), ...rest]).alerts[0].title, /已恢復/);
  assert.equal(V.diffAlerts({}, ['a', 'b', 'c', 'd'].map(i => svc(i, 'down'))).alerts.length, 0);
  assert.equal(V.diffAlerts({}, [svc('cf', 'ok', 'minor'), ...rest]).alerts.length, 0);
});
