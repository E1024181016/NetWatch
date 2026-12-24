import test from 'node:test';
import assert from 'node:assert/strict';
import * as R from '../lib/routes.mjs';
const at = (h, a) => { const x = R.locate(h, a); return x && (x.city ?? x.cc); };

test('由真實主機名稱推測城市', () => {
  for (const [h, want] of Object.entries({
    'ae-11.a03.tokyjp05.jp.bb.gin.ntt.net': '東京', 'ce-3-5-3.a01.tokyjp09.jp.ce.gin.ntt.net': '東京', 'ae-6.r24.sngpsi07.sg.bb.gin.ntt.net': '新加坡', 'ae-19.a01.chwahk03.hk.bb.gin.ntt.net': '香港',
    'Hu0-0-0-20.br03.seo03.as3491.net': '首爾', 'Vultr-Holdings.TE-0-0-0-24.br03.seo03.as3491.net': '首爾', 'BE47.br07.sin02.as3491.net': '新加坡', 'if-bundle-7-2.qcore1.hk2-hongkong.as6453.net': '香港',
    'sjo-b23-link.ip.twelve99.net': '聖荷西', 'kanc-bb2-link.ip.twelve99.net': '堪薩斯城', 'ewr-bb2-link.ip.twelve99.net': '紐約', 'ffm-b5-link.ip.twelve99.net': '法蘭克福',
    '202-39-91-105.la-r42.us.hinet.net': '洛杉磯', '202-39-84-25.r32-la.us.hinet.net': '洛杉磯', 'pa-r32.us.hinet.net': '帕羅奧圖', '220-128-6-165.sg-r42.sg.hinet.net': '新加坡', '220-128-1-153.tpdb-4511.hinet.net': 'tw',
  })) assert.equal(at(h), want, h);
  for (const h of ['211-22-33-165.hinet-ip.hinet.net', '45.32.98.222.vultrusercontent.com', 'constantcompany-ic-375791.ip.twelve99-cust.net', '63-220-199-177.static.as3491.net', null]) assert.equal(at(h), null, String(h));
  assert.equal(at(null, 4134), 'cn');
});
test('解析 ping 的中英文輸出', () => {
  assert.deepEqual(R.parsePing('\r\nPinging 8.8.8.8 with 32 bytes of data:\r\nReply from 10.0.0.1: TTL expired in transit.\r\n\r\nPing statistics for 8.8.8.8:\r\n'), { ip: '10.0.0.1', end: false });
  assert.deepEqual(R.parsePing('??? 8.8.8.8 (?? 32 ???):\r\n??? 8.8.8.8: ???=32 ??=5ms TTL=57\r\n\r\n8.8.8.8 ? Ping ????:\r\n'), { ip: '8.8.8.8', end: true });
  assert.deepEqual(R.parsePing('Ping 8.8.8.8 (x):\r\nRequest timed out.\r\n\r\nPing statistics for 8.8.8.8:\r\n    Packets: Sent = 1'), { ip: null, end: false });
});
test('路徑摘要：排除自家 ISP 與雲端業者', () => {
  const h = (org, cc, city = null) => ({ org, cc, city, at: null });
  const s = R.summarize([h('中華電信', 'tw'), h(null, null), h('中華電信', 'us', '洛杉磯'), h('Arelion', 'us', '聖荷西'), h('Arelion', 'gb', '倫敦'), h('Vultr', null)]);
  assert.deepEqual(s.sig, ['c:Arelion', 'n:us', 'n:gb']);
  assert.deepEqual(s.segments.map(x => x.org), ['中華電信', 'Arelion', 'Vultr']);
  assert.deepEqual(s.segments[0].places.map(p => p.name), ['台灣', '洛杉磯']);
});
const run = seq => { let st, ch = []; seq.forEach((s, i) => { const r = R.updateRoute(st, s, 1e12 + i * 9e5); st = r.state; if (r.change) ch.push(r.change); }); return { st, ch }; };
const A = ['c:NTT', 'n:jp'], B = ['c:PCCW', 'n:hk'];
test('改道需連續兩次確認', () => {
  assert.equal(run([A, A, A, B]).ch.length, 0);
  assert.equal(run([A, A, A, B, A, B, A]).ch.length, 0);
  const { ch } = run([A, A, A, A, B, B, B]);
  assert.equal(ch.length, 1); assert.deepEqual(ch[0].to, B); assert.deepEqual(ch[0].from, A);
  assert.equal(run([A, A, A, A, B, B, A, A]).ch.length, 2, '恢復原路由也要通報');
});
test('節點不回應或補齊不算改道', () => {
  assert.equal(run([A, A, A, ['n:jp'], ['n:jp'], [], A]).ch.length, 0);
  assert.equal(run([['n:sg'], ['n:sg'], ['n:sg'], ['n:sg', 'c:Tata'], ['n:sg', 'c:Tata']]).ch.length, 0);
});
test('反覆切換視為多重路徑，不洗版', () => {
  const { st, ch } = run([A, A, A, ...Array.from({ length: 10 }, (_, i) => i % 2 ? [A, A] : [B, B]).flat()]);
  assert.equal(ch.length, 3); assert.ok(st.multi);
});
