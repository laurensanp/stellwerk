// Prüft, wie Chatnachrichten gezeichnet werden (chInhalt) in seite.html: node --test web/inhalt.test.mjs
import { readFileSync } from 'node:fs';
import test from 'node:test';
import assert from 'node:assert/strict';

const s = readFileSync(new URL('seite.html', import.meta.url), 'utf8').replace(/\r\n/g, '\n'), ab = s.indexOf('const chEsc ='), z = s.indexOf('function chZeilenInhalt(');
const chInhalt = new Function('CH', s.slice(ab, s.indexOf('\n}', z) + 2) + '\nreturn chInhalt;')({ agenten: [{ id: 'mila', name: 'Mila' }] });

test('Befehl im Block: ohne Backticks, sonst unverändert', () => {
  assert.equal(chInhalt('Darf ich?\n```\necho "**a**" @Mila <b>\n```\nWozu: *so*'), 'Darf ich?<pre>echo &quot;**a**&quot; @Mila &lt;b&gt;</pre>Wozu: <i>so</i>');
  assert.equal(chInhalt('```sh\na\n\nb\n```'), '<pre>a\n\nb</pre>');
  assert.equal(chInhalt('x\n```\nnoch nicht fer'), 'x<pre>noch nicht fer</pre>');
  assert.equal(chInhalt('```\na\n```\n\n```\nb\n```'), '<pre>a</pre><pre>b</pre>');
});
test('Code in der Zeile bleibt, wie er ist, der Rest wie bisher', () => {
  assert.equal(chInhalt('**nimm `a*b*c`** und `@Mila`'), '<b>nimm <code>a*b*c</code></b> und <code>@Mila</code>');
  assert.equal(chInhalt('a\n\nb ``` c <img>\n'), 'a\n\nb ``` c &lt;img&gt;\n');
  assert.match(chInhalt('hey @Mila'), /data-zu="mila"/);
});
