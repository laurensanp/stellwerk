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

const { tkTage, tkSerien, tkBots } = new Function(s.slice(s.indexOf('function tkTage('), s.indexOf('// @ende-tokens-js')) + 'return { tkTage, tkSerien, tkBots };')();
test('Tokens: Stunden werden zu Tagen hier, Stufen nach Vierteln', () => {
  const h = (tag, std) => new Date(2026, 11, tag, std).toISOString().slice(0, 13);
  const m = tkTage({ [h(1, 0)]: 1, [h(1, 23)]: 9, [h(2, 12)]: 20, [h(3, 12)]: 30, [h(4, 12)]: 400 });
  assert.deepEqual(m, { '2026-12-01': { n: 10, s: 1 }, '2026-12-02': { n: 20, s: 2 }, '2026-12-03': { n: 30, s: 3 }, '2026-12-04': { n: 400, s: 4 } });
  assert.deepEqual([tkSerien(m, '2026-12-04'), tkSerien(m, '2026-12-05'), tkSerien(m, '2026-12-06')], [{ jetzt: 4, laengste: 4 }, { jetzt: 4, laengste: 4 }, { jetzt: 0, laengste: 4 }]);
});

test('Tokens: Serien mit Lücke, über Monatsende und Zeitumstellung', () => {
  const tage = {}; for (const t of ['2026-10-23', '2026-10-24', '2026-10-25', '2026-10-26', '2026-10-28', '2026-10-31', '2026-11-01']) tage[t] = {};
  assert.deepEqual([tkSerien(tage, '2026-11-01'), tkSerien(tage, '2026-10-29'), tkSerien({}, '2026-11-01')], [{ jetzt: 2, laengste: 4 }, { jetzt: 1, laengste: 4 }, { jetzt: 0, laengste: 0 }]);
});

test('Bots: heute, je Anfrage gegen eine normale Session', () => {
  const h = std => new Date(2026, 11, 22, std).toISOString().slice(0, 13), bot = (name, ...z) => ({ name, stunden: { [h(0)]: z, [h(-1)]: [99, 99, 99, 1] } });
  const z = tkBots({ a: { name: 'A', stunden: { [h(0)]: [1, 99, 1, 1], [h(23)]: [2, 98, 2, 1] } }, b: bot('B', 1, 249, 9, 1), c: bot('C', 5, 70, 1, 1), d: bot('D', 5, 5, 0.5), x: null }, '2026-12-22', 100);
  assert.deepEqual(z.map(x => [x.name, x.tokens, x.kosten, x.urteil, x.mal]), [['Alle Bots', 14, 13.5, 'hoch', 1.3375], ['B', 1, 9, 'sehr', 2.5], ['A', 3, 3, 'normal', 1], ['C', 5, 1, 'tief', 0.75], ['D', 5, 0.5, 'offen', null]]);
  assert.deepEqual([tkBots({ c: bot('C', 5, 70, 1, 1) }, '2026-12-22')[1].urteil, tkBots(undefined, '2026-12-22')], ['offen', []]);
});

test('neu zeichnen blendet die Bots nicht wieder aus', () => {
  const gezeigt = [], zeigen = new Function('tkBotsZeigen', `let tkDaten = {}; const tkTage = () => ({}), tkEl = {};${s.slice(s.indexOf('function tkZeigen('), s.indexOf("tkRaster.addEventListener('click'"))} return tkZeigen;`)(d => gezeigt.push(d.bots));
  zeigen({ stunden: {}, bots: 'da' }); zeigen();
  assert.deepEqual(gezeigt, ['da', 'da']);
});

