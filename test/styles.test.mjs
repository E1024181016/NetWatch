import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
const read = f => readFileSync(new URL('../public/' + f, import.meta.url), 'utf8').replaceAll('\r\n', '\n');
test('選單裡的每種風格都有介面樣式與地球配色', () => {
  const app = read('app.js'), css = read('style.css'), globe = read('globe.js');
  const ids = [...app.match(/STYLES = \{[\s\S]*?\n\s+ink:.*/)[0].matchAll(/(\w+): \['/g)].map(m => m[1]), themes = globe.match(/const THEMES = [\s\S]*?\n(?=const C)/)[0];
  assert.equal(ids.length, 7);
  for (const id of ids) { if (id !== 'classic') assert.ok(css.includes(`:root[data-style=${id}]{`), id); assert.match(themes, new RegExp(`\\b${id}:`)); }
});
