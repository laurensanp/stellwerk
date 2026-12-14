// Prüft das Zusammenführen der Planung (dreiWege, tafelMischen in seite.html), doppelter Termine (sgZusammen) und den Tagesfahrplan (sgBahnen): node --test web/ohnepc.test.mjs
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

const zusammen = new Function(s.slice(s.indexOf('const sgOhneWer ='), s.indexOf('// @ende-doppelt-js')) + 'return sgZusammen;')();
const e = (k, titel, von, bis, mehr) => ({ k, titel, zeit: von, bis, tag: 0, wer: ['Tom'], ganz: false, ...mehr });
const paare = (liste, hand) => zusammen(liste, hand).map(g => g.map(x => x.titel).join(' + '));

test('derselbe Termin heißt im anderen Kalender anders', () => {
  assert.deepEqual(paare([e('a', 'Turnen', 19, 21), e('a', 'Arbeiten', 17, 18), e('b', 'Tom: Firma arbeiten', 17, 21.5), e('b', 'Tom: Vereinsabend Geräteturnen', 19, 20)]),
    ['Turnen + Tom: Vereinsabend Geräteturnen', 'Arbeiten + Tom: Firma arbeiten']);
});
test('verschiedene Termine bleiben getrennt', () => {
  const a = e('a', 'Sport', 17, 18);
  for (const b of [e('b', 'Mia: Sport', 17, 18, { wer: ['Mia'] }), e('b', 'Sport', 18, 19), e('b', 'Sport', 17, 18, { tag: 1 }), e('a', 'Sport', 17, 18), e('b', 'Kino', 17, 18), e('b', 'Sport', 0, 24, { ganz: true })]) assert.equal(paare([a, b]).length, 2, b.titel);
  assert.equal(paare([e('a', 'Lauf (Auto)', 17, 18), e('b', 'Kino (Auto)', 17, 18)]).length, 2);
  assert.equal(paare([a, e('b', 'Sport', 17, 18), e('b', 'Sportfest', 17, 18)]).length, 2, 'je Kalender höchstens einer');
});
test('von Hand verbunden oder getrennt geht vor', () => {
  const l = [e('a', 'Turnen', 19, 21), e('b', 'Vereinsabend', 18, 19), e('b', 'Turnen', 19, 21)];
  assert.deepEqual(paare(l), ['Turnen + Turnen', 'Vereinsabend']);
  assert.deepEqual(paare(l, [{ titel: ['Vereinsabend', 'Turnen'], zusammen: true }]), ['Turnen + Vereinsabend', 'Turnen']);
  assert.equal(paare(l, [{ titel: ['Turnen', 'Turnen'], zusammen: false }]).length, 3);
});

const bahnen = new Function(s.slice(s.indexOf('function sgBahnen('), s.indexOf('function sgBahnZeigen(')) + 'return sgBahnen;')();
const kurz = (...z) => { const l = z.map(([zeit, bis]) => ({ zeit, bis })), m = bahnen(l); return l.map(x => m.get(x)?.striche.map(b => [b.spur, b.teil])); };
test('Fahrplan: Überschneidungen laufen in eigenen Bahnen bis zu ihrem Ende', () => {
  assert.deepEqual(kurz([1, 5], [5, 9]), [undefined, undefined]);   // nacheinander: kein Nebeneinander
  assert.deepEqual(kurz([0, 10], [4, 7]), [[[0, 1]], [[0, 1], [1, .5]]]);
  assert.deepEqual(kurz([0, 10], [2, 4], [6, 8]), [[[0, 1]], [[0, 1], [1, .5]], [[0, 1], [1, .5]]]);   // frei gewordene Bahn wird wieder benutzt
  assert.deepEqual(kurz([3, 9], [3, 6], [4, 0]), [[[0, 1]], [[0, 1], [1, 1]], [[0, 1], [1, .4], [2, 0]]]);   // gleicher Beginn, und einer ohne Ende
});

