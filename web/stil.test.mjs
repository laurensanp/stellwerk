import { test } from 'node:test'; import assert from 'node:assert/strict'; import { readFileSync } from 'node:fs';

// Ein stehen gebliebener Rest wie „margin: 0; }“ verschluckt still die nächste Regel
test('keine losen Reste zwischen den CSS-Regeln', () => {
  const seite = readFileSync(new URL('./seite.html', import.meta.url), 'utf8');
  const css = [...seite.matchAll(/<style[^>]*>(.*?)<\/style>/gs)].map(m => m[1]).join('\n').replace(/\/\*.*?\*\//gs, '');
  let tiefe = 0, ab = 0; const lose = [];
  for (const m of css.matchAll(/[{};]/g)) {
    const davor = css.slice(ab, m.index).trim(); ab = m.index + 1;
    if (m[0] === '{') tiefe++; else if (m[0] === '}') { if (--tiefe < 0) { lose.push('} nach ' + davor.slice(-60)); tiefe = 0; } } else if (!tiefe) lose.push(davor.slice(0, 60));
  }
  assert.deepEqual(lose, []); assert.equal(tiefe, 0);
});
