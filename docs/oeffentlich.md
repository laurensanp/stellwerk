# Stellwerk öffentlich betreiben

> **Warnung:** Ein öffentliches Stellwerk ist volle Fernsteuerung dieses PCs: Prozesse starten und stoppen,
> Einstellungen ändern. Eine Lücke in der Anmeldung reicht dafür.

`oeffentlich` ist ab Werk aus. Das Stellwerk selbst lauscht immer nur auf `127.0.0.1`, von außen geht es nur über einen
Reverse-Proxy mit TLS. Am einfachsten ist Tailscale Funnel, siehe unten. Dazu immer `"lokal_anmelden": true` setzen:
Dann verlangt das Stellwerk auch dann eine Anmeldung, wenn ein falsch eingestellter Proxy Anfragen wie lokale aussehen lässt.

Einstellungen in `einstellungen.json`:

| Feld | Bedeutung |
|---|---|
| `oeffentlich` | `true` lässt Anfragen über den Proxy zu, immer nur mit Anmeldung |
| `hosts` | erlaubte Domains, z. B. `["stellwerk.example.org"]` |
| `proxy` | IPs der vertrauten Proxys, sonst gilt `STELLWERK_PROXY_VERTRAUT` |
| `github_erlaubt` | Zahlen-IDs der GitHub-Konten, die hineindürfen; leer heißt keins |

Das Stellwerk begrenzt selbst: Body bis 1 MiB, Kopfzeilen bis 64 KiB, 30 s je Anfrage, 256 Verbindungen, davon 64 Anfragen über den Proxy.
Chunked Bodys und ein ungültiges oder doppeltes `Content-Length` weist es ab.

Pflichten des Proxys:

1. `X-Forwarded-For` und `X-Forwarded-Proto` immer selbst setzen und fremde Werte ersetzen. Ohne sie kann eine Anfrage als lokal gelten.
2. Anfragen als HTTP verstehen und neu schreiben. Kein Proxy, der rohe TCP-Verbindungen durchreicht.

`tailscale serve` erfüllt beides (geprüft mit 1.106.5), Funnel nutzt denselben Proxy. Caddy und cloudflared sind hier nicht getestet.

## Zugriff über Tailscale Funnel

Im Browser von überall, ohne App auf dem Handy und ohne eigene Domain. Die Adresse `https://<pc>.<tailnet>.ts.net` ist für
jeden im Internet erreichbar und steht in öffentlichen Zertifikatslisten. Davor steht nur die Anmeldung.

1. Am PC unter `http://localhost:8090/anmelden` das erste Konto anlegen. Bei GitHub Zwei-Faktor einschalten.
2. Eine eigene OAuth-App für die öffentliche Adresse anlegen (Abschnitt 1 unten), die für `localhost` bleibt, wie sie ist.
3. In die `.env` im Installordner:

   ```
   STELLWERK_OEFFENTLICHE_URL=https://<pc>.<tailnet>.ts.net
   STELLWERK_GITHUB_CLIENT_ID_OEFFENTLICH=<Client-ID>
   STELLWERK_GITHUB_CLIENT_SECRET_OEFFENTLICH=<Client-Secret>
   ```

4. In `einstellungen.json` ergänzen. `proxy` bleibt weg, dann zählt nur dieser PC als Proxy:

   ```json
   "oeffentlich": true, "lokal_anmelden": true, "hosts": ["<pc>.<tailnet>.ts.net"], "github_erlaubt": [<eigene GitHub-ID>]
   ```

5. Zuerst nur im eigenen Tailnet ausprobieren, dann wieder ausschalten:

   ```powershell
   tailscale serve --bg 8090
   ```

   ```powershell
   tailscale serve reset
   ```

6. Einschalten. Beim ersten Mal nennt der Befehl einen Link, der Funnel im Tailnet freigibt. Er bleibt auch nach einem Neustart des PCs an:

   ```powershell
   tailscale funnel --bg 8090
   ```

**Sofort ausschalten** (löscht alle Funnel- und Serve-Regeln dieses PCs):

```powershell
tailscale funnel reset
```

Danach zeigt `tailscale funnel status` „No serve config“. Auf Dauer zusätzlich `"oeffentlich": false` setzen. Nie `--tcp` oder
`--tls-terminated-tcp` benutzen: Dann fehlen die Kopfzeilen, und Anfragen aus dem Internet können als lokal gelten.

## 1. GitHub-OAuth-App anlegen

Eine OAuth-App kennt nur eine Callback-URL. Wer sich am PC und übers Netz mit GitHub anmelden will, braucht zwei Apps:
eine für `localhost` in `STELLWERK_GITHUB_CLIENT_ID` und eine für die öffentliche Adresse in `STELLWERK_GITHUB_CLIENT_ID_OEFFENTLICH`.

Auf GitHub unter Settings → Developer settings → OAuth Apps eine neue App anlegen:

- Homepage URL: `https://<domain>`
- Authorization callback URL: `https://<domain>/auth/github/zurueck`

Die App fordert den Scope `user:email` an. Client-ID und ein Client-Secret notieren.

## 2. Umgebungsvariablen

Die Vorlage liegt in [.env.example](../.env.example). Die echte `.env` liegt im Installordner und gehört nicht ins Repo.

| Variable | Bedeutung |
|---|---|
| `STELLWERK_PORT` | Port des Stellwerks (`8090`) |
| `STELLWERK_PROXY_VERTRAUT` | IP des Proxys; nur deren `X-Forwarded-*`-Header werden angenommen |
| `STELLWERK_OEFFENTLICHE_URL` | öffentliche Adresse, z. B. `https://<domain>` |
| `STELLWERK_GITHUB_CLIENT_ID` | Client-ID der OAuth-App |
| `STELLWERK_GITHUB_CLIENT_SECRET` | Client-Secret der OAuth-App |
| `STELLWERK_GITHUB_CLIENT_ID_OEFFENTLICH` | Client-ID der zweiten App für die öffentliche Adresse; leer: die erste gilt überall |
| `STELLWERK_GITHUB_CLIENT_SECRET_OEFFENTLICH` | Client-Secret der zweiten App |

## 3. Statt Funnel: Caddy oder cloudflared

Eine der beiden Varianten reicht.

**Caddy** (automatisches HTTPS über Let's Encrypt, Domain zeigt auf diesen PC):

- Domain in der [Caddyfile](Caddyfile) eintragen
- starten: `caddy run --config docs\Caddyfile`

**cloudflared** (benannter Tunnel, kein Port im Router nötig):

- Tunnel anlegen: `cloudflared tunnel create <name>`
- DNS-Eintrag setzen: `cloudflared tunnel route dns <name> <domain>`
- Tunnel starten: `cloudflared tunnel run <name>`

Die Konfiguration des Tunnels muss die Domain auf `http://127.0.0.1:8090` zeigen lassen.

Erst wenn die Pflichten oben erfüllt und geprüft sind: Proxy starten und `oeffentlich` einschalten.
