<div align="center">

# Stellwerk

**Lokales Dashboard für Windows: zeigt die eigenen Projekte, startet, stoppt und plant sie.**

<img src="https://skillicons.dev/icons?i=rust,html,css,js,powershell,windows,github&theme=dark" alt="Gebaut mit Rust, HTML, CSS, JavaScript, PowerShell, Windows und GitHub">

<a href="https://github.com/laurensanp/stellwerk/releases/latest"><img alt="Neuestes Release" src="https://img.shields.io/github/v/release/laurensanp/stellwerk?style=flat-square&label=Release&color=ff6a1f"></a>
<a href="LICENSE"><img alt="Lizenz MIT" src="https://img.shields.io/github/license/laurensanp/stellwerk?style=flat-square&label=Lizenz&color=ff6a1f"></a>
<a href="https://crates.io/crates/windows"><img alt="Windows-API windows-rs" src="https://img.shields.io/badge/Windows--API-windows--rs-0078D4?style=flat-square&logo=rust&logoColor=white"></a>
<a href="https://crates.io/crates/tiny_http"><img alt="Server tiny_http" src="https://img.shields.io/badge/Server-tiny__http-b7410e?style=flat-square&logo=rust&logoColor=white"></a>
<a href="https://crates.io/crates/serde"><img alt="JSON serde" src="https://img.shields.io/badge/JSON-serde-b7410e?style=flat-square&logo=rust&logoColor=white"></a>
<a href="https://crates.io/crates/scrypt"><img alt="Passwörter scrypt" src="https://img.shields.io/badge/Passwörter-scrypt-b7410e?style=flat-square&logo=rust&logoColor=white"></a>
<a href="#1-github-oauth-app-anlegen"><img alt="Anmeldung GitHub OAuth" src="https://img.shields.io/badge/Anmeldung-GitHub_OAuth-24292f?style=flat-square&logo=github&logoColor=white"></a>
<a href="#zugriff-über-tailscale-funnel"><img alt="Unterwegs Tailscale Funnel" src="https://img.shields.io/badge/Unterwegs-Tailscale_Funnel-242424?style=flat-square&logo=tailscale&logoColor=white"></a>
<a href="#3-statt-funnel-caddy-oder-cloudflared"><img alt="Optional Caddy" src="https://img.shields.io/badge/Optional-Caddy-1F88C0?style=flat-square&logo=caddy&logoColor=white"></a>
<a href="#3-statt-funnel-caddy-oder-cloudflared"><img alt="Optional cloudflared" src="https://img.shields.io/badge/Optional-cloudflared-F38020?style=flat-square&logo=cloudflare&logoColor=white"></a>
<a href="#claude-code"><img alt="Karten an Claude Code" src="https://img.shields.io/badge/Karten_an-Claude_Code-D97757?style=flat-square&logo=claude&logoColor=white"></a>

