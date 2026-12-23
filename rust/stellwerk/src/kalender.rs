//! Termine der nächsten sieben Tage aus privaten Kalenderlinks (iCalendar, etwa von Google oder iCloud).
//! Wer einen Link kennt, liest den ganzen Kalender: er steht nur in `kalender.txt` und geht nie an die Seite oder ins Log.
//! Je Zeile ein Kalender: Link, Farbe und, wenn nur eine Person gezeigt wird, `=Name` oder `+Name` (mit den Terminen für alle).

use crate::http::Stellwerk;
use crate::planung::monatstage;
use crate::projekte::text;
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

const DATEI: &str = "kalender.txt";
/// von Hand verbundene oder getrennte Titel: `[{"titel": [a, b], "zusammen": true}]`
const PAARE: &str = "kalender-paare.json";
const TAGE: i64 = 28; // Signale blättert am PC bis zu 3 Wochen weiter
const HOECHSTENS: usize = 10;
/// der Reihe nach für neue Kalender; Blau, Gelb und Orange fehlen, so sehen eigene Karten, Überfälliges und „jetzt“ aus
const FARBEN: [&str; 6] = ["#ececee", "#7fd1a3", "#e48fb5", "#b99cf0", "#6fcbd6", "#d0b08c"];
/// lesen, ändern und schreiben der Datei gehört zusammen
static SPERRE: Mutex<()> = Mutex::new(());

struct Kalender {
    link: String,
    farbe: String,
    wer: String,
}

impl Kalender {
    /// so heißt er gegenüber der Seite, der Link lässt sich daraus nicht zurückrechnen
    fn id(&self) -> String {
        crate::anmeldung::sha(&self.link)[..12].into()
    }

    fn zeigt(&self, termin: &Value) -> bool {
        let namen = termin["wer"].as_array().map_or(&[][..], |w| w);
        match self.wer.chars().next() {
            None => true,
            Some(art) => namen.iter().any(|n| *n == self.wer[1..]) || art == '+' && namen.is_empty(),
        }
    }
}

/// Fehlt die Datei, gibt es keinen Kalender. Jeder andere Fehler bleibt einer, sonst gingen beim nächsten Schreiben Links verloren
fn lesen(l: &Stellwerk) -> Result<Vec<Kalender>, String> {
    let t = match std::fs::read_to_string(l.ordner.join(DATEI)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        t => t.map_err(|_| "kalender.txt ist nicht lesbar.")?,
    };
    let mut aus = vec![];
    for z in t.lines().filter(|z| !z.trim().is_empty()) {
        let mut teile = z.trim().splitn(3, ' ');
        let (link, farbe) = (teile.next().unwrap_or_default().into(), teile.next().filter(|f| ist_farbe(f)).map(Into::into));
        let farbe = farbe.unwrap_or_else(|| neue_farbe(&aus));
        aus.push(Kalender { link, farbe, wer: teile.next().filter(|w| ist_wer(w)).unwrap_or_default().into() });
    }
    Ok(aus)
}

fn ist_farbe(f: &str) -> bool {
    f.len() == 7 && f.starts_with('#') && f[1..].bytes().all(|b| b.is_ascii_hexdigit())
}

fn ist_wer(w: &str) -> bool {
    w.is_empty() || w.starts_with(['=', '+']) && w.len() > 1 && w.len() <= 200 && w.trim() == w && !w.chars().any(char::is_control)
}

fn neue_farbe(da: &[Kalender]) -> String {
    FARBEN.iter().find(|f| da.iter().all(|k| k.farbe != **f)).unwrap_or(&FARBEN[da.len() % FARBEN.len()]).to_string()
}

/// None: nicht lesbar
fn paare(l: &Stellwerk) -> Option<Vec<Value>> {
    match std::fs::read(l.ordner.join(PAARE)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(vec![]),
        b => serde_json::from_slice(&b.ok()?).ok(),
    }
}

/// Gleiche Titel gelten jede Woche wieder als Paar. Das Zusammenlegen selbst macht die Seite, sie kennt die Zeitzonen
fn paare_merken(l: &Stellwerk, neu: &[Value], zusammen: bool) -> Result<(), String> {
    let mut alle = paare(l).ok_or_else(|| format!("{PAARE} ist nicht lesbar."))?;
    for p in neu {
        let mut t: Vec<&str> = p.as_array().into_iter().flatten().filter_map(Value::as_str).filter(|t| !t.is_empty() && t.chars().count() <= 200).collect();
        if t.len() != 2 {
            return Err("Ein Paar braucht zwei Titel.".into());
        }
        t.sort_unstable();
        alle.retain(|a| a["titel"] != json!(t));
        alle.push(json!({"titel": t, "zusammen": zusammen}));
    }
    let alle = &alle[alle.len().saturating_sub(200)..];
    crate::pruefen::ersetzen(&l.ordner.join(PAARE), json!(alle).to_string().as_bytes()).map_err(|_| format!("{PAARE} ist nicht schreibbar."))
}

/// für `GET /api/kalender`: `{"an", "kalender": [{id, name, farbe, leute, wer, fehler?}], "termine": [{k, titel, ort, wer, von, bis, ganz, zone}], "paare", "fehler"?}`,
/// `k` ist die id des Kalenders. Zeiten stehen in der Zone des Termins, umrechnen kann der Browser (er kennt alle Zonen).
/// Jeder Kalender wird höchstens einmal je Minute neu geholt, und nur, solange jemand hinsieht.
pub fn bericht(l: &Stellwerk) -> Value {
    stand_aller(l, 60)
}

