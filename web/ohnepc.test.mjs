// Prüft das Zusammenführen der Planung (dreiWege, tafelMischen in seite.html): node --test web/ohnepc.test.mjs
import { readFileSync } from 'node:fs';
import test from 'node:test';
import assert from 'node:assert/strict';

const s = readFileSync(new URL('seite.html', import.meta.url), 'utf8');
const mischen = new Function(s.slice(s.indexOf('const gleich ='), s.indexOf('function tafelMerken')) + 'return tafelMischen;')();
const z = (id, mehr) => ({ id, titel: id, spalte: 0, notiz: '', ...mehr });
const t = (...karten) => ({ karten, baeume: { p: { x: 0, y: 0 } } });
const ids = x => x.karten.map(k => k.id).join('');

test('beide Seiten behalten ihre Änderungen', () => {
  const b = t(z('a'), z('b'), z('c'));
  const m = mischen(b, t(z('a', { titel: 'neu' }), z('b'), z('d')), t(z('a', { notiz: 'PC' }), z('b', { spalte: 2 }), z('c'), z('e')));
  assert.equal(ids(m), 'abde');
  assert.deepEqual([m.karten[0].titel, m.karten[0].notiz, m.karten[1].spalte], ['neu', 'PC', 2]);
});
test('am PC gelöscht: weg, außer hier wurde die Karte geändert', () => {
  const b = t(z('a'), z('b'));
  assert.equal(ids(mischen(b, t(z('a'), z('b', { spalte: 1 })), t())), 'b');
});
test('zweimal abgleichen ändert nichts mehr, auch bei erledigter Wiederholung', () => {
  const b = t(z('a', { wieder: 'woche', spalte: 1 })), hier = t(z('a', { wieder: 'woche', spalte: 3 }), z('n'));
  const pc = t(z('a', { wieder: null, spalte: 3, fertig: 5 }), z('n'), z('kopie', { wieder: 'woche', spalte: 1 }));
  assert.deepEqual(mischen(b, hier, pc), pc);
});
test('fehlendes Feld und null sind gleich, Bäume werden einzeln geführt', () => {
  const m = mischen({ karten: [z('a')], baeume: { p: { x: 0, y: 0 } } }, { karten: [z('a', { bis: null })], baeume: { p: { x: 5, y: 0 } } }, { karten: [z('a', { bis: '2026-12-20' })], baeume: { p: { x: 0, y: 0 }, q: null } });
  assert.equal(m.karten[0].bis, '2026-12-20');
  assert.deepEqual(m.baeume, { p: { x: 5, y: 0 }, q: null });
});