const anwenden = new Function(s.slice(s.indexOf('function lkAnwenden('), s.indexOf('function lkMerken(')) + 'return lkAnwenden;')();
test('Kalender ohne PC: Farbe gilt sofort, Getrenntes ist samt Terminen weg', () => {
  const d = { an: true, kalender: [{ id: 'a', farbe: '#111111', wer: '' }, { id: 'b', farbe: '#222222', wer: '' }], termine: [{ k: 'a' }, { k: 'b' }] };
  assert.deepEqual(anwenden(d, { a: { farbe: '#333333' }, b: { weg: true } }), { an: true, kalender: [{ id: 'a', farbe: '#333333', wer: '' }], termine: [{ k: 'a' }] });
});

const { tkTage, tkSerien } = new Function(s.slice(s.indexOf('function tkTage('), s.indexOf('// @ende-tokens-js')) + 'return { tkTage, tkSerien };')();
test('Tokens: Stunden werden zu Tagen hier, Stufen nach Vierteln', () => {
  const h = (tag, std) => new Date(2026, 11, tag, std).toISOString().slice(0, 13);
  const m = tkTage({ [h(1, 0)]: 1, [h(1, 23)]: 9, [h(2, 12)]: 20, [h(3, 12)]: 30, [h(4, 12)]: 400 });
  assert.deepEqual(m, { '2026-12-01': { n: 10, s: 1 }, '2026-12-02': { n: 20, s: 2 }, '2026-12-03': { n: 30, s: 3 }, '2026-12-04': { n: 400, s: 4 } });
  assert.deepEqual([tkSerien(m, '2026-12-04'), tkSerien(m, '2026-12-05'), tkSerien(m, '2026-12-06')], [{ jetzt: 4, laengste: 4 }, { jetzt: 4, laengste: 4 }, { jetzt: 0, laengste: 4 }]);
});

const lagerMit = daten => {   // der echte Code mit einem Lager im Speicher, ohne PC
  const l = new Map(Object.entries(daten).map(([k, w]) => [k, JSON.stringify(w)]));
  const lager = { lesen: k => JSON.parse(l.get(k) ?? 'null'), schreiben: (k, w) => l.set(k, JSON.stringify(w)) };
  const teil = s.slice(s.indexOf('const gleich ='), s.indexOf('function melden('));
  return { lager, ...new Function('lager', 'OHNE_PC', 'MERKT', 'ohneNetz', teil + 'return { archivMerken, archivOhnePc, postMerken };')(lager, true, true, () => { throw Error(); }) };
};
test('Archiv ohne PC: rein, zurück und wieder rein, keine Karte geht verloren', () => {
  const { lager, archivMerken, archivOhnePc } = lagerMit({ planung: { basis: t(z('a'), z('b')) }, '/api/archiv': { karten: [z('x')] } });
  const steht = () => { const a = archivOhnePc(); return [ids(a.tafel), a.archiv.map(k => k.id).join('')]; };
  archivMerken(['a'], 'rein'); assert.deepEqual(steht(), ['b', 'ax']);
  assert.equal(ids(lager.lesen('planung').basis), 'ab', 'in der gemerkten Tafel bleibt sie, sonst löschte der Abgleich sie am PC');
  archivMerken(['a'], 'raus'); assert.deepEqual([steht(), lager.lesen('archiv-offen')], [['ab', 'x'], {}]);
  archivMerken(['x'], 'raus'); assert.deepEqual([steht(), lager.lesen('archiv-offen')], [['abx', ''], { x: 'raus' }]);
  archivMerken(['x'], 'rein'); assert.deepEqual(steht(), ['ab', 'x']);
});
test('Gelesenes, Ausgeblendetes und Terminpaare gelten ohne PC sofort und warten auf ihn', async () => {
  const { lager, postMerken } = lagerMit({ '/api/github': { nachrichten: [{ id: '1' }, { id: '2' }] }, '/api/kalender': { paare: [{ titel: ['a', 'b'], zusammen: true }] } });
  await postMerken('/api/github', { ids: ['1'] }); await postMerken('/api/signale', { weg: 'x' });
  assert.deepEqual((await postMerken('/api/kalender', { paare: [['b', 'a']], zusammen: false })).paare, [{ titel: ['a', 'b'], zusammen: false }]);
  assert.deepEqual([lager.lesen('/api/github').nachrichten, lager.lesen('/api/signale').weg, lager.lesen('post-offen').length], [[{ id: '2' }], ['x'], 3]);
});