fn stand_aller(l: &Stellwerk, sekunden: u64) -> Value {
    let alle = match lesen(l) {
        Ok(a) if a.is_empty() => return json!({"an": false}),
        Ok(a) => a,
        Err(e) => return json!({"an": true, "kalender": [], "termine": [], "fehler": e}),
    };
    let heute = crate::ortszeit(SystemTime::now())[..10].to_owned();
    // gleichzeitig, sonst hält ein toter Kalender alle anderen auf
    let staende: Vec<Value> = std::thread::scope(|s| {
        let laufend: Vec<_> = alle.iter().map(|k| s.spawn(|| stand(l, k, &heute, sekunden))).collect();
        laufend.into_iter().map(|h| h.join().unwrap_or_else(|_| json!({"termine": [], "fehler": "Der Kalender ist nicht lesbar."}))).collect()
    });
    let (mut kalender, mut termine, mut fehler) = (vec![], vec![], vec![]);
    for (i, (k, d)) in alle.iter().zip(staende).enumerate() {
        let (id, name) = (k.id(), Some(text(&d, "name")).filter(|n| !n.is_empty()).map_or_else(|| format!("Kalender {}", i + 1), Into::into));
        let mut eintrag = json!({"id": id, "name": name, "farbe": k.farbe, "leute": d["leute"], "wer": k.wer});
        if let Some(e) = d["fehler"].as_str() {
            eintrag["fehler"] = json!(e);
            fehler.push(if alle.len() > 1 { format!("{name}: {e}") } else { e.into() });
        }
        kalender.push(eintrag);
        termine.extend(d["termine"].as_array().into_iter().flatten().filter(|t| k.zeigt(t)).cloned().map(|mut t| {
            t["k"] = json!(id);
            t
        }));
    }
    let mut d = json!({"an": true, "kalender": kalender, "termine": termine, "paare": paare(l).unwrap_or_default()});
    if !fehler.is_empty() {
        d["fehler"] = json!(fehler.join(" "));
    }
    d
}

/// `{"name", "leute", "termine", "fehler"?}` eines Kalenders, frisch oder von eben
fn stand(l: &Stellwerk, k: &Kalender, heute: &str, sekunden: u64) -> Value {
    let alt = l.projekte.z().kalender.get(&k.id()).cloned();
    if let Some((zeit, tag, d)) = &alt
        && tag == heute
        && zeit.elapsed() < Duration::from_secs(sekunden)
    {
        return d.clone();
    }
    let d = match holen(l, &k.link) {
        Ok(t) => json!({"name": name(&t), "leute": leute(&t), "termine": termine(&t, heute, crate::ortszeit)}),
        // kurz gestört: die Termine von eben bleiben stehen
        Err(e) => {
            let mut d = alt.map_or_else(|| json!({"termine": []}), |(_, _, d)| d);
            d["fehler"] = json!(e);
            d
        }
    };
    l.projekte.z().kalender.insert(k.id(), (Instant::now(), heute.into(), d.clone()));
    d
}

/// für `GET /api/geheim/kalender`: die Links selbst, damit die App die Kalender auch ohne PC abruft. Nur frisch angemeldet, wie die Geheimnisse
pub fn links(l: &Stellwerk) -> Result<Value, String> {
    Ok(json!({"kalender": lesen(l)?.iter().map(|k| json!({"id": k.id(), "link": k.link, "farbe": k.farbe, "wer": k.wer})).collect::<Vec<_>>()}))
}

/// für `POST /api/kalender`: `{"link": "https://…"}` verbindet einen weiteren, `{"id", "farbe": "#rrggbb"}` färbt ihn,
/// `{"id", "wer": "=Name"}` zeigt nur diese Person (`+Name` auch Termine für alle, leer alles), `{"id", "weg": true}` trennt ihn.
/// `{"paare": [[titel, titel]], "zusammen": true}` hält Termine aus zwei Kalendern für denselben, mit `false` nie
pub fn setzen(l: &Stellwerk, d: &Value) -> Result<Value, String> {
    let link = d["link"].as_str().map(|t| t.trim().replacen("webcal://", "https://", 1));
    if let Some(link) = &link {
        holen(l, link)?; // dauert, also noch ohne Sperre
    }
    let sperre = SPERRE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(p) = d["paare"].as_array() {
        paare_merken(l, p, d["zusammen"] == true)?;
        drop(sperre);
        return Ok(stand_aller(l, 600));
    }
    let mut alle = lesen(l)?;
    if let Some(link) = link {
        if alle.iter().any(|k| k.link == link) {
            return Err("Dieser Kalender ist schon verbunden.".into());
        }
        if alle.len() >= HOECHSTENS {
            return Err(format!("Mehr als {HOECHSTENS} Kalender gehen nicht."));
        }
        let farbe = neue_farbe(&alle);
        alle.push(Kalender { link, farbe, wer: String::new() });
    } else {
        let i = alle.iter().position(|k| k.id() == text(d, "id")).ok_or("Diesen Kalender gibt es nicht mehr.")?;
        match d["farbe"].as_str() {
            Some(f) if ist_farbe(f) => alle[i].farbe = f.to_lowercase(),
            Some(_) => return Err("Das ist keine Farbe.".into()),
            None if d["wer"].is_string() => match text(d, "wer") {
                w if ist_wer(w) => alle[i].wer = w.into(),
                _ => return Err("Dieser Name geht nicht.".into()),
            },
            None if d["weg"] == true => {
                let k = alle.remove(i);
                l.projekte.z().kalender.remove(&k.id());
            }
            None => return Err("farbe, wer oder weg fehlt.".into()),
        }
    }
    let datei = l.ordner.join(DATEI);
    if alle.is_empty() {
        std::fs::remove_file(datei).map_err(|_| "kalender.txt lässt sich nicht löschen.")?;
    } else {
        let t: String = alle.iter().map(|k| format!("{}\n", format!("{} {} {}", k.link, k.farbe, k.wer).trim_end())).collect();
        crate::pruefen::ersetzen(&datei, t.as_bytes()).map_err(|_| "kalender.txt ist nicht schreibbar.")?;
    }
    drop(sperre);
    Ok(stand_aller(l, 600)) // Farbe und Auswahl sollen nicht auf den Abruf warten
}