test('Chats: eine wachsende Antwort zeichnet nur ihre Blase, nicht den ganzen Verlauf', () => {
  const CH = { entwuerfe: {}, ersetzen: new Set(), offen: 'a' }, blase = {}; let ganz = 0;
  const empfangen = new Function('CH', 'chZeigen', 'chEl', 'chInhalt', 'chUnten', 'CSS', s.slice(s.indexOf('function chEmpfangen('), s.indexOf('// Fett, kursiv, Code und Links')) + 'return chEmpfangen;')(CH, () => ganz++, () => blase, t => t, () => {}, { escape: x => x });
  const stueck = (id, chat, text) => empfangen({ typ: 'delta', id, agent: 'b', chat, text });
  stueck('1', 'a', 'Hal'); stueck('1', 'a', 'lo');
  assert.deepEqual([ganz, blase.innerHTML], [1, 'Hallo']);
  stueck('2', 'zu', 'x'); stueck('2', 'zu', 'y');
  assert.deepEqual([ganz, blase.innerHTML, CH.entwuerfe[2].text], [2, 'Hallo', 'xy']);
});

test('Chats: eine weitere Gruppe zeigt nur ihre Bots, ohne das Feld „gruppe“ bleibt alles wie bisher', () => {
  const lade = agenten => new Function('CH', s.slice(s.indexOf('const chAgent ='), s.indexOf('const CH_LAGE')) + 'return { chGruppe, chReihe, chRolle, chTitel };')({ agenten, gruppen: { gruppe: 'Team' } });
  const neu = lade([{ id: 'a', name: 'A', gruppe: 'gruppe' }, { id: 'b', name: 'B', gruppe: 'spass' }, { id: 'c', name: 'C', gruppe: 'spass', aktiv: false }, { id: 'spass', name: 'Spaß', gruppe: 'spass', bots: ['b', 'c'] }]);
  assert.deepEqual([neu.chRolle('gruppe'), neu.chRolle('spass'), neu.chTitel('spass')], ['A', 'B', 'Spaß']);
  assert.deepEqual(['gruppe', 'spass', 'b'].map(neu.chGruppe), [true, true, false]);
  assert.deepEqual([neu.chReihe(), neu.chTitel('gruppe')], [['gruppe', 'spass', 'a', 'b'], 'Team']);
  assert.equal(lade([{ id: 'a', name: 'A' }, { id: 'b', name: 'B' }]).chRolle('gruppe'), 'A, B');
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

// dieselben Fälle wie die Tests in rust/stellwerk/src/kalender.rs: ohne PC muss die Seite dieselben Termine finden
const kz = new Function(s.slice(s.indexOf('// @kalender-js'), s.indexOf('// @ende-kalender-js')) + 'return { kzZeitpunkt, kzDatum, kzWochentag, kzDauer, kzRegel, kzTrifft, kzIso, kzTermine, kzName, kzLeute, kzCn, kzWen, kzZeigt, kzStand };')();
const utc = m => m;
const kzTage = (regel, start, von, n) => { const r = kz.kzRegel(regel), a = kz.kzZeitpunkt(start) / 1440, v = kz.kzZeitpunkt(von) / 1440, aus = []; for (let d = v; d < v + n; d++) if (kz.kzTrifft(r, a, d)) aus.push(kz.kzIso(d * 1440).slice(5, 10)); return aus; };
test('Kalender: rechnen', () => {
  for (const [d, t] of [['19700101', 0], ['20000229', 11016], ['20261213', 20800]]) {
    assert.equal(kz.kzZeitpunkt(d), t * 1440, d);
    assert.equal(kz.kzDatum(t).map((x, i) => String(x).padStart(i ? 2 : 4, '0')).join(''), d);
  }
  assert.equal(kz.kzWochentag(20800), 6, '13.12.2026 ist ein Sonntag');
  assert.deepEqual([kz.kzZeitpunkt('20260230'), kz.kzZeitpunkt('2026'), kz.kzZeitpunkt('ä0261213')], [null, null, null]);
  assert.deepEqual([kz.kzDauer('P1DT2H30M'), kz.kzDauer('PT45M'), kz.kzDauer('P2W')], [1590, 45, 20160]);
});
test('Kalender: Wiederholungen', () => {
  assert.deepEqual(kzTage('FREQ=WEEKLY;BYDAY=MO,WE', '20261102', '20261213', 7), ['12-14', '12-16']);
  assert.deepEqual(kzTage('FREQ=WEEKLY;INTERVAL=2', '20261201', '20261201', 30), ['12-01', '12-15', '12-29']);
  assert.deepEqual(kzTage('FREQ=WEEKLY;UNTIL=20261214T225959Z', '20261207', '20261201', 30), ['12-07', '12-14']);
  assert.deepEqual(kzTage('FREQ=DAILY;INTERVAL=3', '20261201', '20261201', 9), ['12-01', '12-04', '12-07']);
  assert.deepEqual(kzTage('FREQ=MONTHLY;BYDAY=2TU', '20260113', '20261201', 31), ['12-08']);
  assert.deepEqual(kzTage('FREQ=MONTHLY;BYDAY=-1FR', '20260130', '20261201', 31), ['12-25']);
  assert.deepEqual(kzTage('FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1', '20260130', '20261201', 31), ['12-31']);
  assert.deepEqual(kzTage('FREQ=MONTHLY;BYMONTHDAY=-1', '20260131', '20261201', 31), ['12-31']);
  assert.deepEqual(kzTage('FREQ=MONTHLY', '20260131', '20260201', 59), ['03-31'], 'kein 31. Februar');
  assert.deepEqual(kzTage('FREQ=YEARLY', '19991214', '20261201', 31), ['12-14']);
  assert.deepEqual(kzTage('FREQ=QUATSCH;BYDAY=ÄÖ,X;INTERVAL=0', '20261201', '20261202', 31), []);
});
test('Kalender: Termine wie am PC', () => {
  const t = 'BEGIN:VCALENDAR\r\nX-WR-CALNAME:Privat\r\n'
    + 'BEGIN:VEVENT\r\nUID:a\r\nDTSTART;TZID=Europe/Berlin:20261102T170000\r\nDTEND;TZID=Europe/Berlin:20261102T183000\r\nRRULE:FREQ=WEEKLY;BYDAY=MO,WE,TH\r\nEXDATE;TZID=Europe/Berlin:20261217T170000\r\nSUMMARY:Bad\r\n minton\\, Halle 2\r\nBEGIN:VALARM\r\nSUMMARY:Alarm\r\nDURATION:P9D\r\nEND:VALARM\r\nEND:VEVENT\r\n'
    + 'BEGIN:VEVENT\r\nUID:a\r\nRECURRENCE-ID;TZID=Europe/Berlin:20261216T170000\r\nDTSTART;TZID=Europe/Berlin:20261216T190000\r\nDTEND;TZID=Europe/Berlin:20261216T200000\r\nLOCATION:Halle 2\\, Nord\r\nSUMMARY:Später\r\nEND:VEVENT\r\n'
    + 'BEGIN:VEVENT\r\nUID:b\r\nDTSTART;VALUE=DATE:20261210\r\nDTEND;VALUE=DATE:20261216\r\nSUMMARY:Urlaub\r\nEND:VEVENT\r\n'
    + 'BEGIN:VEVENT\r\nUID:c\r\nDTSTART:20261215T080000Z\r\nDURATION:PT1H\r\nEND:VEVENT\r\n'
    + 'BEGIN:VEVENT\r\nUID:d\r\nDTSTART:20261215T080000Z\r\nSTATUS:CANCELLED\r\nSUMMARY:Abgesagt\r\nEND:VEVENT\r\n'
    + 'BEGIN:VEVENT\r\nUID:e\r\nDTSTART:20261209T080000Z\r\nRRULE:FREQ=DAILY;COUNT=6\r\nSUMMARY:Sechsmal\r\nEND:VEVENT\r\n'
    + 'BEGIN:VEVENT\r\nUID:f\r\nDTSTART;VALUE=DATE:20270101\r\nSUMMARY:Neujahr\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n';
  const d = kz.kzTermine(t, '2026-12-13', utc);
  assert.deepEqual(d.map(e => `${e.von.slice(5, 16)} ${e.titel} ${e.zone}`), ['12-10T00:00 Urlaub ', '12-12T08:00 Sechsmal UTC', '12-13T08:00 Sechsmal UTC', '12-14T08:00 Sechsmal UTC',
    '12-14T17:00 Badminton, Halle 2 Europe/Berlin', '12-15T08:00 Ohne Titel UTC', '12-16T19:00 Später Europe/Berlin']);
  assert.deepEqual(d.map(e => e.ort).filter(Boolean), ['Halle 2, Nord']);
  assert.deepEqual([d[0].bis, d[0].ganz, d[4].bis], ['2026-12-16T00:00:00', true, '2026-12-14T18:30:00']);
  assert.equal(kz.kzName(t), 'Privat');
});
test('Kalender: nur eine Person', () => {
  const termin = (titel, wer) => `BEGIN:VEVENT\nUID:${titel}\nDTSTART;VALUE=DATE:20261214\nSUMMARY:${titel}\n${wer}END:VEVENT\n`;
  const t = [termin('Meins', 'ORGANIZER;CN=Mia:mailto:m@x\nATTENDEE;ROLE=REQ-PARTICIPANT;CN=Tom:mailto:t@x\n'), termin('Ihrs', 'ATTENDEE;CN=Mia:mailto:m@x\n'),
    termin('Beide', 'ATTENDEE;CN="Mia";X=1:mailto:m@x\nATTENDEE;CN=Tom:mailto:t@x\n'), termin('Alle', '')].join('');
  assert.deepEqual(kz.kzLeute(t), ['Mia', 'Tom']);
  assert.deepEqual([kz.kzCn('CN="Nach, Vor; Dr.";X=1'), kz.kzCn('ROLE=X')], ['Nach, Vor; Dr.', null]);
  for (const [titel, teilnehmer, soll] of [['Tom: Sport', 'Mia\n', ['Tom']], ['MIA/Tom : Kino', '', ['Mia', 'Tom']], ['Alle: Essen', 'Mia\n', []],
    ['Tomate: kaufen', 'Mia\n', ['Mia']], ['Tom anrufen', 'Mia\n', ['Mia']], ['Eltern: Kino', '', []]]) assert.deepEqual(kz.kzWen(titel, teilnehmer, ['Mia', 'Tom']), soll, titel);
  const d = kz.kzTermine(t, '2026-12-14', utc), zeigt = wer => d.filter(x => kz.kzZeigt(wer, x)).map(x => x.titel);
  assert.deepEqual([zeigt(''), zeigt('=Tom'), zeigt('+Tom'), zeigt('=To')], [['Meins', 'Ihrs', 'Beide', 'Alle'], ['Meins', 'Beide'], ['Meins', 'Beide', 'Alle'], []]);
});
test('Kalender: Flug endet in anderer Zone', () => {
  let d = kz.kzTermine('BEGIN:VEVENT\nUID:a\nDTSTART;TZID=Europe/Berlin:20261214T100000\nDTEND;TZID=America/New_York:20261214T123000\nEND:VEVENT\n', '2026-12-14', utc);
  assert.deepEqual([d[0].zone, d[0].zone_bis, d[0].bis], ['Europe/Berlin', 'America/New_York', '2026-12-14T12:30:00']);
  d = kz.kzTermine('BEGIN:VEVENT\nUID:a\nDTSTART;TZID=Asia/Tokyo:20261214T170000\nDTEND;TZID=America/Los_Angeles:20261214T100000\nEND:VEVENT\n', '2026-12-14', utc);
  assert.equal(d[0].bis, '2026-12-14T10:00:00');
});
test('Kalender: UTC in Serien', () => {
  const tage = (start, zusatz) => kz.kzTermine(`BEGIN:VEVENT\nUID:a\nDTSTART${start}\n${zusatz}\nEND:VEVENT\n`, '2026-12-14', m => m + 60).map(e => e.von.slice(8, 13));
  const [abend, nacht] = [';TZID=Europe/Berlin:20261214T170000', ';TZID=Europe/Berlin:20261214T003000'];
  assert.deepEqual(tage(abend, 'RRULE:FREQ=DAILY;UNTIL=20261215T155959Z'), ['14T17'], 'Serie eine Sekunde vor dem 15. geteilt');
  assert.deepEqual(tage(abend, 'RRULE:FREQ=DAILY;UNTIL=20261215T160000Z'), ['14T17', '15T17']);
  assert.deepEqual(tage(abend, 'RRULE:FREQ=DAILY;UNTIL=20261215'), ['14T17', '15T17']);
  assert.deepEqual(tage(nacht, 'RRULE:FREQ=DAILY;UNTIL=20261215T233000Z'), ['14T00', '15T00', '16T00']);
  assert.equal(tage(nacht, 'RRULE:FREQ=DAILY;UNTIL=99991231T235959Z').length, 8);
  assert.deepEqual(tage(';TZID=Europe/Berlin:19600101T003000', 'RRULE:FREQ=DAILY;UNTIL=19601231T230000Z'), []);
  assert.deepEqual(tage(nacht, 'RRULE:FREQ=DAILY;COUNT=4\nEXDATE:20261215T233000Z'), ['14T00', '15T00', '17T00']);
  assert.deepEqual(tage(nacht, 'RRULE:FREQ=DAILY;COUNT=3\nEND:VEVENT\nBEGIN:VEVENT\nUID:a\nRECURRENCE-ID:20261215T233000Z\nDTSTART;TZID=Europe/Berlin:20261216T100000'), ['14T00', '15T00', '16T10']);
  assert.deepEqual(tage(':20261214T233000Z', 'RRULE:FREQ=DAILY;COUNT=3\nEXDATE:20261215T233000Z'), ['14T23', '16T23'], 'alles in UTC bleibt, wie es ist');
});
test('Kalender ohne PC: frisch geholt, gestörte behalten ihre Termine, Farbe und Auswahl vom letzten Stand', () => {
  const ics = 'BEGIN:VCALENDAR\nX-WR-CALNAME:Privat\nBEGIN:VEVENT\nUID:a\nDTSTART;VALUE=DATE:20261214\nSUMMARY:Tom: Neu\nATTENDEE;CN=Tom:mailto:t@x\nEND:VEVENT\nBEGIN:VEVENT\nUID:b\nDTSTART;VALUE=DATE:20261214\nSUMMARY:Mia: Anders\nATTENDEE;CN=Mia:mailto:m@x\nEND:VEVENT\nEND:VCALENDAR\n';
  const alt = { kalender: [{ id: 'a', name: 'Alt', farbe: '#333333', wer: '=Tom' }, { id: 'b', name: 'Arbeit', farbe: '#444444', wer: '', leute: ['X'] }], termine: [{ k: 'a', titel: 'Weg' }, { k: 'b', titel: 'Bleibt' }], paare: [1] };
  const d = kz.kzStand([{ id: 'a', farbe: '#ffffff', wer: '', text: ics }, { id: 'b', farbe: '#ffffff', wer: '', fehler: 'Der Kalender antwortet nicht.' }], alt, '2026-12-14', utc);
  assert.deepEqual(d.termine.map(t => t.k + t.titel), ['aTom: Neu', 'bBleibt']);
  assert.deepEqual(d.kalender.map(k => [k.name, k.farbe, k.wer, k.leute.join()]), [['Privat', '#333333', '=Tom', 'Mia,Tom'], ['Arbeit', '#444444', '', 'X']]);
  assert.deepEqual([d.paare, d.fehler], [[1], 'Arbeit: Der Kalender antwortet nicht.']);
});

// planungSenden, planungHolen und tafelMerken aus der Seite gegen einen nachgestellten PC
function geraet(pc) {
  const teil = (von, bis) => s.slice(s.indexOf(von), s.indexOf(bis, s.indexOf(von)));
  const lager = { p: null, lesen: k => k === 'planung' ? structuredClone(lager.p) : null, schreiben: (k, w) => { lager.p = structuredClone(w); return true; } };
  return new Function('lager', 'post', 'fetch', `const MERKT = true, OHNE_PC = false, pMeldung = () => {}, archivNachreichen = async () => false; let planung, planBasis;
    const ohneNetz = () => { throw Object.assign(new Error('weg'), { ohneNetz: true }); };
    ${teil('const gleich =', '// Lesen: ohne PC')} ${teil('let speicherZeit', 'function planungSpeichern')} ${teil('async function planungLesen', 'async function planungAbgleichen')}
    return { senden: planungSenden, holen: planungHolen, setzen: t => { planung = t; planBasis = structuredClone(t); }, tafel: () => planung };`)(lager, pc.post, pc.fetch);
}
const pcNeu = () => {
  const pc = { tafel: { karten: [{ id: 'a', spalte: 1 }], baeume: {} }, stand: 1, weg: false, vorPost: null,
    fetch: async () => { if (pc.weg) throw new Error(); const d = structuredClone({ ...pc.tafel, stand: pc.stand }); await pc.beimLesen?.(); return { ok: true, json: async () => d }; },
    post: async (_, d) => { if (pc.weg) throw Object.assign(new Error(), { ohneNetz: true }); pc.vorPost?.(); if (d.stand !== pc.stand) throw Object.assign(new Error('veraltet'), { status: 409 }); pc.tafel = structuredClone({ karten: d.karten, baeume: d.baeume }); return { stand: ++pc.stand }; } };
  return pc;
};
test('Planung: nichts Eigenes geht beim Speichern verloren', async () => {
  let pc = pcNeu(), g = geraet(pc); g.setzen(await g.holen());
  let n = 0; pc.vorPost = () => { if (n++ < 3) { pc.tafel.karten.push({ id: 'f' + n, spalte: 0 }); pc.stand++; } };   // dreimal ist jemand schneller
  g.tafel().karten.push({ id: 'neu', spalte: 0 }); await g.senden();
  assert.deepEqual(pc.tafel.karten.map(k => k.id).sort(), ['a', 'f1', 'f2', 'f3', 'neu']);

  pc = pcNeu(); g = geraet(pc); g.setzen(await g.holen());   // Verbindung reißt mitten im Zusammenführen
  pc.vorPost = () => { pc.stand++; pc.weg = true; pc.vorPost = null; };
  g.tafel().karten.push({ id: 'neu', spalte: 0 }); await assert.rejects(g.senden()); pc.weg = false; await g.holen();
  assert.ok(pc.tafel.karten.some(k => k.id === 'neu'));

  pc = pcNeu(); g = geraet(pc); g.setzen(await g.holen());   // erledigt gespeichert, ohne Verbindung wieder geöffnet
  g.tafel().karten[0].spalte = 3; await g.senden(); pc.weg = true;
  g.tafel().karten[0].spalte = 1; await assert.rejects(g.senden()); pc.weg = false; await g.holen();
  assert.equal(pc.tafel.karten[0].spalte, 1);

  pc = pcNeu(); g = geraet(pc); g.setzen(await g.holen());   // geändert, während ein Abgleich liest
  pc.beimLesen = async () => { pc.beimLesen = null; pc.weg = true; g.tafel().karten.push({ id: 'neu', spalte: 0 }); await g.senden().catch(() => {}); pc.weg = false; };
  await g.holen(); await g.holen();
  assert.ok(pc.tafel.karten.some(k => k.id === 'neu'));
});
