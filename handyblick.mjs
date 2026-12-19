// Zeigt die echte Seite (http://localhost:8090, echte Daten) so, wie die iPhone-App sie lädt, und speichert ein Bildschirmfoto.
// Gedacht für Claude und zum schnellen Nachsehen am PC: node handyblick.mjs [tab] [bild.png] [--js "code vor dem Foto"]
// Meldet außerdem alles, was links oder rechts über den Bildschirm ragt (daran lässt sich die Seite seitlich ziehen).
// shortcut: Chromium statt WebKit, ohne Notch und Federn am Rand; was nur Safari falsch macht, sieht man hier nicht.
import { spawn } from 'node:child_process';
import { readFileSync, writeFileSync, mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const args = process.argv.slice(2), jsAt = args.indexOf('--js');
const js = jsAt >= 0 ? args.splice(jsAt, 2)[1] : '';
const [tab = 'signale', bild = join(tmpdir(), 'handyblick.png')] = args;
const BASIS = 'http://localhost:8090';
const schluessel = readFileSync(join(process.env.LOCALAPPDATA, 'stellwerk', 'api-schluessel.txt'), 'utf8').trim();
const EDGE = 'C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe', PORT = 9333;
const profil = mkdtempSync(join(tmpdir(), 'handyblick-'));
const edge = spawn(EDGE, ['--headless=new', `--remote-debugging-port=${PORT}`, `--user-data-dir=${profil}`, '--no-first-run', 'about:blank'], { stdio: 'ignore' });
const warte = ms => new Promise(r => setTimeout(r, ms));

try {
  let ziel;
  for (let i = 0; i < 50 && !ziel; i++) {
    await warte(200);
    ziel = await fetch(`http://127.0.0.1:${PORT}/json/list`).then(r => r.json()).then(l => l.find(t => t.type === 'page')).catch(() => null);
  }
  if (!ziel) throw new Error('Edge startet nicht');
  const ws = new WebSocket(ziel.webSocketDebuggerUrl), offen = new Map(), ereignisse = [];
  let n = 0;
  await new Promise((r, f) => { ws.onopen = r; ws.onerror = f; });
  const cdp = (method, params = {}) => new Promise((r, f) => { const id = ++n; offen.set(id, { r, f }); ws.send(JSON.stringify({ id, method, params })); });
  ws.onmessage = ev => {
    const m = JSON.parse(ev.data);
    if (m.id) { const o = offen.get(m.id); offen.delete(m.id); m.error ? o.f(new Error(m.error.message)) : o.r(m.result); return; }
    // den Schlüssel nur an das Stellwerk selbst, nie an fremde Adressen (Schriften usw.)
    if (m.method === 'Fetch.requestPaused') {
      const kopf = Object.entries(m.params.request.headers).map(([name, value]) => ({ name, value }));
      cdp('Fetch.continueRequest', { requestId: m.params.requestId, headers: [...kopf, { name: 'X-Stellwerk-Schluessel', value: schluessel }] }).catch(() => {});
    }
    ereignisse.push(m.method);
  };
  await cdp('Fetch.enable', { patterns: [{ urlPattern: BASIS + '/*' }] });
  await cdp('Emulation.setDeviceMetricsOverride', { width: 402, height: 874, deviceScaleFactor: 2, mobile: true });
  await cdp('Emulation.setTouchEmulationEnabled', { enabled: true, maxTouchPoints: 5 });
  await cdp('Emulation.setUserAgentOverride', { userAgent: 'Mozilla/5.0 (iPhone; CPU iPhone OS 26_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Mobile/15E148' });
  await cdp('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-color-scheme', value: 'dark' }, { name: 'prefers-reduced-motion', value: 'reduce' }] });
  await cdp('Page.enable');
  await cdp('Page.navigate', { url: `${BASIS}/?tab=${encodeURIComponent(tab)}&app=1` });
  await warte(3500);
  if (js) await cdp('Runtime.evaluate', { expression: `(async () => { ${js} })()`, awaitPromise: true });
  await warte(800);
  const { result } = await cdp('Runtime.evaluate', { returnByValue: true, expression: `(() => {
    const W = innerWidth, zu = [];
    for (const e of document.querySelectorAll('body *')) {
      const b = e.getBoundingClientRect(), s = getComputedStyle(e);
      if (b.width && (b.right > W + 1 || b.left < -1) && s.visibility !== 'hidden' && !e.closest('[hidden]')) zu.push((e.id ? '#' + e.id : e.tagName.toLowerCase() + (e.classList[0] ? '.' + e.classList[0] : '')) + ' von ' + Math.round(b.left) + ' bis ' + Math.round(b.right));
    }
    return { titel: document.title, zu_breit: zu.slice(0, 12), x: window.__x };
  })()` });
  const { data } = await cdp('Page.captureScreenshot', { format: 'png' });
  writeFileSync(bild, Buffer.from(data, 'base64'));
  console.log(JSON.stringify({ bild, ...result.value }, null, 1));
  ws.close();
} finally {
  edge.kill();
  await warte(500);
  try { rmSync(profil, { recursive: true, force: true }); } catch {}
}
