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