fn holen(l: &Stellwerk, link: &str) -> Result<String, String> {
    // nichts, was die curl-Konfiguration verlassen könnte
    if !link.starts_with("https://") || link.len() > 2000 || link.chars().any(|c| c.is_control() || c.is_whitespace() || "\"\\".contains(c)) {
        return Err("Das ist kein Kalenderlink. Er beginnt mit https:// oder webcal://.".into());
    }
    let t = (l.curl)(&format!("url = \"{link}\"\ngloboff\nuser-agent = \"stellwerk\"\nmax-filesize = 20000000\n")).unwrap_or_default();
    match t.rsplit_once('\n') {
        Some((t, "200")) if t.trim_start_matches('\u{feff}').starts_with("BEGIN:VCALENDAR") => Ok(t.into()),
        Some((_, "200")) => Err("Unter dem Link liegt kein Kalender. Gebraucht wird die Adresse im iCal-Format.".into()),
        Some((_, c)) if c != "000" => Err(format!("Der Kalender ist nicht abrufbar ({c}).")),
        _ => Err("Der Kalender antwortet nicht.".into()),
    }
}

/// lange Zeilen sind umbrochen, die Fortsetzung beginnt mit einem Leerzeichen
fn zeilen(t: &str) -> Vec<String> {
    t.replace("\r\n", "\n").replace("\n ", "").replace("\n\t", "").lines().map(Into::into).collect()
}

fn klartext(t: &str) -> String {
    let (mut aus, mut z) = (String::new(), t.chars());
    while let Some(c) = z.next() {
        aus.push(match c {
            '\\' => z.next().map_or('\\', |c| if "nN".contains(c) { ' ' } else { c }),
            c => c,
        });
    }
    aus.trim().chars().take(200).collect()
}

fn name(t: &str) -> String {
    zeilen(t).iter().find_map(|z| z.strip_prefix("X-WR-CALNAME:").map(klartext)).unwrap_or_default()
}

/// der Name eines Teilnehmers aus `ROLE=…;CN="Nach, Vor"`
fn cn(zusatz: &str) -> Option<String> {
    let w = zusatz.strip_prefix("CN=").or_else(|| zusatz.split_once(";CN=").map(|(_, w)| w))?;
    let w = w.strip_prefix('"').map_or_else(|| w.split(';').next(), |w| w.split('"').next())?;
    Some(klartext(w)).filter(|n| !n.is_empty())
}

/// wer in Terminen vorkommt, zur Auswahl; bei mehr als zwölf ist es kein Familienkalender, sondern ein Adressbuch
fn leute(t: &str) -> Vec<String> {
    let namen: BTreeSet<String> = zeilen(t).iter().filter_map(|z| cn(teilen(z)?.0.strip_prefix("ATTENDEE;")?)).collect();
    if namen.len() > 12 { vec![] } else { namen.into_iter().collect() }
}

/// wen ein Termin betrifft, leer heißt alle. Viele schreiben es vorn in den Titel („Tom und Mia: Kino“, „Alle: Essen“), das geht vor:
/// die Teilnehmer fehlen dann oft oder nennen nur den, der ihn eingetragen hat
fn wen(titel: &str, teilnehmer: &str, leute: &[String]) -> Vec<String> {
    let vorn = titel.split_once(':').map_or("", |(v, _)| v).to_lowercase();
    let worte: Vec<&str> = vorn.split(|c: char| !c.is_alphanumeric()).collect();
    let genannt: Vec<String> = leute.iter().filter(|n| worte.contains(&n.to_lowercase().as_str())).cloned().collect();
    if !genannt.is_empty() || ["alle", "familie", "family"].iter().any(|a| worte.contains(a)) {
        return genannt;
    }
    teilnehmer.lines().map(Into::into).collect()
}