[Installieren](#installieren-aktualisieren-einstellungen-deinstallieren) ·
[Funktionen](#was-es-kann) ·
[Projekte einbinden](#neue-projekte-einbinden) ·
[Claude Code](#claude-code) ·
[Unterwegs](#zugriff-über-tailscale-funnel) ·
[Entwicklung](#entwicklung)

</div>

Eine einzige exe, erreichbar unter `http://localhost:8090`, ab Werk nur von diesem PC aus.
Ins Netz geht es nur zu GitHub: Updates, Issues und, wenn eingerichtet, die Anmeldung.

Hat nichts mit anderen Projekten namens Stellwerk zu tun.

## Installieren, Aktualisieren, Einstellungen, Deinstallieren

In einem PowerShell-Fenster, ohne Admin-Rechte:

```powershell
irm https://raw.githubusercontent.com/laurensanp/stellwerk/main/install.ps1 | iex
```

Der erste Aufruf installiert nach `%LOCALAPPDATA%\stellwerk`, startet das Stellwerk und trägt es in den Autostart ein.
Jeder weitere zeigt ein Menü: Update, Settings, Uninstall.

**Umzug vom Leitstand** (so hieß das Projekt früher): Derselbe Befehl übernimmt Einstellungen, Planung, Verlauf und Konten.
Der alte Ordner `%LOCALAPPDATA%\leitstand` bleibt als Sicherung liegen. Klappt der Umzug nicht, läuft der Leitstand weiter.
Danach einmal neu anmelden. Eigene Skripte brauchen die neuen Header `X-Stellwerk` und `X-Stellwerk-Schluessel`.

## Was es kann

| | Pro Projekt |
|---|---|
| 🟢 **Zustand** | läuft es: Prozesse mit Laufzeit, lauschende Ports, `/api/status`, Tunnel-Adresse aus dem Log |
| 📊 **Last** | CPU und RAM; oben die Summe aller Projekte und die Last des ganzen PCs |
| ⏯️ **Steuern** | Start, Stop, Neustart |
| 🪟 **Autostart** | an und aus |
| 📜 **Log** | letzte Zeilen der neuesten `*.log` im Installordner |
| ⚙️ **Einstellungen** | `einstellungen*`, `settings*`, `config*` als json/toml/ini/cfg/yaml im Browser bearbeiten, JSON wird vor dem Speichern geprüft |
| 📁 **Ordner** | Installordner und Repo unter `~\git\<Name>` öffnen |
| ⬆️ **Update** | über den eigenen Installer des Projekts, öffnet ihn in einer Konsole |
| 📱 **Handy** | dieselbe Seite schmal, ohne seitliches Scrollen; nur die Karte der Planung lässt sich schieben |

Die Seite aktualisiert sich jede Sekunde. CPU, RAM und beendete Prozesse kommen sekündlich direkt aus der
Windows-API; neue Prozesse, Ports, Autostart und Aufgaben aus einem Schnappschuss alle ca. 2,5 s.
Beides läuft nur, solange die Seite sichtbar offen ist.

## Neue Projekte einbinden

Ein Projekt taucht von selbst auf, wenn eins davon zutrifft:

- in `%LOCALAPPDATA%\<Name>` liegt ein `install.ps1`
- ein Autostart-Eintrag (`.lnk`, `.vbs`, `.cmd` im Startup-Ordner) zeigt in einen Ordner unter `%LOCALAPPDATA%`
- eine geplante Aufgabe zeigt nach `%ProgramFiles%` oder `%LOCALAPPDATA%` und es gibt ein passendes Repo unter `~\git`

Alles andere fügt man über das „+“ neben PROJEKTE hinzu (Fenster „Projekt hinzufügen“: Ordner wählen oder neu anlegen, optional `git init`, Baum und erste Karte in der Planung). Das schreibt den Ordner in `einstellungen.json` im Installordner des Stellwerks; dort entfernt man ihn auch wieder (Stellwerk → „Datei direkt bearbeiten“). Umgebungsvariablen gehen:

```json
{ "port": 8090, "projekte": ["%USERPROFILE%\\tools\\mein-projekt", "D:\\server"] }
```

Was das Stellwerk pro Projekt findet, und woran:

| Taste/Anzeige | braucht |
|---|---|
| Läuft, Stop, CPU/RAM | Prozesse, deren Befehlszeile oder Programmpfad im Projektordner liegt |
| Start, Neustart | Autostart-Eintrag, sonst `start*.vbs/.cmd/.bat/.lnk` im Ordner, sonst eine geplante Aufgabe unter dem eigenen Konto |
| Mit Windows starten | Autostart-Eintrag oder eine Startdatei, auf die er eine Verknüpfung anlegen kann |
| Log | neueste `*.log` im Ordner oder im Datenordner (`%APPDATA%\<Name>`, wenn der Code ihn nennt) |
| Einstellungen | `einstellungen*`, `settings*`, `config*` als json/toml/ini/cfg/yaml |
| Status | `GET /api/status` auf einem Port des Projekts, JSON |
| Tunnel | `https://….trycloudflare.com` im Log, wenn ein `cloudflared` des Projekts läuft |
| Repo | `~\git\<Name>`, sonst das Repo, dessen `origin` auf denselben GitHub-Namen zeigt |
| Update | Zeile `raw.githubusercontent.com/<owner>/<repo>/main/install.ps1` im `install.ps1` |

Was fehlt, bleibt ausgegraut; der Tooltip sagt, was fehlt. Nur Prozesse des Projekts werden beendet.

**Wichtig bei Claude:** Die Claude-Desktop-App ist ein App-Paket. Was aus ihr heraus neu unter
`%LOCALAPPDATA%` oder `%APPDATA%` angelegt wird, landet unsichtbar in
`%LOCALAPPDATA%\Packages\Claude_…\LocalCache`. Explorer, Autostart und Stellwerk sehen es dann nicht.
Installer deshalb immer in einem eigenen PowerShell-Fenster ausführen, nicht aus Claude.

## Planung

Eine Karte zum Verschieben und Zoomen, darauf ein Baum pro Projekt mit vier Spalten: Ideen, Geplant, Dran, Fertig.
Gespeichert in `planung.json` im Installordner.

- Freie Fläche ziehen oder Strg + Mausrad (hoch/runter) bzw. Umschalt + Mausrad (seitlich) bewegt die Karte, das Mausrad zoomt. Strg + Ziehen wählt mehrere Bäume aus, die man dann an einer Wurzel gemeinsam verschiebt. Einen Baum zieht man an seinem Namen, Karten zieht man in andere Spalten und Bäume.
- **Fällig bis:** Eine Karte kann ein Datum haben (beim Bearbeiten). Es steht als „bis Fr 12.12.“ auf dem Zettel, gelb ab dem Vortag, rot wenn überschritten.
- **Etiketten:** `#wort` im Titel wird ein farbiges Etikett, jedes Wort immer in derselben Farbe. Ein Klick darauf hebt alle Karten mit diesem Etikett hervor, der Rest wird blass.
  Der Knopf `#` oben listet alle Etiketten mit der Zahl offener Karten.
- **Fokus:** `F` stellt den Baum unter der Maus (oder den der gewählten Karte) scharf, die anderen treten zurück. Bleibt nach dem Neuladen bestehen.
- **Verdoppeln:** `D` legt eine Kopie der gewählten Karte direkt darunter an, ohne Datum und Fertig-Vermerk.
- **Rückgängig:** Strg + Z nimmt die letzten Änderungen an der Planung zurück, Strg + Y holt sie wieder. Nach dem Löschen einer Karte bietet die Meldung oben das auch direkt an.
- **Dran seit:** Karten in „Dran“ zeigen, wie lange sie dort schon liegen („seit 3 T“), ab 7 Tagen gelb.
- **Wiederholen:** Im Bearbeiten-Formular täglich, wöchentlich oder monatlich wählen (↻ auf der Karte). Kommt die Karte nach Fertig, steht eine neue in „Geplant“: Häkchen zurückgesetzt, Fälligkeit um einen Tag, eine Woche oder einen Monat weiter.
- **Dran** klappt rechts eine Liste aller Karten in „Dran“ über alle Projekte auf. Ein Klick holt die Karte in die Mitte.
- **Woche** zeigt, was in den letzten 7 Tagen fertig wurde, pro Projekt, und wie viel neu dazukam.
- **Archiv:** „Archivieren“ verschiebt Karten, die seit über 14 Tagen fertig sind, nach `planung-archiv.json`. Der Knopf „Archiv“ zeigt sie, „Zurückholen“ stellt eine wieder nach Fertig.
- **Als Text** kopiert alle offenen Karten als Markdown, pro Projekt und Spalte, zum Einfügen in Claude Code oder eine Notiz.

| Taste | macht |
|---|---|
| Pfeile, `+` `−` `0`, `A` | Karte bewegen, zoomen, 100 %, alles zeigen |
| `N` | neue Karte im Baum unter der Maus |
| `Enter`, Doppelklick | Karte bearbeiten |
| `1`–`4` | Karte in Spalte Ideen … Fertig |
| Alt + Pfeile | Karte zwischen Spalten und in der Reihenfolge verschieben |
| `C` | Karte an Claude Code geben |
| `D` | Karte verdoppeln |
| `F` | Fokus an/aus |
| `/` | suchen, `Enter` nächster, Umschalt + `Enter` voriger Treffer |
| Strg + Z / Strg + Y | rückgängig / wiederholen (auch Strg + Umschalt + Z) |
| Strg + Umschalt + C | als Text kopieren |
| `Esc` | schließt eins pro Druck: Etikett-Liste, Hilfe/Woche/Archiv, Etikett-Filter, Fokus |
| `?` | alle Tasten |

## Claude Code

Der Claude-Knopf auf einer Karte öffnet eine PowerShell im Repo des Projekts und startet `claude` mit der Karte als Auftrag.
Claude meldet sich danach selbst zurück, an dieselbe Karte:

```powershell
$karte = @{ id = '<karten-id>'; spalte = 3; notiz_dazu = 'Claude: erledigt, Test grün.' } | ConvertTo-Json
$schluessel = "$(Get-Content "$env:LOCALAPPDATA/stellwerk/api-schluessel.txt" -ErrorAction SilentlyContinue)"
Invoke-RestMethod http://localhost:8090/api/karte -Method Post -Headers @{ 'X-Stellwerk' = '1'; 'X-Stellwerk-Schluessel' = $schluessel } `
  -ContentType 'application/json; charset=utf-8' -Body ([Text.Encoding]::UTF8.GetBytes($karte))
```

Felder, alle wahlweise: `id`, `projekt`, `titel`, `notiz` (ersetzt), `notiz_dazu` (hängt an), `spalte` (0 Ideen … 3 Fertig), `bis` (Fälligkeit `YYYY-MM-DD`, `null` löscht sie). `wieder` (`tag`, `woche`, `monat` oder `null`). `dran_seit` setzt der Server selbst.
Ohne `id` legt der Aufruf eine neue Karte an.

Das Archiv geht genauso, alle POST mit Header `X-Stellwerk: 1`:

| Aufruf | macht |
|---|---|
| `GET /api/archiv` | `{ "karten": [...] }`, zuletzt fertig gewordene zuerst |
| `POST /api/archivieren` `{ "tage": 14 }` | archiviert Karten, die seit mehr als `tage` Tagen fertig sind (1 bis 3650, ohne Angabe 30), antwortet mit `zahl` |
| `POST /api/archiv/zurueck` `{ "id": "<karten-id>" }` | holt die Karte zurück nach Fertig |

## Anmeldung am PC

Ab Werk braucht `localhost` keine Anmeldung. `"lokal_anmelden": true` in `einstellungen.json` verlangt sie auch direkt am PC.
Das erste Konto legt man unter `http://localhost:8090/anmelden` an, das geht nur von diesem PC aus.

Skripte und Claude kommen dann mit dem Header `X-Stellwerk-Schluessel` hinein: Inhalt von `api-schluessel.txt` im Installordner,
beim ersten Start zufällig angelegt, gilt nur von `127.0.0.1` ohne Proxy. Die Datei nicht weitergeben.

Für den Knopf „Mit GitHub anmelden“ braucht es eine OAuth-App, siehe unten. Am PC ist ihre Callback-URL
`http://localhost:8090/auth/github/zurueck`.

## Entwicklung

Rust (`cargo`), Crate `rust/stellwerk`. `rust/tiny_http` ist eine Kopie von tiny_http 0.12.0 mit Grenzen für Größe, Zeit und Verbindungen (`src/grenzen.rs`). `seite.html` und `anmelden.html` steckt der Bau in die exe.

```powershell
cargo test --workspace --manifest-path rust\Cargo.toml
cargo build --release --workspace --manifest-path rust\Cargo.toml
powershell -ExecutionPolicy Bypass -File install.test.ps1   # Installer und Umzug im Wegwerf-Ordner
.\install.ps1           # installiert die gebaute exe statt der aus dem neuesten Release
.\einspielen.ps1        # kopiert in die bestehende Installation und startet das laufende Stellwerk neu
```

**Veröffentlichen:** unter Updates beim Stellwerk auf „Update“ klicken, oder von Hand:

```powershell
.\ausliefern.ps1
```

Das gleicht mit GitHub ab, testet, baut, pusht `main`, legt ein Release mit `stellwerk.exe` an und spielt den Stand hier ein.
Alles muss committet sein, sonst bricht es ab. Steht in `install.ps1` und `rust/stellwerk/Cargo.toml` schon eine neuere
Version, gilt die, sonst zählt die letzte Stelle hoch. Der Knopf macht das nur, wenn das Repo des Stellwerks auf dem PC liegt;
bei allen anderen öffnet er den Installer. Er braucht `cargo`, `git` und ein angemeldetes `gh`.

`einspielen.ps1` geht auch aus Claude heraus: Das laufende Stellwerk startet seinen Nachfolger selbst, so läuft der nicht im App-Paket.
Solange unter `%LOCALAPPDATA%\Packages\Claude_*\LocalCache\Local\stellwerk` eine alte Kopie liegt, bricht es ab.

Abgeschaltete Autostart-Einträge liegen in `autostart-aus\` im Installordner. Beim Deinstallieren wandern sie zurück in den Autostart.

## Öffentlich betreiben

> **Warnung:** Ein öffentliches Stellwerk ist volle Fernsteuerung dieses PCs: Prozesse starten und stoppen,
> Claude starten, Einstellungen ändern. Eine Lücke in der Anmeldung reicht dafür.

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

### Zugriff über Tailscale Funnel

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

### 1. GitHub-OAuth-App anlegen

Eine OAuth-App kennt nur eine Callback-URL. Wer sich am PC und übers Netz mit GitHub anmelden will, braucht zwei Apps:
eine für `localhost` in `STELLWERK_GITHUB_CLIENT_ID` und eine für die öffentliche Adresse in `STELLWERK_GITHUB_CLIENT_ID_OEFFENTLICH`.

Auf GitHub unter Settings → Developer settings → OAuth Apps eine neue App anlegen:

- Homepage URL: `https://<domain>`
- Authorization callback URL: `https://<domain>/auth/github/zurueck`

Die App fordert den Scope `user:email` an. Client-ID und ein Client-Secret notieren.

### 2. Umgebungsvariablen

Die Vorlage liegt in [.env.example](.env.example). Die echte `.env` liegt im Installordner und gehört nicht ins Repo.

| Variable | Bedeutung |
|---|---|
| `STELLWERK_PORT` | Port des Stellwerks (`8090`) |
| `STELLWERK_PROXY_VERTRAUT` | IP des Proxys; nur deren `X-Forwarded-*`-Header werden angenommen |
| `STELLWERK_OEFFENTLICHE_URL` | öffentliche Adresse, z. B. `https://<domain>` |
| `STELLWERK_GITHUB_CLIENT_ID` | Client-ID der OAuth-App |
| `STELLWERK_GITHUB_CLIENT_SECRET` | Client-Secret der OAuth-App |
| `STELLWERK_GITHUB_CLIENT_ID_OEFFENTLICH` | Client-ID der zweiten App für die öffentliche Adresse; leer: die erste gilt überall |
| `STELLWERK_GITHUB_CLIENT_SECRET_OEFFENTLICH` | Client-Secret der zweiten App |

### 3. Statt Funnel: Caddy oder cloudflared

Eine der beiden Varianten reicht.

**Caddy** (automatisches HTTPS über Let's Encrypt, Domain zeigt auf diesen PC):

- Domain in der [Caddyfile](Caddyfile) eintragen
- starten: `caddy run --config Caddyfile`

**cloudflared** (benannter Tunnel, kein Port im Router nötig):

- Tunnel anlegen: `cloudflared tunnel create <name>`
- DNS-Eintrag setzen: `cloudflared tunnel route dns <name> <domain>`
- Tunnel starten: `cloudflared tunnel run <name>`

Die Konfiguration des Tunnels muss die Domain auf `http://127.0.0.1:8090` zeigen lassen.

Erst wenn die Pflichten oben erfüllt und geprüft sind: Proxy starten und `oeffentlich` einschalten.

## Lizenz

[MIT](LICENSE)
