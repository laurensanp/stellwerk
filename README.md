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
<a href="docs/oeffentlich.md#1-github-oauth-app-anlegen"><img alt="Anmeldung GitHub OAuth" src="https://img.shields.io/badge/Anmeldung-GitHub_OAuth-24292f?style=flat-square&logo=github&logoColor=white"></a>
<a href="docs/oeffentlich.md#zugriff-über-tailscale-funnel"><img alt="Unterwegs Tailscale Funnel" src="https://img.shields.io/badge/Unterwegs-Tailscale_Funnel-242424?style=flat-square&logo=tailscale&logoColor=white"></a>
<a href="docs/oeffentlich.md#3-statt-funnel-caddy-oder-cloudflared"><img alt="Optional Caddy" src="https://img.shields.io/badge/Optional-Caddy-1F88C0?style=flat-square&logo=caddy&logoColor=white"></a>
<a href="docs/oeffentlich.md#3-statt-funnel-caddy-oder-cloudflared"><img alt="Optional cloudflared" src="https://img.shields.io/badge/Optional-cloudflared-F38020?style=flat-square&logo=cloudflare&logoColor=white"></a>

[Installieren](#installieren-aktualisieren-einstellungen-deinstallieren) ·
[Funktionen](#was-es-kann) ·
[Projekte einbinden](#neue-projekte-einbinden) ·
[Unterwegs](docs/oeffentlich.md#zugriff-über-tailscale-funnel) ·
[Entwicklung](#entwicklung)

</div>

Eine einzige exe, erreichbar unter `http://localhost:8090`, ab Werk nur von diesem PC aus.
Ins Netz geht es nur zu deinem Kalender, falls verbunden, und zu GitHub: Updates, Issues, Nachrichten und, wenn eingerichtet, die Anmeldung.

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
| 🔑 **Geheimnisse** | API-Schlüssel, Tokens und Passwörter in Projekten und Umgebungsvariablen finden, ersetzen, löschen; zeigt nur die ersten sechs Zeichen; am PC und in der App, übers Netz nur bis 10 Minuten nach der Anmeldung, in der App auch nach Face ID, das bei jedem Öffnen der Seite von selbst fragt |
| 📜 **Log** | letzte Zeilen der neuesten `*.log` im Installordner |
| ⚙️ **Einstellungen** | `einstellungen*`, `settings*`, `config*` als json/toml/ini/cfg/yaml im Browser bearbeiten, JSON wird vor dem Speichern geprüft |
| 📁 **Ordner** | Installordner und Repo unter `~\git\<Name>` öffnen |
| ⬆️ **Update** | über den eigenen Installer des Projekts, öffnet ihn in einer Konsole; bei privaten Repos oder offline der `install.ps1` aus `~\git\<Name>` |
| 🗺️ **Diagramm** | Link zum Aufbau des Repos als Diagramm auf gitdiagram.com |
| 📱 **Handy** | eigene Ansicht mit fünf Reitern unten; Karten antippen, bearbeiten und verschieben, Planungskarte mit zwei Fingern zoomen; `/?app=1&tab=planung` zeigt die Seite ohne Reiter, für eine App-Hülle |

Die Seite aktualisiert sich jede Sekunde. CPU, RAM und beendete Prozesse kommen sekündlich direkt aus der
Windows-API; neue Prozesse, Ports, Autostart und Aufgaben aus einem Schnappschuss alle ca. 2,5 s.
Beides läuft nur, solange die Seite sichtbar offen ist.

**Suche** (`/` oder `Strg K`): filtert die offene Ansicht und springt zu jeder Seite, jedem Projekt und jeder Karte. Pfeiltasten wählen, Enter öffnet.
Am PC hat jede Ansicht ihre Adresse (`/?tab=ports`), die Zurück-Taste führt zur vorigen. In Logs sind Fehler rot und Warnungen gelb.

In der iPhone-App geht fast alles auch, wenn der PC aus ist: Planung samt Archiv, Signale und Kalender-Einstellungen. Änderungen bleiben auf dem iPhone und gehen an den PC, sobald er wieder läuft. Die Termine holt die App dann selbst aus deinen Kalendern. Projekte, Verlauf, Updates und Autostart zeigen den letzten Stand. Auf den PC warten nur Programme, Ports, Geheimnisse, Antworten auf GitHub, neue Kalender und alles, was dort etwas startet oder stoppt.

Unter Einstellungen steht, wie lange die iPhone-App noch läuft. Dort lässt sich auch einstellen, ob sie jeden Tag neu aufgespielt wird und ab welcher Uhrzeit (`"iphone": {"taeglich": true, "ab": "06:00"}`). Das übernimmt `~\git\ios\auffrischen.py` als geplante Aufgabe, sobald das iPhone im WLAN ist. Ist es aus, wird erst aufgespielt, wenn nur noch 5 Tage übrig sind.

**Einstellungen des Stellwerks** sind nach Bereichen geordnet: Termine, Allgemein, Zugang, Projekte, iPhone. Am PC stehen sie links als Liste, am Handy öffnet jeder Bereich eine eigene Seite. Unter Zugang lassen sich der Zugriff übers Netz (`oeffentlich`) und die Anmeldung am PC (`lokal_anmelden`) schalten, unter Projekte die zusätzlichen Ordner (`projekte`) und Adressen (`hosts`) eintragen, eine Zeile je Eintrag. „Datei direkt bearbeiten“ zeigt die ganze `einstellungen.json`.

## Signale

Die Startseite zeigt, was gerade zählt, und lässt es dort erledigen:

- **Woche:** fällige Karten der nächsten sieben Tage, Überfälliges bei heute, dazu der Ablauf der iPhone-App (`~\git\ios\ablauf.txt`) und die Termine aus deinem Kalender. Karten sind blau, Kalendertermine in der Farbe ihres Kalenders, Überfälliges gelb. Samstag und Sonntag sind blau getönt. Am PC blättern `‹` `›` (oder die Pfeiltasten) um je 7 Tage, bis zu drei Wochen weiter, „Heute“ springt zurück. Am PC läuft jeder Tag als Fahrplan an einer gemeinsamen Uhrzeitachse, mit Dauer, Ort und einer Marke für jetzt. Am Handy zeigt ein Balken je Tag, wann zwischen 6 und 24 Uhr etwas liegt, darunter steht der gewählte Tag als Fahrplan: was gerade läuft, wie lange es dauert und wo frei ist. Tippen oder wischen wechselt den Tag.
- **Einplanen:** Die oberste Idee auf einen Tag der Woche ziehen, am Handy am Griff oder nach langem Drücken. Danach lässt sich eine Uhrzeit setzen, muss aber nicht. Auf eine freie Lücke im Fahrplan gezogen, ist deren Beginn schon eingetragen; am PC gilt die Uhrzeit, auf deren Höhe die Idee liegt, auf 15 Minuten genau. Aus „Ideen“ rückt sie dabei nach „Geplant“. Ein Klick auf eine blaue Karte im Wochenband ändert Titel, Tag und Uhrzeit oder nimmt sie wieder herunter. Termine aus dem Kalender sind nur zu lesen.
- **Am PC:** Projekte mit Autostart, die nicht mehr laufen, ohne dass sie hier gestoppt wurden (drei Tage lang, mit den letzten Logzeilen), Programme, die nicht reagieren, und Updates.
- **Offene Ideen:** ein Stapel aus „Ideen“ und „Geplant“ ohne Tag, jeden Tag liegt eine andere oben. Der Mischknopf holt die nächste, bis alle einmal dran waren. Am Handy geht das auch, indem du die Karte nach links oder rechts wegwischst.
- **GitHub:** ungelesene Nachrichten mit dem Kommentar selbst, zum Antworten und als gelesen Markieren. Eine Antwort erscheint unter deinem Namen auf GitHub. Fremde Repos, denen du nur folgst, stehen gesammelt darunter, ebenso das neueste gelesene Gespräch, das noch offen und unbeantwortet ist.
- **Claude Code:** Tokens je Tag als Raster, gesendete und erzeugte ohne Cache. Ein Tipp auf einen Tag zeigt die Zahl. Gelesen aus den Protokollen in `~\.claude\projects`, dazu die Bots aus dem Projekt Agenten; die Summen bleiben in `tokens.json`, auch wenn Claude Code alte Protokolle löscht.
- **Bots heute:** was jeder Bot heute gekostet hat, in Tokens ohne Cache und in Dollar nach der Preisliste der API samt Cache, und ob er sparsam arbeitet: seine Tokens je Anfrage samt Cache gegen den Median der Claude-Code-Sessions auf diesem PC (bis zum 0,8-fachen „Tief“, ab dem 1,25-fachen „Hoch“, ab dem Doppelten „Sehr hoch“). Die Zahlen schreibt der Dispatcher nach `Agenten\bruecke\verbrauch.json`.
- **Ausblenden** gilt auf allen Geräten, bis es etwas Neues dazu gibt (gemerkt in `signale.json`).

**Kalender verbinden:** Einstellungen → „Kalender“, dort den iCal-Link einfügen, bis zu zehn. Die Farbe ändert ein Klick auf das Farbfeld davor. Stehen Teilnehmer im Kalender (etwa bei FamilyWall), lässt er sich auf eine Person einschränken, mit oder ohne die gemeinsamen Termine. Steht derselbe Termin in zwei Kalendern, erscheint er einmal, in beiden Farben: gleiche Person, überlappende Zeit und ein gemeinsames Wort im Titel reichen dafür. Ein Klick auf den Termin trennt ihn wieder oder legt ihn mit einem anderen zusammen, das gilt dann für alle Wiederholungen (gemerkt in `kalender-paare.json`). Ein Name vorn im Titel („Tom und Mia: Kino“, „Alle: Essen“) geht den Teilnehmern vor. Den Link gibt es bei Google als „Privatadresse im iCal-Format“, bei iCloud über „Öffentlicher Kalender“. Wer den Link kennt, kann den ganzen Kalender lesen. Er steht deshalb nur in `kalender.txt` im Installordner und wird nie angezeigt. Nur die iPhone-App bekommt ihn, kurz nach einer Anmeldung oder Face ID, damit sie die Termine auch ohne PC holen kann. Die Termine sieht jeder, der sich im Stellwerk anmelden darf. Neu geholt wird beim Öffnen von „Signale“ und dort jede Minute, geändert wird im Kalender nichts.

Den Posteingang liest die `gh`-Anmeldung des PCs (`gh auth login`, Recht `repo` oder `notifications`). Sehen kann ihn nur, wer im Stellwerk mit demselben GitHub-Konto angemeldet ist.

## Chats

Die vier Agenten aus dem Repo `agenten`, einzeln oder als Gruppe, wie im Reiter „Chats“ der iPhone-App. Unter „Verbindung“ einmal das Zugangs-Token eintragen, das `install.ps1` der Agenten am Ende zeigt. Es bleibt nur in diesem Browser. Der Reiter „Chats“ der iPhone-App zeigt dieselbe Ansicht und gibt ihr das Token aus dem Schlüsselbund; Anrufe, Einstellungen der Bots und Dateivorschau bleiben in der App. Ohne Verbindung wartet eine Nachricht und geht von selbst raus. Am PC verbindet sich die Seite mit `127.0.0.1:8765`, über die Tailscale-Adresse mit Port 8443 desselben Namens. Enter schickt, Umschalt + Enter macht eine neue Zeile. Mit „+“ gehen bis zu 4 Dateien oder Bilder mit, zusammen höchstens 10 MB. Bilder stehen in der Blase, andere Dateien lassen sich herunterladen.

`@Bruno Banani` (kurz `@Bruno`), `@Mila`, `@Ida`, `@Kai`, `@Laurens` und `@alle` sind in den Nachrichten hervorgehoben; ein Klick auf einen Bot öffnet seinen Chat. Über „⏱“ im Chat-Kopf werden Nachrichten selbstlöschend wie bei WhatsApp (24 Stunden, 7 Tage, 90 Tage): Ältere verschwinden nur aus der Ansicht, die Bots behalten alles. Die Frist gilt im Browser und in der iPhone-App.

## Programme

Die Seite „Programme“ zeigt, was auf dem PC gerade offen ist, etwa Browser und Spotify, mit Symbol, Fenstertitel, CPU und RAM.
Sie fragt alle 3 Sekunden neu. Programme ohne Fenster stehen unter „Im Hintergrund“, Windows selbst und die eigenen Projekte nicht.

| Knopf | macht |
|---|---|
| Nach vorn | holt das Fenster am PC in den Vordergrund |
| Schließen | wie das X am Fenster; das Programm darf fragen, ob es speichern soll |
| Beenden erzwingen | beendet alle Prozesse des Programms sofort. **Nicht Gespeichertes geht verloren.** Bei Teilen von Windows nicht möglich |

„Reagiert nicht“ steht da, wenn Windows das Fenster für hängend hält. Programme mit Admin-Rechten lassen sich ansehen, aber nicht steuern.
Fenster auf anderen virtuellen Desktops fehlen. Wer übers Netz angemeldet ist, sieht auch die Fenstertitel, also etwa den offenen Browser-Tab.

Der Code: `rust/stellwerk/src/programme.rs` (Liste und Befehle, `/api/programme`, `/api/programm`) und `fenster.rs` (Windows-API).

## Aufbau der Seiten

Das Menü hat feste Kategorien, jede Seite gehört in genau eine:

| Kategorie | Frage dahinter | Seiten |
|---|---|---|
| Arbeit | Woran arbeite ich, was ist passiert? | Signale, Planung, Verlauf und Logs |
| PC | Was läuft auf diesem PC? | Programme, Autostart, Ports |
| Pflege | Was muss ich auf Stand oder sicher halten? | Updates, Geheimnisse |
| Stellwerk | Wie ist das Stellwerk selbst eingestellt? | Einstellungen |

Jede Seite ist gleich gebaut: Titel, rechts ihre Tasten, darunter eine Zeile mit dem aktuellen Stand (Klick erklärt die Seite), dann die Liste.
Was nicht zu den eigenen Projekten gehört, steht in einer Klappgruppe darunter.

**Neue Seite einbauen**, alles in `web/seite.html`:

1. Knopf in der passenden Kategorie der Seitenleiste: `data-ansicht="name"` (nur Kleinbuchstaben), `data-sf` mit einem SF Symbol. Titel, Handy-Menü und die Auswahl in der iPhone-App entstehen daraus.
2. `<section class="ansicht" id="a-name">` mit `.ansicht-kopf` (Tasten in `.seiten-tasten`), `details.info` und `table.tabelle`.
3. In `ansichtLaden()` laden, mit `tabelleLeeren`, `zeile`, `klappGruppe` und `standSetzen` zeichnen.
4. Daten als eigenes Rust-Modul in `rust/stellwerk/src`, Route in `http.rs`, dort auch der Test, dass sie ohne Anmeldung 401 liefert.
5. Nichts springen lassen: `<details>` und Klappgruppen gleiten von selbst, für Umsortieren und Einblenden gibt es `umziehen` und `einblenden` (`@weich-js`).
6. Ein neues Menü oder Fenster in `popups` eintragen (`@popup-js`), dann ist immer nur eines offen.

## Neue Projekte einbinden

Ein Projekt taucht von selbst auf, wenn eins davon zutrifft:

- in `%LOCALAPPDATA%\<Name>` liegt ein `install.ps1`
- ein Autostart-Eintrag (`.lnk`, `.vbs`, `.cmd` im Startup-Ordner) zeigt in einen Ordner unter `%LOCALAPPDATA%`
- eine geplante Aufgabe zeigt nach `%ProgramFiles%` oder `%LOCALAPPDATA%` und es gibt ein passendes Repo unter `~\git`

Alles andere fügt man über das „+“ neben PROJEKTE hinzu (Fenster „Projekt hinzufügen“: Ordner wählen oder neu anlegen, optional `git init`, Baum und erste Karte in der Planung). Das schreibt den Ordner in `einstellungen.json` im Installordner des Stellwerks; dort entfernt man ihn auch wieder (Einstellungen → „Datei direkt bearbeiten“). Umgebungsvariablen gehen:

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
- **Liste:** eine Zeile pro Projekt mit der Zahl offener Karten, der Kreis vorn an jeder Karte hakt sie ab (nochmal: zurück nach „Geplant“), höchstens ein Projekt ist aufgeklappt. Darin stehen nur die Spalten mit Karten, „Fertig“ bleibt zu. Projekte ohne Karten sammelt „Ohne Karten“ am Ende. Am Handy löscht Wischen nach links eine Karte, Wischen nach rechts legt sie ins Archiv. Beides lässt sich zehn Sekunden lang zurückholen. Die Suche klappt die Treffer auf.
- **Zeitleiste:** zeigt, was wann fällig ist, gruppiert in Überfällig, Diese Woche, Nächste Woche und Später. Den Balken seitlich ziehen verschiebt den Termin. Karten ohne Termin stehen zugeklappt darunter, dort setzt „Termin setzen“ einen.
- **Fällig bis:** Eine Karte kann ein Datum haben, dazu eine Uhrzeit (beim Bearbeiten). Es steht als „bis Fr 12.12.“ auf dem Zettel, gelb ab dem Vortag, rot wenn überschritten.
- **Etiketten:** `#wort` im Titel wird ein farbiges Etikett, jedes Wort immer in derselben Farbe. Ein Klick darauf hebt alle Karten mit diesem Etikett hervor, der Rest wird blass.
  „Etiketten“ im Menü ⋯ listet alle Etiketten mit der Zahl offener Karten.
- **Verdoppeln:** `D` legt eine Kopie der gewählten Karte direkt darunter an, ohne Datum und Fertig-Vermerk.
- **Rückgängig:** Strg + Z nimmt die letzten Änderungen an der Planung zurück, Strg + Y holt sie wieder. Nach dem Löschen einer Karte bietet die Meldung oben das auch direkt an.
- **Dran seit:** Karten in „Dran“ zeigen, wie lange sie dort schon liegen („seit 3 T“), ab 7 Tagen gelb.
- **Dran** klappt rechts eine Liste aller Karten in „Dran“ über alle Projekte auf. Ein Klick holt die Karte in die Mitte.
- **Woche** zeigt, was in den letzten 7 Tagen fertig wurde, pro Projekt, und wie viel neu dazukam.
- **Archiv:** „Archivieren“ verschiebt Karten, die seit über 14 Tagen fertig sind, nach `planung-archiv.json`. Der Knopf „Archiv“ zeigt sie, „Zurückholen“ stellt eine wieder in ihre Spalte.

| Taste | macht |
|---|---|
| Pfeile, `+` `−` `0`, `A` | Karte bewegen, zoomen, 100 %, alles zeigen |
| `N` | neue Karte im Baum unter der Maus |
| `Enter`, Doppelklick | Karte bearbeiten |
| `1`–`4` | Karte in Spalte Ideen … Fertig |
| Alt + Pfeile | Karte zwischen Spalten und in der Reihenfolge verschieben |
| `D` | Karte verdoppeln |
| `T` | Teilaufgaben der Karte abhaken |
| `O` | alle Bäume neu anordnen |
| `/` | suchen, `Enter` nächster, Umschalt + `Enter` voriger Treffer |
| Strg + Z / Strg + Y | rückgängig / wiederholen (auch Strg + Umschalt + Z) |
| `Esc` | schließt eins pro Druck: Etikett-Liste, Hilfe/Woche/Archiv, Etikett-Filter |
| `?` | alle Tasten |

## Karten per Skript

So ändert ein Skript eine Karte der Planung:

```powershell
$karte = @{ id = '<karten-id>'; spalte = 3; notiz_dazu = 'Erledigt, Test grün.' } | ConvertTo-Json
$schluessel = "$(Get-Content "$env:LOCALAPPDATA/stellwerk/api-schluessel.txt" -ErrorAction SilentlyContinue)"
Invoke-RestMethod http://localhost:8090/api/karte -Method Post -Headers @{ 'X-Stellwerk' = '1'; 'X-Stellwerk-Schluessel' = $schluessel } `
  -ContentType 'application/json; charset=utf-8' -Body ([Text.Encoding]::UTF8.GetBytes($karte))
```

Felder, alle wahlweise: `id`, `projekt`, `titel`, `notiz` (ersetzt), `notiz_dazu` (hängt an), `spalte` (0 Ideen … 3 Fertig), `bis` (Fälligkeit `YYYY-MM-DD`, `null` löscht sie), `uhr` (`HH:MM`, nur zusammen mit `bis`). `wieder` (`tag`, `woche`, `monat` oder `null`). `dran_seit` setzt der Server selbst.
Ohne `id` legt der Aufruf eine neue Karte an.

Das Archiv geht genauso, alle POST mit Header `X-Stellwerk: 1`:

| Aufruf | macht |
|---|---|
| `GET /api/archiv` | `{ "karten": [...] }`, zuletzt fertig gewordene zuerst |
| `POST /api/archivieren` `{ "tage": 14 }` | archiviert Karten, die seit mehr als `tage` Tagen fertig sind (1 bis 3650, ohne Angabe 30), antwortet mit `zahl` |
| `POST /api/archivieren` `{ "id": "<karten-id>" }` | archiviert genau diese Karte, auch eine offene |
| `POST /api/archiv/zurueck` `{ "id": "<karten-id>" }` | holt die Karte zurück in ihre Spalte |

## Anmeldung am PC

Ab Werk braucht `localhost` keine Anmeldung. `"lokal_anmelden": true` in `einstellungen.json` verlangt sie auch direkt am PC.
Das erste Konto legt man unter `http://localhost:8090/anmelden` an, das geht nur von diesem PC aus.

Skripte kommen dann mit dem Header `X-Stellwerk-Schluessel` hinein: Inhalt von `api-schluessel.txt` im Installordner,
beim ersten Start zufällig angelegt, gilt nur von `127.0.0.1` ohne Proxy. Die Datei nicht weitergeben.

Für den Knopf „Mit GitHub anmelden“ braucht es eine [OAuth-App](docs/oeffentlich.md#1-github-oauth-app-anlegen). Am PC ist ihre Callback-URL
`http://localhost:8090/auth/github/zurueck`.

## Entwicklung

Rust (`cargo`), Crate `rust/stellwerk`. `rust/tiny_http` ist eine Kopie von tiny_http 0.12.0 mit Grenzen für Größe, Zeit und Verbindungen (`src/grenzen.rs`). `rust/schnappschuss` liest Prozesse, Ports und Autostart aus Windows. `web/seite.html` und `web/anmelden.html` steckt der Bau in die exe. Die Versionsangaben der exe (`rust/stellwerk/build.rs`) braucht `rc.exe` aus dem Windows SDK.

```powershell
cargo test --workspace --manifest-path rust\Cargo.toml
cargo build --release --workspace --manifest-path rust\Cargo.toml
powershell -ExecutionPolicy Bypass -File install.test.ps1   # Installer und Umzug im Wegwerf-Ordner
.\install.ps1           # installiert die gebaute exe statt der aus dem neuesten Release
.\einspielen.ps1        # kopiert in die bestehende Installation und startet das laufende Stellwerk neu
```

**Veröffentlichen:** unter Updates beim Stellwerk auf „Update“ klicken (öffnet ein PowerShell-Fenster am PC), oder von Hand:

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

> **Warnung:** Ein öffentliches Stellwerk ist volle Fernsteuerung dieses PCs. Eine Lücke in der Anmeldung reicht dafür.

Ab Werk aus. Wie es über Tailscale Funnel, Caddy oder cloudflared geht, samt OAuth-App und Umgebungsvariablen: [docs/oeffentlich.md](docs/oeffentlich.md).

## Lizenz

[MIT](LICENSE)

Schrift: [Newsreader](https://github.com/productiontype/Newsreader), unter der SIL Open Font License 1.1, liegt in `web/schrift`.