/// Tage seit 1970 (Gregorianisch, nach Howard Hinnant)
fn tag(j: u32, m: u32, t: u32) -> i64 {
    let j = i64::from(j) - i64::from(m <= 2);
    let (m, t) = (i64::from(m), i64::from(t));
    let (ära, yoe) = (j.div_euclid(400), j.rem_euclid(400));
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + t - 1;
    ära * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

fn datum(tag: i64) -> (u32, u32, u32) {
    let z = tag + 719_468;
    let (ära, doe) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    ((yoe + ära * 400 + i64::from(m <= 2)) as u32, m as u32, (doy - (153 * mp + 2) / 5 + 1) as u32)
}

/// Montag = 0
fn wochentag(tag: i64) -> i64 {
    (tag + 3).rem_euclid(7)
}

fn iso(minuten: i64) -> String {
    let ((j, m, t), s) = (datum(minuten.div_euclid(1440)), minuten.rem_euclid(1440));
    format!("{j:04}-{m:02}-{t:02}T{:02}:{:02}:00", s / 60, s % 60)
}

/// `20261214` oder `20261214T153000Z` als Minuten seit 1970; nur Ziffern an festen Stellen, nur echte Tage
fn zeitpunkt(w: &str) -> Option<i64> {
    let zahl = |a: usize, b: usize| w.get(a..b).filter(|z| z.bytes().all(|b| b.is_ascii_digit()))?.parse::<u32>().ok();
    let (j, m, t) = (zahl(0, 4)?, zahl(4, 6)?, zahl(6, 8)?);
    if !(1..=12).contains(&m) || !(1..=monatstage(j, m)).contains(&t) {
        return None;
    }
    let uhr = if w.as_bytes().get(8) == Some(&b'T') { zahl(9, 11)? * 60 + zahl(11, 13)? } else { 0 };
    Some(tag(j, m, t) * 1440 + i64::from(uhr))
}

/// wie `zeitpunkt`, aber auf der Uhr, nach der der Termin selbst geht: steht nur er in einer Zone, wird UTC umgerechnet.
/// shortcut: mit der Zone dieses PCs (`ort`), bei Serien aus anderen Zonen stimmt UTC dann nahe Mitternacht nicht
fn zum_start(w: &str, start: &str, ort: fn(SystemTime) -> String) -> Option<i64> {
    let m = zeitpunkt(w)?;
    // „für immer“ steht auch als Jahr 9999 da, so weit rechnet `ort` nicht
    if !w.ends_with('Z') || start.ends_with('Z') || !start.contains('T') || !(0..250_000_000).contains(&m) {
        return Some(m);
    }
    zeitpunkt(&ort(SystemTime::UNIX_EPOCH + Duration::from_secs(m as u64 * 60)).replace(['-', ':'], ""))
}

/// `P1DT2H30M` in Minuten
fn dauer(w: &str) -> i64 {
    let (mut n, mut summe) = (0i64, 0i64);
    for c in w.chars() {
        match c {
            '0'..='9' => n = (n * 10 + i64::from(c as u8 - b'0')).min(1_000_000),
            _ => {
                summe += n * match c { 'W' => 10_080, 'D' => 1440, 'H' => 60, 'M' => 1, _ => 0 };
                n = 0;
            }
        }
    }
    summe
}

/// Wiederholung (RRULE). shortcut: ohne BYWEEKNO, BYYEARDAY und RDATE, bei Bedarf in `trifft` ergänzen
#[derive(Default)]
struct Regel {
    takt: String,
    alle: i64,
    anzahl: Option<usize>,
    bis: Option<i64>,
    tage: Vec<(i64, i64)>, // (der wievielte, Wochentag); 0 = jeder
    monatstage: Vec<i64>,
    monate: Vec<u32>,
    stellen: Vec<i64>,
    wochenstart: i64,
}

fn wochentag_kurz(t: &str) -> Option<i64> {
    ["MO", "TU", "WE", "TH", "FR", "SA", "SU"].iter().position(|w| *w == t).map(|i| i as i64)
}

fn regel(w: &str) -> Regel {
    fn zahlen<T: std::str::FromStr>(v: &str) -> Vec<T> {
        v.split(',').filter_map(|z| z.parse().ok()).collect()
    }
    let mut r = Regel { alle: 1, ..Default::default() };
    for (k, v) in w.split(';').filter_map(|t| t.split_once('=')) {
        match k {
            "FREQ" => r.takt = v.into(),
            "INTERVAL" => r.alle = v.parse().unwrap_or(1).max(1),
            "COUNT" => r.anzahl = v.parse().ok(),
            "UNTIL" => r.bis = zeitpunkt(v).map(|m| m.div_euclid(1440)),
            "BYDAY" => r.tage = v.split(',').filter_map(|t| {
                let (n, t) = t.split_at_checked(t.len().checked_sub(2)?)?;
                Some((if n.is_empty() { 0 } else { n.parse().ok()? }, wochentag_kurz(t)?))
            }).collect(),
            "BYMONTHDAY" => r.monatstage = zahlen(v),
            "BYMONTH" => r.monate = zahlen(v),
            "BYSETPOS" => r.stellen = zahlen(v),
            "WKST" => r.wochenstart = wochentag_kurz(v).unwrap_or(0),
            _ => {}
        }
    }
    r
}

/// Fällt die Wiederholung, die am Tag `start` beginnt, auf den Tag `d`? Ohne COUNT, das zählt der Aufrufer.
fn trifft(r: &Regel, start: i64, d: i64) -> bool {
    if d <= start || r.bis.is_some_and(|b| d > b) {
        return d == start; // der erste Termin zählt immer
    }
    let ((j0, m0, t0), (j, m, t)) = (datum(start), datum(d));
    let monat = r.monate.is_empty() || r.monate.contains(&m);
    let wochentage = |sonst: bool| if r.tage.is_empty() { sonst } else { r.tage.iter().any(|w| w.1 == wochentag(d)) };
    let im_monat = || {
        let n = i64::from(monatstage(j, m));
        let passt = |t: i64| {
            let w = wochentag(d - i64::from(d_im(d)) + t);
            let (vorn, hinten) = ((t - 1) / 7 + 1, -((n - t) / 7 + 1));
            (r.monatstage.is_empty() || r.monatstage.iter().any(|&x| x == t || x == t - n - 1))
                && (r.tage.is_empty() || r.tage.iter().any(|&(x, y)| y == w && (x == 0 || x == vorn || x == hinten)))
                && (!r.monatstage.is_empty() || !r.tage.is_empty() || t == i64::from(t0))
        };
        let alle: Vec<i64> = (1..=n).filter(|&t| passt(t)).collect();
        alle.iter().position(|&x| x == i64::from(t)).is_some_and(|i| {
            let i = i as i64;
            r.stellen.is_empty() || r.stellen.iter().any(|&s| s == i + 1 || s == i - alle.len() as i64)
        })
    };
    match r.takt.as_str() {
        "DAILY" => (d - start) % r.alle == 0 && monat && wochentage(true),
        "WEEKLY" => {
            let woche = |d: i64| (d - (wochentag(d) - r.wochenstart).rem_euclid(7)).div_euclid(7);
            (woche(d) - woche(start)) % r.alle == 0 && monat && wochentage(wochentag(d) == wochentag(start))
        }
        "MONTHLY" => (i64::from(j * 12 + m) - i64::from(j0 * 12 + m0)) % r.alle == 0 && monat && im_monat(),
        "YEARLY" => i64::from(j - j0) % r.alle == 0 && (if r.monate.is_empty() { m == m0 } else { monat }) && im_monat(),
        _ => false,
    }
}

fn d_im(d: i64) -> u32 {
    datum(d).2
}

/// Termine von heute an, sieben Tage, dazu je ein Tag Rand für andere Zeitzonen; laufende mehrtägige zählen mit
fn termine(t: &str, heute: &str, ort: fn(SystemTime) -> String) -> Vec<Value> {
    let Some(heute) = zeitpunkt(&heute.replace('-', "")).map(|m| m / 1440) else { return vec![] };
    let leute = leute(t);
    let mut alle: Vec<HashMap<String, (String, String)>> = vec![];
    let mut tiefe = 0; // ein VALARM im Termin hat eigene Felder
    for z in zeilen(t) {
        let Some((kopf, wert)) = teilen(&z) else { continue };
        match (kopf, wert) {
            ("BEGIN", "VEVENT") => {
                alle.push(HashMap::new());
                tiefe = 1;
            }
            ("BEGIN", _) if tiefe > 0 => tiefe += 1,
            ("END", _) if tiefe > 0 => tiefe -= 1,
            _ if tiefe == 1 => {
                let (k, zusatz) = kopf.split_once(';').unwrap_or((kopf, ""));
                let e = alle.last_mut().unwrap().entry(k.to_uppercase()).or_default();
                if k == "EXDATE" && !e.1.is_empty() {
                    e.1 += ",";
                    e.1 += wert;
                } else if k == "ATTENDEE" {
                    e.1 += &cn(zusatz).map(|n| n + "\n").unwrap_or_default();
                } else {
                    *e = (zusatz.into(), wert.into());
                }
            }
            _ => {}
        }
    }
    let feld = |e: &HashMap<String, (String, String)>, k: &str| e.get(k).map_or("", |w| &w.1).to_owned();
    // einzeln verschobene oder abgesagte Tage einer Serie stehen als eigener Termin da
    let ersetzt: HashSet<(String, i64)> = alle.iter()
        .filter_map(|e| Some((feld(e, "UID"), zum_start(&feld(e, "RECURRENCE-ID"), &feld(e, "DTSTART"), ort)?.div_euclid(1440)))).collect();
    let mut aus = vec![];
    for e in &alle {
        let Some(start) = zeitpunkt(&feld(e, "DTSTART")) else { continue };
        if feld(e, "STATUS") == "CANCELLED" {
            continue;
        }
        let ganz = !feld(e, "DTSTART").contains('T');
        let zone_von = |k: &str| e.get(k).map_or("", |(zusatz, wert)| {
            if wert.ends_with('Z') { "UTC" } else { zusatz.split(';').find_map(|p| p.strip_prefix("TZID=")).unwrap_or("").trim_matches('"') }
        });
        let zone = zone_von("DTSTART");
        let zone_bis = if e.contains_key("DTEND") { zone_von("DTEND") } else { zone }; // ein Flug endet in einer anderen Zone
        let lang = zeitpunkt(&feld(e, "DTEND")).map_or_else(|| dauer(&feld(e, "DURATION")), |b| b - start);
        let lang = if ganz { lang.max(1440) } else if zone == zone_bis { lang.max(0) } else { lang }; // über Zonen hinweg kann das Ende auf der Uhr vor dem Start liegen
        let (tag0, uhr) = (start.div_euclid(1440), start.rem_euclid(1440));
        let mut r = e.get("RRULE").map(|w| regel(&w.1));
        let ende = feld(e, "RRULE").split(';').find_map(|t| t.strip_prefix("UNTIL=")).filter(|u| u.contains('T')).and_then(|u| zum_start(u, &feld(e, "DTSTART"), ort));
        if let (Some(r), Some(m)) = (&mut r, ende) {
            r.bis = Some((m - uhr).div_euclid(1440)); // der letzte Tag, an dem der Termin nicht erst nach UNTIL beginnt
        }
        let aus_tage: HashSet<i64> = feld(e, "EXDATE").split(',').filter_map(|w| zum_start(w, &feld(e, "DTSTART"), ort)).map(|m| m.div_euclid(1440)).collect();
        let (von, bis) = ((heute - 1 - lang / 1440).max(tag0), heute + TAGE);
        let mut gezaehlt = r.as_ref().and_then(|r| r.anzahl).map(|_| (tag0..von).filter(|&d| trifft(r.as_ref().unwrap(), tag0, d)).count());
        for d in von..=bis {
            if !r.as_ref().map_or(d == tag0, |r| trifft(r, tag0, d)) {
                continue;
            }
            if let (Some(n), Some(max)) = (&mut gezaehlt, r.as_ref().and_then(|r| r.anzahl)) {
                *n += 1;
                if *n > max {
                    break;
                }
            }
            if aus_tage.contains(&d) || r.is_some() && ersetzt.contains(&(feld(e, "UID"), d)) {
                continue;
            }
            let titel = klartext(&feld(e, "SUMMARY"));
            let wer = wen(&titel, &feld(e, "ATTENDEE"), &leute);
            aus.push(json!({"titel": if titel.is_empty() { "Ohne Titel".into() } else { titel }, "ort": klartext(&feld(e, "LOCATION")), "wer": wer, "von": iso(d * 1440 + uhr), "bis": iso(d * 1440 + uhr + lang), "ganz": ganz, "zone": zone, "zone_bis": zone_bis}));
        }
    }
    aus.sort_by(|a, b| text(a, "von").cmp(text(b, "von")));
    aus.truncate(800); // 28 Tage voll mit Schulstunden passen hinein
    aus
}

/// `NAME;ZUSATZ="a:b":WERT` am ersten Doppelpunkt außerhalb von Anführungszeichen
fn teilen(z: &str) -> Option<(&str, &str)> {
    let mut zitat = false;
    let i = z.find(|c| {
        zitat ^= c == '"';
        c == ':' && !zitat
    })?;
    Some((&z[..i], &z[i + 1..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tage(regel_: &str, start: &str, von: &str, n: i64) -> Vec<String> {
        let (r, s, v) = (regel(regel_), zeitpunkt(start).unwrap() / 1440, zeitpunkt(von).unwrap() / 1440);
        (v..v + n).filter(|&d| trifft(&r, s, d)).map(|d| iso(d * 1440)[5..10].into()).collect()
    }

    #[test]
    fn rechnen() {
        for (d, t) in [("19700101", 0), ("20000229", 11016), ("20261213", 20800)] {
            assert_eq!(zeitpunkt(d), Some(t * 1440), "{d}");
            let (j, m, x) = datum(t);
            assert_eq!(format!("{j:04}{m:02}{x:02}"), d);
        }
        assert_eq!(wochentag(20800), 6, "13.12.2026 ist ein Sonntag");
        assert_eq!((zeitpunkt("20260230"), zeitpunkt("2026"), zeitpunkt("ä0261213")), (None, None, None));
        assert_eq!((dauer("P1DT2H30M"), dauer("PT45M"), dauer("P2W")), (1590, 45, 20160));
    }

    #[test]
    fn wiederholungen() {
        assert_eq!(tage("FREQ=WEEKLY;BYDAY=MO,WE", "20261102", "20261213", 7), ["12-14", "12-16"]);
        assert_eq!(tage("FREQ=WEEKLY;INTERVAL=2", "20261201", "20261201", 30), ["12-01", "12-15", "12-29"]);
        assert_eq!(tage("FREQ=WEEKLY;UNTIL=20261214T225959Z", "20261207", "20261201", 30), ["12-07", "12-14"]);
        assert_eq!(tage("FREQ=DAILY;INTERVAL=3", "20261201", "20261201", 9), ["12-01", "12-04", "12-07"]);
        assert_eq!(tage("FREQ=MONTHLY;BYDAY=2TU", "20260113", "20261201", 31), ["12-08"]);
        assert_eq!(tage("FREQ=MONTHLY;BYDAY=-1FR", "20260130", "20261201", 31), ["12-25"]);
        assert_eq!(tage("FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1", "20260130", "20261201", 31), ["12-31"]);
        assert_eq!(tage("FREQ=MONTHLY;BYMONTHDAY=-1", "20260131", "20261201", 31), ["12-31"]);
        assert_eq!(tage("FREQ=MONTHLY", "20260131", "20260201", 59), ["03-31"], "kein 31. Februar");
        assert_eq!(tage("FREQ=YEARLY", "19991214", "20261201", 31), ["12-14"]);
        assert!(tage("FREQ=QUATSCH;BYDAY=ÄÖ,X;INTERVAL=0", "20261201", "20261202", 31).is_empty());
    }

    #[test]
    fn kalender() {
        let t = "BEGIN:VCALENDAR\r\nX-WR-CALNAME:Privat\r\n\
            BEGIN:VEVENT\r\nUID:a\r\nDTSTART;TZID=Europe/Berlin:20261102T170000\r\nDTEND;TZID=Europe/Berlin:20261102T183000\r\nRRULE:FREQ=WEEKLY;BYDAY=MO,WE,TH\r\nEXDATE;TZID=Europe/Berlin:20261217T170000\r\nSUMMARY:Bad\r\n minton\\, Halle 2\r\nBEGIN:VALARM\r\nSUMMARY:Alarm\r\nDURATION:P9D\r\nEND:VALARM\r\nEND:VEVENT\r\n\
            BEGIN:VEVENT\r\nUID:a\r\nRECURRENCE-ID;TZID=Europe/Berlin:20261216T170000\r\nDTSTART;TZID=Europe/Berlin:20261216T190000\r\nDTEND;TZID=Europe/Berlin:20261216T200000\r\nLOCATION:Halle 2\\, Nord\r\nSUMMARY:Später\r\nEND:VEVENT\r\n\
            BEGIN:VEVENT\r\nUID:b\r\nDTSTART;VALUE=DATE:20261210\r\nDTEND;VALUE=DATE:20261216\r\nSUMMARY:Urlaub\r\nEND:VEVENT\r\n\
            BEGIN:VEVENT\r\nUID:c\r\nDTSTART:20261215T080000Z\r\nDURATION:PT1H\r\nEND:VEVENT\r\n\
            BEGIN:VEVENT\r\nUID:d\r\nDTSTART:20261215T080000Z\r\nSTATUS:CANCELLED\r\nSUMMARY:Abgesagt\r\nEND:VEVENT\r\n\
            BEGIN:VEVENT\r\nUID:e\r\nDTSTART:20261209T080000Z\r\nRRULE:FREQ=DAILY;COUNT=6\r\nSUMMARY:Sechsmal\r\nEND:VEVENT\r\n\
            BEGIN:VEVENT\r\nUID:f\r\nDTSTART;VALUE=DATE:20270101\r\nSUMMARY:Neujahr\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
        let d = termine(t, "2026-12-13", crate::utc);
        let kurz: Vec<String> = d.iter().map(|e| format!("{} {} {}", &text(e, "von")[5..16], text(e, "titel"), text(e, "zone"))).collect();
        assert_eq!(kurz, ["12-10T00:00 Urlaub ", "12-12T08:00 Sechsmal UTC", "12-13T08:00 Sechsmal UTC", "12-14T08:00 Sechsmal UTC",
            "12-14T17:00 Badminton, Halle 2 Europe/Berlin", "12-15T08:00 Ohne Titel UTC", "12-16T19:00 Später Europe/Berlin",
            "12-21T17:00 Badminton, Halle 2 Europe/Berlin", "12-23T17:00 Badminton, Halle 2 Europe/Berlin", "12-24T17:00 Badminton, Halle 2 Europe/Berlin", "12-28T17:00 Badminton, Halle 2 Europe/Berlin", "12-30T17:00 Badminton, Halle 2 Europe/Berlin", "12-31T17:00 Badminton, Halle 2 Europe/Berlin", "01-01T00:00 Neujahr ",
            "01-04T17:00 Badminton, Halle 2 Europe/Berlin", "01-06T17:00 Badminton, Halle 2 Europe/Berlin", "01-07T17:00 Badminton, Halle 2 Europe/Berlin"]);
        assert_eq!(d.iter().map(|e| text(e, "ort")).filter(|o| !o.is_empty()).collect::<Vec<_>>(), ["Halle 2, Nord"]);
        assert_eq!((text(&d[0], "bis"), &d[0]["ganz"], text(&d[4], "bis")), ("2026-12-16T00:00:00", &json!(true), "2026-12-14T18:30:00"));
        assert_eq!(name(t), "Privat");
    }

    /// 8 Schulstunden am Tag sind in vier Wochen mehr als 200 Termine
    #[test]
    fn voller_kalender_reicht_vier_wochen() {
        let t: String = (8..16).map(|h| format!("BEGIN:VEVENT\nUID:{h}\nDTSTART:20261201T{h:02}0000\nRRULE:FREQ=DAILY\nEND:VEVENT\n")).collect();
        assert_eq!(text(termine(&t, "2026-12-14", crate::utc).last().unwrap(), "von"), "2027-01-11T15:00:00");
    }

    #[test]
    fn nur_eine_person() {
        let termin = |titel: &str, wer: &str| format!("BEGIN:VEVENT\nUID:{titel}\nDTSTART;VALUE=DATE:20261214\nSUMMARY:{titel}\n{wer}END:VEVENT\n");
        let t = [termin("Meins", "ORGANIZER;CN=Mia:mailto:m@x\nATTENDEE;ROLE=REQ-PARTICIPANT;CN=Tom:mailto:t@x\n"), termin("Ihrs", "ATTENDEE;CN=Mia:mailto:m@x\n"),
            termin("Beide", "ATTENDEE;CN=\"Mia\";X=1:mailto:m@x\nATTENDEE;CN=Tom:mailto:t@x\n"), termin("Alle", "")].concat();
        assert_eq!(leute(&t), ["Mia", "Tom"]);
        assert_eq!((cn("CN=\"Nach, Vor; Dr.\";X=1").as_deref(), cn("ROLE=X")), (Some("Nach, Vor; Dr."), None));
        let namen = leute(&t);
        for (titel, teilnehmer, soll) in [("Tom: Sport", "Mia\n", vec!["Tom"]), ("MIA/Tom : Kino", "", vec!["Mia", "Tom"]), ("Alle: Essen", "Mia\n", vec![]),
            ("Tomate: kaufen", "Mia\n", vec!["Mia"]), ("Tom anrufen", "Mia\n", vec!["Mia"]), ("Eltern: Kino", "", vec![])] {
            assert_eq!(wen(titel, teilnehmer, &namen), soll, "{titel}");
        }
        let d = termine(&t, "2026-12-14", crate::utc);
        let zeigt = |wer: &str| {
            let k = Kalender { link: String::new(), farbe: String::new(), wer: wer.into() };
            d.iter().filter(|t| k.zeigt(t)).map(|t| text(t, "titel")).collect::<Vec<_>>()
        };
        assert_eq!(zeigt(""), ["Meins", "Ihrs", "Beide", "Alle"]);
        assert_eq!(zeigt("=Tom"), ["Meins", "Beide"]);
        assert_eq!(zeigt("+Tom"), ["Meins", "Beide", "Alle"]);
        assert_eq!(zeigt("=To"), [""; 0]);
    }

    #[test]
    fn flug_endet_in_anderer_zone() {
        let t = "BEGIN:VEVENT\nUID:a\nDTSTART;TZID=Europe/Berlin:20261214T100000\nDTEND;TZID=America/New_York:20261214T123000\nEND:VEVENT\n";
        let d = termine(t, "2026-12-14", crate::utc);
        assert_eq!((text(&d[0], "zone"), text(&d[0], "zone_bis"), text(&d[0], "bis")), ("Europe/Berlin", "America/New_York", "2026-12-14T12:30:00"));
        // in Ortszeiten vor dem Start: das Ende darf trotzdem stehen bleiben, die Seite rechnet die Zonen um
        let t = "BEGIN:VEVENT\nUID:a\nDTSTART;TZID=Asia/Tokyo:20261214T170000\nDTEND;TZID=America/Los_Angeles:20261214T100000\nEND:VEVENT\n";
        assert_eq!(text(&termine(t, "2026-12-14", crate::utc)[0], "bis"), "2026-12-14T10:00:00");
    }

    #[test]
    fn utc_in_serien() {
        fn eine_stunde_vor(t: SystemTime) -> String {
            crate::utc(t + Duration::from_secs(3600)) // wie Berlin im Winter, aber auf jedem PC gleich
        }
        let tage = |start: &str, zusatz: &str| -> Vec<String> {
            let t = format!("BEGIN:VEVENT\nUID:a\nDTSTART{start}\n{zusatz}\nEND:VEVENT\n");
            termine(&t, "2026-12-14", eine_stunde_vor).iter().map(|e| text(e, "von")[8..13].into()).collect()
        };
        let (abend, nacht) = (";TZID=Europe/Berlin:20261214T170000", ";TZID=Europe/Berlin:20261214T003000");
        assert_eq!(tage(abend, "RRULE:FREQ=DAILY;UNTIL=20261215T155959Z"), ["14T17"], "Serie eine Sekunde vor dem 15. geteilt");
        assert_eq!(tage(abend, "RRULE:FREQ=DAILY;UNTIL=20261215T160000Z"), ["14T17", "15T17"]);
        assert_eq!(tage(abend, "RRULE:FREQ=DAILY;UNTIL=20261215"), ["14T17", "15T17"]);
        assert_eq!(tage(nacht, "RRULE:FREQ=DAILY;UNTIL=20261215T233000Z"), ["14T00", "15T00", "16T00"]);
        assert_eq!(tage(nacht, "RRULE:FREQ=DAILY;UNTIL=99991231T235959Z").len(), 29);   // gestern bis heute + 28
        assert!(tage(";TZID=Europe/Berlin:19600101T003000", "RRULE:FREQ=DAILY;UNTIL=19601231T230000Z").is_empty());
        assert_eq!(tage(nacht, "RRULE:FREQ=DAILY;COUNT=4\nEXDATE:20261215T233000Z"), ["14T00", "15T00", "17T00"]);
        assert_eq!(tage(nacht, "RRULE:FREQ=DAILY;COUNT=3\nEND:VEVENT\nBEGIN:VEVENT\nUID:a\nRECURRENCE-ID:20261215T233000Z\nDTSTART;TZID=Europe/Berlin:20261216T100000"),
            ["14T00", "15T00", "16T10"]);
        assert_eq!(tage(":20261214T233000Z", "RRULE:FREQ=DAILY;COUNT=3\nEXDATE:20261215T233000Z"), ["14T23", "16T23"], "alles in UTC bleibt, wie es ist");
    }

    #[test]
    fn link() {
        fn attrappe(c: &str) -> Option<String> {
            assert!(c.starts_with("url = \"https://") && c.matches('"').count() == 4 && c.lines().count() == 4, "{c}");
            Some(if c.contains("/gut") { "BEGIN:VCALENDAR\r\nX-WR-CALNAME:Privat\r\nEND:VCALENDAR\r\n\n200" } else if c.contains("/html") { "<html>\n200" } else { "\n404" }.into())
        }
        let mut l = crate::http::tests::stellwerk("kalender", "{}");
        l.curl = attrappe;
        assert_eq!(bericht(&l), json!({"an": false}));
        for falsch in ["http://x/gut", "https://x/gut\"\noutput = \"c", "https://x/gut\\", "file:///c", "https://x/a b", "https://x/html", "https://x/weg"] {
            assert!(setzen(&l, &json!({"link": falsch})).is_err(), "{falsch}");
        }
        assert!(!l.ordner.join(DATEI).exists(), "ein falscher Link wird nicht gespeichert");
        let d = setzen(&l, &json!({"link": " webcal://x/gut "})).unwrap();
        assert_eq!((&d["an"], &d["kalender"][0]["name"], &d["kalender"][0]["farbe"]), (&json!(true), &json!("Privat"), &json!(FARBEN[0])));
        assert!(!d.to_string().contains("x/gut"), "der Link geht nie an die Seite");
        assert!(setzen(&l, &json!({"link": "https://x/gut"})).is_err(), "nicht doppelt");
        let d = setzen(&l, &json!({"link": "https://x/gut2"})).unwrap();
        let id = |d: &Value, i: usize| d["kalender"][i]["id"].as_str().unwrap().to_owned();
        assert!(id(&d, 0) != id(&d, 1) && d["kalender"][1]["farbe"] == FARBEN[1]);
        let d = setzen(&l, &json!({"id": id(&d, 1), "farbe": "#AB12ef"})).unwrap();
        assert_eq!((&d["kalender"][0]["farbe"], &d["kalender"][1]["farbe"]), (&json!(FARBEN[0]), &json!("#ab12ef")));
        for falsch in [json!({}), json!({"link": 5}), json!({"link": ""}), json!({"id": id(&d, 1)}), json!({"id": "fehlt", "weg": true}), json!({"id": id(&d, 1), "farbe": "rot\nhttps://y"})] {
            assert!(setzen(&l, &falsch).is_err(), "{falsch}");
        }
        assert_eq!(std::fs::read_to_string(l.ordner.join(DATEI)).unwrap(), "https://x/gut #ececee\nhttps://x/gut2 #ab12ef\n");
        assert_eq!(links(&l).unwrap()["kalender"][1], json!({"id": id(&d, 1), "link": "https://x/gut2", "farbe": "#ab12ef", "wer": ""}));
        for falsch in ["Tom", "=", "=Tom ", "=Tom\nhttps://y"] {
            assert!(setzen(&l, &json!({"id": id(&d, 1), "wer": falsch})).is_err(), "{falsch}");
        }
        let d = setzen(&l, &json!({"id": id(&d, 1), "wer": "+Tom von Au"})).unwrap();
        assert_eq!((&d["kalender"][0]["wer"], &d["kalender"][1]["wer"], &d["kalender"][1]["farbe"]), (&json!(""), &json!("+Tom von Au"), &json!("#ab12ef")));
        for falsch in [json!([["a"]]), json!([["a", 5]]), json!([["a", ""]]), json!(["a", "b"])] {
            assert!(setzen(&l, &json!({"paare": falsch, "zusammen": true})).is_err(), "{falsch}");
        }
        setzen(&l, &json!({"paare": [["b", "a"], ["c", "d"]], "zusammen": true})).unwrap();
        assert_eq!(setzen(&l, &json!({"paare": [["a", "b"]], "zusammen": false})).unwrap()["paare"],
            json!([{"titel": ["c", "d"], "zusammen": true}, {"titel": ["a", "b"], "zusammen": false}]));
        std::fs::write(l.ordner.join(PAARE), "[{halb").unwrap();
        assert!(setzen(&l, &json!({"paare": [["a", "b"]], "zusammen": true})).is_err());
        assert_eq!(std::fs::read_to_string(l.ordner.join(PAARE)).unwrap(), "[{halb", "Unlesbares wird nicht überschrieben");
        let d = setzen(&l, &json!({"id": id(&d, 0), "weg": true})).unwrap();
        assert_eq!((d["kalender"].as_array().unwrap().len(), &d["kalender"][0]["farbe"]), (1, &json!("#ab12ef")));
        assert_eq!(setzen(&l, &json!({"id": id(&d, 0), "weg": true})).unwrap(), json!({"an": false}));
        assert!(!l.ordner.join(DATEI).exists());
        // bis 2.16 stand nur ein Link darin; ein gestörter Kalender stört die anderen nicht
        std::fs::write(l.ordner.join(DATEI), "https://x/gut").unwrap();
        assert_eq!(bericht(&l)["kalender"][0]["farbe"], FARBEN[0]);
        std::fs::write(l.ordner.join(DATEI), "https://x/gut #123456\nhttps://x/weg").unwrap();
        let d = bericht(&l);
        assert!(d["kalender"][0]["fehler"].is_null() && d["kalender"][0]["name"] == "Privat", "{d}");
        assert_eq!((&d["kalender"][1]["name"], &d["fehler"]), (&json!("Kalender 2"), &json!("Kalender 2: Der Kalender ist nicht abrufbar (404).")));
        std::fs::write(l.ordner.join(DATEI), [0xff, 0xfe]).unwrap();
        assert!(setzen(&l, &json!({"link": "https://x/gut"})).is_err() && std::fs::read(l.ordner.join(DATEI)).unwrap() == [0xff, 0xfe], "Unlesbares wird nicht überschrieben");
        let _ = std::fs::remove_dir_all(&l.ordner);
    }
}
