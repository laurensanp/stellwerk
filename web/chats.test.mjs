// Prüft den Ausgang der Chats (chIst, chOffen) und die Knöpfe einer Rückfrage (chFrage) in seite.html: node --test web/chats.test.mjs
import { readFileSync } from 'node:fs';
import test from 'node:test';
import assert from 'node:assert/strict';

const s = readFileSync(new URL('seite.html', import.meta.url), 'utf8');
const { chOffen, chFrage } = new Function(s.slice(s.indexOf('// @chats-js'), s.indexOf('// @ende-chats-js')) + 'return { chOffen, chFrage };')();
const a = (id, text, mehr) => ({ id, chat: 'mila', text, versuche: 1, bekannt: [], ...mehr });
const m = (id, text, mehr) => ({ id, chat: 'mila', von: 'ich', text, ...mehr });
const offen = (aus, verlauf) => chOffen(aus, verlauf).map(x => x.id);

test('Ausgang: bestätigt ist nur, was neu und genau so im Verlauf steht', () => {
  assert.deepEqual(offen([a('1', 'hi')], [m('x', 'hi')]), []);
  assert.deepEqual(offen([a('1', 'hi', { bekannt: ['x'] })], [m('x', 'hi')]), ['1'], 'dieselbe Nachricht von früher zählt nicht');
  assert.deepEqual(offen([a('1', 'ja'), a('2', 'ja')], [m('x', 'ja')]), ['2'], 'eine Nachricht bestätigt nur eine');
  assert.deepEqual(offen([a('1', 'hi', { versuche: 0 })], [m('x', 'hi')]), ['1'], 'nie geschickt, also auch nicht bestätigt');
  assert.deepEqual(offen([a('1', 'hi')], [m('x', 'hi', { chat: 'bruno' }), m('y', 'hi', { von: 'mila' })]), ['1']);
  assert.deepEqual(offen([a('1', 'x'.repeat(30000))], [m('x', 'x'.repeat(20000))]), [], 'der Server kürzt lange Texte');
});
test('Rückfrage: Knöpfe bis zur Antwort, „Erlauben“ bis zum Knopfdruck', () => {
  const f = k => ({ id: 'f', von: 'bruno', text: '?', knoepfe: k }), id = l => chFrage(l)?.id;
  assert.equal(id([f(['A', 'B'])]), 'f');
  assert.equal(id([f(['A', 'B']), m('1', 'etwas')]), undefined);
  assert.equal(id([f(['Erlauben', 'Ablehnen']), m('1', 'warum?')]), 'f');
  assert.equal(id([f(['Erlauben', 'Ablehnen']), m('1', 'Erlauben')]), undefined);
  assert.equal(id([f(['A']), { id: 'n', von: 'bruno', text: 'egal' }]), undefined);
  assert.equal(id([]), undefined);
});
test('Karte einer Rückfrage: Freigaben ganz, von langen Texten nur der letzte Absatz', () => {
  const { chKarte } = new Function(s.slice(s.indexOf('// @chats-js'), s.indexOf('// @ende-chats-js')) + 'return { chKarte };')();
  const befehl = 'Darf ich das?\n```\nrm x\n```\nWozu: ' + 'lang '.repeat(80), frei = { frei: true, ganz: true, titel: '' };
  assert.deepEqual(chKarte({ knoepfe: ['Erlauben', 'Ablehnen'], text: befehl }), { ...frei, mehr: 'Darf ich das?\nWozu: ' + 'lang '.repeat(80).trim(), feld: 'Befehl', wert: 'rm x' });
  assert.deepEqual(chKarte({ knoepfe: ['Erlauben', 'Ablehnen'], text: 'Darf ich nachsehen?\nhttps://x.de' }), { ...frei, mehr: 'Darf ich nachsehen?', feld: 'Adresse', wert: 'https://x.de' });
  // Was nicht ins Muster passt, steht trotzdem vollständig da
  assert.equal(chKarte({ knoepfe: ['Erlauben', 'Ablehnen'], text: 'Darf ich?\nerst das\n```\nrm x\n```\nzuletzt' }).wert.includes('erst das'), true);
  assert.deepEqual(chKarte({ knoepfe: ['A', 'B'], text: 'A oder B?' }), { frei: false, ganz: true, titel: 'A oder B?', mehr: '' });
  assert.deepEqual(chKarte({ knoepfe: ['A', 'B'], text: 'Bericht. '.repeat(40) + '\n\nWas nun?' }), { frei: false, ganz: false, titel: 'Was nun?', mehr: '' });
  const lang = 'Ein kurzer Test trennt das. '.repeat(20) + 'Klappt es nicht, setz das Passwort zurück.';
  assert.equal(chKarte({ knoepfe: ['A', 'B'], text: 'Stand.\n\n' + lang }).titel, lang, 'nie mitten im Satz abgeschnitten');
});
test('Erledigt: entschiedene Freigaben verschwinden samt Frage, alles andere bleibt', () => {
  const { chErledigt } = new Function(s.slice(s.indexOf('// @chats-js'), s.indexOf('// @ende-chats-js')) + 'return { chErledigt };')();
  const f = (id, k = ['Erlauben', 'Ablehnen'], mehr) => ({ id, chat: 'mila', von: 'bruno', text: '?', knoepfe: k, ...mehr }), weg = (...l) => [...chErledigt(l)].sort().join();
  assert.equal(weg(f('f')), '');
  assert.equal(weg(f('f'), { id: 'x', von: 'bruno', art: 'system', text: 'Erlaubt', freigabe: 'f' }), 'f,x');
  assert.equal(weg(f('f'), m('1', 'Erlauben', { antwort_auf: 'f' })), '1,f', 'die alte Antwort als Nachricht');
  assert.equal(weg(f('f'), m('1', 'warum?', { antwort_auf: 'f' }), m('2', 'Erlauben')), '');
  assert.equal(weg(f('f', ['Ja', 'Erlaubt']), m('1', 'Erlauben', { antwort_auf: 'f' })), '', 'keine Freigabe');
  assert.equal(weg(f('f'), f('g', undefined, { ersetzt: 'f' })), 'f', 'neu gestellt: nur die letzte');
});
