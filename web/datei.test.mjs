// Prüft das Laden der Einstellungsdateien (dateiLesen, dateiLaden) in seite.html: node --test web/datei.test.mjs
import { readFileSync } from 'node:fs';
import test from 'node:test';
import assert from 'node:assert/strict';

const s = readFileSync(new URL('seite.html', import.meta.url), 'utf8');
const code = s.slice(s.indexOf('async function dateiLesen('), s.indexOf('}', s.indexOf('  zeichnen(k);', s.indexOf('async function dateiLaden('))) + 1);
const aufbau = antwort => {
  const feld = { value: 'alt' }, meldungen = [], k = { daten: { name: 'P' }, datei: 'alt.json' };
  const laden = new Function('fetch', '$', 'kurz', 'melden', 'kopf', 'zeichnen', code + '\nreturn dateiLaden;')(u => antwort(new URL(u, 'http://x').searchParams.get('f')), () => feld, x => x, (k, t) => meldungen.push(t), () => {}, () => {});
  return { feld, meldungen, k, laden };
};

test('Datei: die zuletzt gewählte gewinnt, auch wenn die erste später ankommt', async () => {
  const { feld, k, laden } = aufbau(async f => { await new Promise(r => setTimeout(r, f === 'a' ? 20 : 0)); return new Response('Inhalt ' + f); });
  await Promise.all([laden(k, 'a'), laden(k, 'b')]);
  assert.deepEqual([k.datei, feld.value], ['b', 'Inhalt b']);
});
test('Datei: ein Fehler kommt als Meldung, nie in das Textfeld', async () => {
  const { feld, k, laden, meldungen } = aufbau(async () => new Response('{"fehler":"weg"}', { status: 400 }));
  await laden(k, 'a');
  assert.deepEqual([k.datei, feld.value, meldungen], ['alt.json', 'alt', ['a nicht geladen: weg']]);
});
