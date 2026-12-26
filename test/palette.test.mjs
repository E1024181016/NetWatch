import test from 'node:test';
import assert from 'node:assert/strict';
import { alarming, clean, contrast, derive } from '../public/palette.js';
const S = { rgb: ['', '', '#050507', '', '', '#5ff0ff'], day: ['', '', '#edf2f5', '', '', '#00679f'], blueprint: ['', '', '#0a2a54', '', '', '#ffffff'], aurora: ['', '', '#0b0a1c', '', '', '#7df0d0'] };
test('任何顏色組合的文字都看得清楚', () => {
  const step = ['00', '55', 'aa', 'ff'], all = step.flatMap(r => step.flatMap(g => step.map(b => `#${r}${g}${b}`)));
  for (const base of Object.keys(S)) for (const glow of all) for (const bg of all) {
    const { vars: v } = derive(clean({ base, glow, bg }, S)), at = `${base} ${glow} ${bg}`;
    assert.ok(contrast(v.ink, v.plane) >= 9 && contrast(v.ink2, v.plane) >= 5.9 && contrast(v.glow, v.plane) >= 4.5 && contrast(v.on, v.glow) >= 4.5, at);
  }
});
test('海纜不使用代表障礙的紅、黃色', () => {
  assert.deepEqual(['#ff2020', '#ffcc00', '#ff8800', '#ff80c0', '#00ff88', '#4060ff', '#ff2bd6', '#cccccc'].map(alarming), [true, true, true, true, false, false, false, false]);
  assert.equal(derive(clean({ base: 'rgb', glow: '#ff3030' }, S)).globe.ok, undefined);
  assert.equal(derive(clean({ base: 'rgb', glow: '#30ff90' }, S)).globe.ok, '#30ff90');
});
test('設定不完整或不正確時採用預設值', () => {
  for (const o of [null, 5, {}, { base: 'zzz', glow: 'red', bg: 1, speed: 99, lit: 'x', light: 'q' }]) assert.deepEqual(clean(o, S), clean({ base: 'rgb' }, S));
});
