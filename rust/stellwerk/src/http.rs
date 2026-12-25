//! HTTP-Teil: Host-Prüfung, Anmeldung, Header, Seiten.

use crate::anmeldung::{self as anm, Anmeldung, Fehler};
use crate::{aktionen, oauth, planung};
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tiny_http::{Header, Request, Response};

const SEITE: &str = include_str!("../../../web/seite.html");
/// Fingerabdruck der eingebauten Seite: ändert er sich, lädt sich eine offene Seite neu
static SEITE_STAND: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
    use std::hash::Hasher;
    let mut h = std::hash::DefaultHasher::new();
    h.write(SEITE.as_bytes());
    format!("{:x}", h.finish())
});
const ANMELDESEITE: &str = include_str!("../../../web/anmelden.html");
/// Newsreader (SIL Open Font License), nur lateinische Zeichen; auch für die Anmeldeseite, also ohne Anmeldung
const SCHRIFTEN: [(&str, &[u8]); 1] = [
    ("/schrift/newsreader.woff2", include_bytes!("../../../web/schrift/newsreader.woff2")),
];
const LOKALE_HOSTS: [&str; 2] = ["127.0.0.1", "localhost"];
/// So viele Sekunden nach der Anmeldung geht übers Netz, was Befehle ausführt oder Einstellungen ändert
const FRISCH: f64 = 600.0;
const PROXY_KOEPFE: [&str; 6] = ["X-Forwarded-For", "X-Forwarded-Host", "X-Forwarded-Proto", "Forwarded", "X-Real-IP", "Cf-Connecting-IP"];
/// GitHub-Anmeldung (oauth.rs), ohne Anmeldung erreichbar
const GITHUB_START: &str = "/auth/github";
const GITHUB_RUECKRUF: &str = "/auth/github/zurueck";

/// Anmeldung aus der iPhone-App (`/?app=1&tab=…`): das Gerät gehört einem allein, also angemeldet bleiben.
fn aus_der_app(ziel: &str) -> bool {
    ziel.starts_with("/?app=1")
}

/// lokaler API-Schlüssel für Skripte, Inhalt von api-schluessel.txt
const SCHLUESSEL_KOPF: &str = "X-Stellwerk-Schluessel";

pub struct Stellwerk {
    pub ordner: PathBuf,
    pub anm: Anmeldung,
    pub projekte: crate::projekte::Projekte,
    pub terminals: crate::terminal::Terminals,
    pub vorgaenge: oauth::Vorgaenge,
    pub curl: crate::github::Curl,
    pub schluessel: String,
}

impl Stellwerk {
    /// einstellungen.json: Some({}) wenn es sie nicht gibt, None wenn sie kaputt oder nicht lesbar ist (wie `einst()`).
    pub fn einst(&self) -> Option<serde_json::Map<String, Value>> {
        match std::fs::read_to_string(self.ordner.join("einstellungen.json")) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(Default::default()),
            Err(_) => None, // gerade gesperrt: nicht so tun, als wäre keine Anmeldung verlangt
            Ok(t) => match serde_json::from_str(t.trim_start_matches('\u{feff}')) {
                Ok(Value::Object(m)) => Some(m),
                _ => None,
            },
        }
    }

    /// Umgebungsvariable, sonst die Zeile aus `.env` im Ordner. Nicht in die eigene Umgebung übernehmen:
    /// gestartete Programme und Terminals würden die Geheimnisse erben.
    pub fn umgebung(&self, name: &str) -> Option<String> {
        let datei = || {
            let t = std::fs::read_to_string(self.ordner.join(".env")).ok()?;
            t.trim_start_matches('\u{feff}').lines().filter_map(|z| z.split_once('=')).find(|(k, _)| k.trim() == name)
                .map(|(_, w)| w.trim().trim_matches(['"', '\'']).to_owned())
        };
        std::env::var(name).ok().or_else(datei).filter(|w| !w.trim().is_empty())
    }

    /// Projekt nach Name; `frisch` mit neuem Schnappschuss, den brauchen alle Aktionen auf Prozessen
    pub fn finde(&self, name: &str, frisch: bool) -> Result<Value, String> {
        if frisch {
            self.projekte.aufnehmen();
        }
        let l = self.projekte.liste(&self.einst().unwrap_or_default()).map_err(|_| "Projekte nicht lesbar.")?;
        l.into_iter().find(|p| p["name"] == name).ok_or_else(|| format!("Unbekanntes Projekt: {name}"))
    }

    /// GitHub-IDs, die hineindürfen; ohne lesbare Liste niemand
    fn github_erlaubt(&self) -> Vec<Value> {
        self.einst().and_then(|d| d.get("github_erlaubt")?.as_array().cloned()).unwrap_or_default()
    }

    /// kaputte Einstellungen: lieber Anmeldung verlangen (lokal geht trotzdem)
    fn oeffentlich(&self) -> bool {
        self.einst().is_none_or(|d| d.get("oeffentlich") == Some(&Value::Bool(true)))
    }

    /// auch direkt am PC nur mit Sitzung oder Schlüssel; kaputte Einstellungen: ja
    fn lokal_anmelden(&self) -> bool {
        self.einst().is_none_or(|d| d.get("lokal_anmelden") == Some(&Value::Bool(true)))
    }
}

/// Eine Anfrage mit allem, was die Prüfungen brauchen.
struct Anfrage<'a> {
    l: &'a Arc<Stellwerk>,
    rq: Request,
    ip: String,
    kekse: Vec<String>,
    nonce: String,
    sitzung: Option<Value>,
}

fn kopf_von(rq: &Request, name: &str) -> Option<String> {
    rq.headers().iter().find(|h| h.field.as_str().as_str().eq_ignore_ascii_case(name)).map(|h| h.value.as_str().to_owned())
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&#x27;")
}

/// Angaben zur Sitzung für seite.html
fn meta(sitzung: &Value, n: &Value) -> String {
    let t = |v: &Value, sonst: &str| html_escape(v.as_str().unwrap_or(sonst));
    format!("<meta name=\"csrf\" content=\"{}\">\n<meta name=\"nutzer\" content=\"{}\" data-quelle=\"{}\" data-avatar=\"{}\">\n",
        t(&sitzung["csrf"], ""), t(&n["anzeige"], n["name"].as_str().unwrap_or("")), t(&sitzung["quelle"], "passwort"), t(&n["avatar"], ""))
}

/// wie urllib.parse.quote(s, safe='')
pub fn url_kodieren(s: &str) -> String {
    s.bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"_.-~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect()
}

/// Formular-/Query-Dekodierung (application/x-www-form-urlencoded)
fn url_dekodieren(s: &str) -> String {
    let b = s.as_bytes();
    let mut aus = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => aus.push(b' '),
            b'%' if i + 2 < b.len() => {
                let h = |x: u8| (x as char).to_digit(16);
                match (h(b[i + 1]), h(b[i + 2])) {
                    (Some(a), Some(c)) => {
                        aus.push((a * 16 + c) as u8);
                        i += 2
                    }
                    _ => aus.push(b'%'),
                }
            }
            x => aus.push(x),
        }
        i += 1;
    }
    String::from_utf8_lossy(&aus).into_owned()
}

/// erster Wert je Schlüssel, wie `{k: v[0] for k, v in parse_qs(...)}`
fn parameter(q: &str) -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = Vec::new();
    for teil in q.split('&').filter(|t| !t.is_empty()) {
        let (k, w) = teil.split_once('=').unwrap_or((teil, ""));
        let k = url_dekodieren(k);
        if !w.is_empty() && !v.iter().any(|(x, _)| *x == k) {
            v.push((k, url_dekodieren(w)));
        }
    }
    v
}

fn wert<'a>(p: &'a [(String, String)], k: &str) -> Option<&'a str> {
    p.iter().find(|(x, _)| x == k).map(|(_, w)| w.as_str())
}

/// Inhalt einer Einstellungsdatei. Übers Netz ohne Geheimnisse, und was kein JSON
/// ist, gar nicht: da lässt sich nicht sicher maskieren.
fn einstellungsdatei(p: &Value, datei: &str, lokal: bool) -> Result<String, &'static str> {
    let b = std::fs::read(crate::aktionen::einstellungspfad(p, datei, lokal)?).map_err(|_| "Datei nicht lesbar.")?;
    let t = String::from_utf8_lossy(&b).replace("\r\n", "\n");
    if lokal {
        return Ok(t);
    }
    let mut v = serde_json::from_str(t.trim_start_matches('\u{feff}')).map_err(|_| "Diese Datei geht nur direkt am PC.")?;
    crate::pruefen::maskieren(&mut v);
    serde_json::to_string_pretty(&v).map_err(|_| "Datei nicht lesbar.")
}

impl Anfrage<'_> {
    fn kopf(&self, name: &str) -> Option<String> {
        kopf_von(&self.rq, name)
    }

    fn host(&self) -> String {
        let h = self.kopf("Host").unwrap_or_default().to_lowercase();
        match h.rsplit_once(':') {
            Some((a, _)) => a.to_owned(),
            None => h,
        }
    }

    /// gegen DNS-Rebinding: localhost, und nur bei "oeffentlich" zusätzlich die Hosts aus "hosts".
    /// Ohne "oeffentlich" nur lokal: ein Proxy davor (Header gesetzt) bekommt 403 statt freien Zugang.
    fn erlaubt(&self) -> bool {
        if self.kopf(SCHLUESSEL_KOPF).is_some() && !self.lokal() {
            return false; // der Schlüssel gilt nur direkt am PC
        }
        if !self.l.oeffentlich() {
            return self.lokal();
        }
        let h = self.host();
        if LOKALE_HOSTS.contains(&h.as_str()) {
            return true;
        }
        let d = self.l.einst().unwrap_or_default();
        d.get("oeffentlich") == Some(&Value::Bool(true))
            && d.get("hosts").and_then(Value::as_array).is_some_and(|a| a.iter().any(|x| x.as_str().map(str::to_lowercase) == Some(h.clone())))
    }

    /// vertrauter Proxy: "proxy" in einstellungen.json, Vorgabe localhost
    fn vom_proxy(&self) -> bool {
        let d = self.l.einst().unwrap_or_default();
        match d.get("proxy").and_then(Value::as_array).filter(|a| !a.is_empty()) {
            Some(a) => a.iter().any(|x| x.as_str() == Some(&self.ip)),
            // sonst STELLWERK_PROXY_VERTRAUT (kommagetrennt, wie in .env.example), sonst localhost
            None => match self.l.umgebung("STELLWERK_PROXY_VERTRAUT") {
                Some(v) => v.split(',').any(|x| x.trim() == self.ip),
                None => self.ip == "127.0.0.1" || self.ip == "::1",
            },
        }
    }

    /// X-Forwarded-For nur vom vertrauten Proxy; der letzte Eintrag ist der, den er selbst angehängt hat
    fn echte_ip(&self) -> String {
        // manche Proxys hängen eine eigene Kopfzeile an, statt die des Absenders zu ergänzen
        let letzte = self.rq.headers().iter().rfind(|h| h.field.as_str().as_str().eq_ignore_ascii_case("X-Forwarded-For"));
        match letzte.map(|h| h.value.as_str()).filter(|x| !x.is_empty()) {
            Some(x) if self.vom_proxy() => x.rsplit(',').next().unwrap_or("").trim().to_owned(),
            _ => self.ip.clone(),
        }
    }

    fn https(&self) -> bool {
        self.vom_proxy() && self.kopf("X-Forwarded-Proto").is_some_and(|p| p.trim().eq_ignore_ascii_case("https"))
    }

    /// lokal = direkt am PC: Loopback, Host localhost und kein Proxy-Header, auch kein leerer
    fn lokal(&self) -> bool {
        (self.ip == "127.0.0.1" || self.ip == "::1")
            && LOKALE_HOSTS.contains(&self.host().as_str())
            && !PROXY_KOEPFE.iter().any(|h| self.kopf(h).is_some())
    }

    /// übers Netz immer: ob das überhaupt offen ist, hat `erlaubt` geprüft, und die Einstellung kann sich seitdem geändert haben
    fn braucht_anmeldung(&self) -> bool {
        !self.lokal() || self.l.lokal_anmelden() && !self.mit_schluessel()
    }

    fn mit_schluessel(&self) -> bool {
        self.lokal() && anm::csrf_gleich(Some(&self.l.schluessel), self.kopf(SCHLUESSEL_KOPF).as_deref())
    }

    fn keks(&self, name: &str) -> Option<String> {
        let c = self.kopf("Cookie")?;
        c.split(';').filter_map(|t| t.trim().split_once('=')).find(|(k, _)| *k == name).map(|(_, v)| v.trim_matches('"').to_owned())
    }

    fn angemeldet(&mut self) -> bool {
        match self.l.anm.sitzung_pruefen(self.keks(anm::COOKIE).as_deref(), anm::jetzt()) {
            Some((s, neu)) => {
                // aus github_erlaubt gestrichen: die Sitzung endet sofort
                if s["quelle"] == "github" {
                    let n = self.l.anm.nutzer(s["nutzer"].as_str().unwrap_or("")).unwrap_or_default();
                    if !self.l.github_erlaubt().contains(&n["github_id"]) {
                        // unlesbare Einstellungen: jetzt nicht hinein, aber ein Tippfehler darin meldet nicht alle Geräte ab
                        if self.l.einst().is_some() {
                            self.l.anm.abmelden(self.keks(anm::COOKIE).as_deref());
                        }
                        return false;
                    }
                }
                if let Some(t) = neu {
                    self.kekse.push(anm::cookie(&t, true, self.https()));
                }
                self.sitzung = Some(s);
                true
            }
            None => false,
        }
    }

    fn koepfe(&self) -> Vec<Header> {
        let mut k: Vec<(String, String)> = self.kekse.iter().map(|c| ("Set-Cookie".into(), c.clone())).collect();
        k.push(("X-Content-Type-Options".into(), "nosniff".into()));
        k.push(("X-Frame-Options".into(), "DENY".into()));
        k.push(("Referrer-Policy".into(), "same-origin".into()));
        k.push(("Cache-Control".into(), "no-store".into()));
        k.push(("X-Robots-Tag".into(), "noindex, nofollow".into()));
        k.push(("Content-Security-Policy".into(), format!(
            "default-src 'self'; script-src 'self' 'nonce-{}'; style-src 'self' 'unsafe-inline'; \
             img-src 'self' data: blob: https://avatars.githubusercontent.com; connect-src 'self'; frame-ancestors 'none'; \
             base-uri 'none'; form-action 'self'; object-src 'none'", self.nonce)));
        if self.https() {
            k.push(("Strict-Transport-Security".into(), "max-age=31536000".into()));
        }
        k.into_iter().filter_map(|(a, b)| Header::from_bytes(a.as_bytes(), b.as_bytes()).ok()).collect()
    }

    /// gepackt, wenn der Browser es kann und es sich lohnt: die Seite schrumpft auf etwa ein Drittel
    fn senden(self, code: u16, body: Vec<u8>, typ: &str) {
        let gzip = body.len() > 1400 && self.kopf("Accept-Encoding").is_some_and(|a| a.contains("gzip"));
        // die Liste der Geheimnisse bleibt ungepackt: aus gepackten Längen lässt sich auf Inhalte schließen
        if !gzip || self.rq.url().starts_with("/api/geheim") {
            return self.senden_roh(code, body, typ, false);
        }
        let mut z = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        match z.write_all(&body).and_then(|()| z.finish()) {
            Ok(klein) => self.senden_roh(code, klein, typ, true),
            Err(_) => self.senden_roh(code, body, typ, false),
        }
    }

    fn senden_roh(self, code: u16, body: Vec<u8>, typ: &str, gzip: bool) {
        let mut r = Response::from_data(body).with_status_code(code);
        if gzip {
            r.add_header(Header::from_bytes("Content-Encoding", "gzip").unwrap());
        }
        for h in self.koepfe() {
            r.add_header(h);
        }
        r.add_header(Header::from_bytes("Content-Type", typ).unwrap());
        let _ = self.rq.respond(r);
    }

    fn json(self, code: u16, d: Value) {
        self.senden(code, d.to_string().into_bytes(), "application/json; charset=utf-8")
    }

    fn umleiten(self, ziel: &str, code: u16) {
        let mut r = Response::empty(code);
        for h in self.koepfe() {
            r.add_header(h);
        }
        if let Ok(h) = Header::from_bytes("Location", ziel) {
            r.add_header(h);
        }
        let _ = self.rq.respond(r);
    }

    fn anmeldeseite(mut self, zurueck: Option<&str>, fehler: &str, code: u16) {
        let vor = anm::token(32);
        self.kekse.push(format!("{}={vor}; HttpOnly;{} SameSite=Strict; Path=/; Max-Age=3600", anm::VOR_COOKIE,
            if self.https() { " Secure;" } else { "" }));
        let mut fehler = fehler.to_owned();
        let mut reg = self.l.anm.registrierung_offen();
        if reg && !self.lokal() && fehler.is_empty() {
            fehler = "Noch kein Konto. Das erste Konto nur direkt am PC (localhost) anlegen.".into();
        }
        reg = reg && self.lokal();
        if fehler.is_empty() && self.lokal() && self.l.einst().is_none() {
            fehler = "einstellungen.json ist nicht lesbar, deshalb ist auch am PC die Anmeldung nötig.".into();
        }
        let ziel = anm::sicheres_ziel(zurueck);
        let werte = [
            ("titel", if reg { "Erstes Konto anlegen" } else { "Anmelden" }),
            ("knopf", if reg { "Konto anlegen" } else { "Anmelden" }),
            ("modus", if reg { "registrieren" } else { "anmelden" }),
            ("email", if reg { "" } else { "hidden" }),
            ("csrf", &vor),
            ("zurueck", &ziel),
            ("haken", if aus_der_app(&ziel) { "checked" } else { "" }),
            ("fehler", &fehler),
            ("fehler_aus", if fehler.is_empty() { "hidden" } else { "" }),
        ];
        let mut s = ANMELDESEITE.to_owned();
        if self.github_zugang().is_some() {
            // der Knopf steht als Kommentar in der Datei: ohne GitHub-Zugang bleibt er unsichtbar
            s = s.replace("<!--github", "").replace("github-->", "").replace("{{zurueck_url}}", &url_kodieren(&ziel));
        }
        if aus_der_app(&ziel) {
            s = s.replace("initial-scale=1\"", "initial-scale=1, maximum-scale=1, user-scalable=no\""); // eine App zoomt nicht
        }
        for (k, v) in werte {
            s = s.replace(&format!("{{{{{k}}}}}"), &html_escape(v));
        }
        self.senden_roh(code, s.into_bytes(), "text/html; charset=utf-8", false)   // trägt ein Formular-Token, deshalb ungepackt
    }

    fn body(&mut self, max: usize) -> Option<Vec<u8>> {
        if self.rq.body_length().unwrap_or(0) > max {
            return None;
        }
        let mut b = Vec::new();
        self.rq.as_reader().take(max as u64 + 1).read_to_end(&mut b).ok()?;
        (b.len() <= max).then_some(b)
    }

    fn anmelden_post(mut self) {
        let Some(b) = self.body(10000) else { return self.json(413, json!({"fehler": "Zu groß."})) };
        let f = parameter(&String::from_utf8_lossy(&b));
        let zurueck = anm::sicheres_ziel(wert(&f, "zurueck"));
        if !anm::csrf_gleich(self.keks(anm::VOR_COOKIE).as_deref(), wert(&f, "csrf")) {
            return self.anmeldeseite(Some(&zurueck), "Formular abgelaufen, bitte nochmal.", 403);
        }
        let (name, pw) = (wert(&f, "name").unwrap_or(""), wert(&f, "passwort").unwrap_or(""));
        let r = if wert(&f, "modus") == Some("registrieren") {
            if self.lokal() {
                self.l.anm.registrieren(name, wert(&f, "email").unwrap_or(""), pw)
            } else {
                Err(Fehler::Verboten("Das erste Konto nur direkt am PC anlegen.".into()))
            }
        } else {
            self.l.anm.anmelden(name, pw, &self.echte_ip(), anm::jetzt())
        };
        let n = match r {
            Ok(n) => n,
            Err(e) => return self.abgelehnt(&zurueck, e),
        };
        self.kekse.push(anm::cookie_weg(anm::VOR_COOKIE, self.https()));
        self.angekommen(&n, "passwort", wert(&f, "bleiben") == Some("1"), &zurueck)
    }

    fn abgelehnt(self, zurueck: &str, e: Fehler) {
        let code = match e {
            Fehler::Warten(_) => 429,
            Fehler::Verboten(_) => 403,
            Fehler::Falsch(_) => 401,
        };
        self.anmeldeseite(Some(zurueck), e.text(), code)
    }

    /// Anmeldung gelungen: neue Sitzung und weiter
    fn angekommen(mut self, n: &Value, quelle: &str, bleiben: bool, zurueck: &str) {
        self.l.anm.abmelden(self.keks(anm::COOKIE).as_deref()); // alte Sitzung weg, neue ID (keine Fixierung)
        let (t, _) = self.l.anm.sitzung_neu(n["id"].as_str().unwrap_or(""), quelle, bleiben, anm::jetzt());
        let text = format!("Anmeldung {} ({quelle}) von {}", n["name"].as_str().unwrap_or(""), self.echte_ip());
        crate::log(&text);
        self.l.projekte.ereignis("stellwerk", &text, "info"); // im Verlauf fällt eine fremde Anmeldung auf
        self.kekse.push(anm::cookie(&t, bleiben, self.https()));
        self.umleiten(zurueck, 303)
    }

    /// (Client-ID, Secret, Rückruf-Adresse); None: nicht eingerichtet.
    /// Übers Netz zählt nur STELLWERK_OEFFENTLICHE_URL, nie der Host aus der Anfrage.
    fn github_zugang(&self) -> Option<(String, String, String)> {
        let basis = if self.lokal() {
            format!("http://localhost:{}", crate::PORT.load(std::sync::atomic::Ordering::Relaxed))
        } else {
            self.l.umgebung("STELLWERK_OEFFENTLICHE_URL").filter(|u| u.starts_with("https://"))?
        };
        // eine OAuth-App kennt nur eine Rückruf-Adresse, deshalb fürs Netz wahlweise eine zweite App
        let (id, secret) = match self.l.umgebung("STELLWERK_GITHUB_CLIENT_ID_OEFFENTLICH").filter(|_| !self.lokal()) {
            Some(id) => (id, self.l.umgebung("STELLWERK_GITHUB_CLIENT_SECRET_OEFFENTLICH")?),
            None => (self.l.umgebung("STELLWERK_GITHUB_CLIENT_ID")?, self.l.umgebung("STELLWERK_GITHUB_CLIENT_SECRET")?),
        };
        Some((id, secret, format!("{}{GITHUB_RUECKRUF}", basis.trim_end_matches('/'))))
    }

    fn github_start(mut self, q: &[(String, String)]) {
        let Some((id, _, rueckruf)) = self.github_zugang() else {
            return self.json(404, json!({"fehler": "GitHub-Anmeldung ist nicht eingerichtet."}));
        };
        let ziel = anm::sicheres_ziel(wert(q, "zurueck"));
        if self.lokal() && self.host() != "localhost" {
            // GitHub schickt nach localhost zurück, ein Cookie von 127.0.0.1 käme dort nicht an
            let start = rueckruf.replace(GITHUB_RUECKRUF, GITHUB_START);
            return self.umleiten(&format!("{start}?zurueck={}", url_kodieren(&ziel)), 302);
        }
        let (state, verifier) = self.l.vorgaenge.neu(&ziel, &self.echte_ip(), anm::jetzt());
        // Lax: der Rückweg kommt von github.com, Strict ginge dabei verloren
        self.kekse.push(format!("{}={state}; HttpOnly;{} SameSite=Lax; Path=/; Max-Age={}", oauth::COOKIE,
            if self.https() { " Secure;" } else { "" }, oauth::GUELTIG));
        self.umleiten(&oauth::github_adresse(&id, &rueckruf, &state, &verifier), 302)
    }

    fn github_zurueck(mut self, q: &[(String, String)]) {
        let Some((id, secret, rueckruf)) = self.github_zugang() else {
            return self.json(404, json!({"fehler": "GitHub-Anmeldung ist nicht eingerichtet."}));
        };
        let Some(v) = self.l.vorgaenge.einloesen(wert(q, "state"), self.keks(oauth::COOKIE).as_deref(), anm::jetzt()) else {
            return self.anmeldeseite(None, "GitHub-Anmeldung abgelaufen, bitte nochmal.", 403);
        };
        self.kekse.push(anm::cookie_weg(oauth::COOKIE, self.https()));
        let Some(code) = wert(q, "code") else {
            return self.anmeldeseite(Some(&v.zurueck), "Anmeldung bei GitHub abgebrochen.", 401);
        };
        self.angemeldet();
        let wer = self.sitzung.as_ref().and_then(|s| s["nutzer"].as_str());
        let holen = || oauth::nutzer_holen(self.l.curl, &id, &secret, code, &v.verifier, &rueckruf);
        match self.l.anm.github_anmelden(holen, &self.l.github_erlaubt(), wer, &self.echte_ip(), anm::jetzt()) {
            Ok(n) => self.angekommen(&n, "github", aus_der_app(&v.zurueck), &v.zurueck),
            Err(e) => self.abgelehnt(&v.zurueck, e),
        }
    }

    fn get(mut self, pfad: &str, q: &[(String, String)], roh: &str) {
        if !self.erlaubt() {
            return self.json(403, json!({"fehler": "Nur über localhost."}));
        }
        if let Some((_, b)) = SCHRIFTEN.iter().find(|(p, _)| *p == pfad) {
            let mut r = Response::from_data(b.to_vec());
            for (a, w) in [("Content-Type", "font/woff2"), ("Cache-Control", "public, max-age=31536000, immutable"), ("X-Content-Type-Options", "nosniff")] {
                r.add_header(Header::from_bytes(a, w).unwrap());
            }
            let _ = self.rq.respond(r);
            return;
        }
        if pfad == "/anmelden" {
            return self.anmeldeseite(wert(q, "zurueck"), "", 200);
        }
        if pfad == GITHUB_START {
            return self.github_start(q);
        }
        if pfad == GITHUB_RUECKRUF {
            return self.github_zurueck(q);
        }
        if self.braucht_anmeldung() && !self.angemeldet() {
            if pfad.starts_with("/api/") {
                return self.json(401, json!({"fehler": "Bitte anmelden."}));
            }
            return self.umleiten(&format!("/anmelden?zurueck={}", url_kodieren(roh)), 302);
        }
        if pfad == "/" {
            // Profil und Abmelden auch zeigen, wenn am PC keine Anmeldung nötig ist
            if self.sitzung.is_none() {
                self.angemeldet();
            }
            let mut s = SEITE.replace("<script>", &format!("<script nonce=\"{}\">", self.nonce));
            if let Some(si) = &self.sitzung {
                let n = self.l.anm.nutzer(si["nutzer"].as_str().unwrap_or("")).unwrap_or_default();
                s = s.replacen("</head>", &format!("{}</head>", meta(si, &n)), 1);
            }
            return self.senden(200, s.into_bytes(), "text/html; charset=utf-8");
        }
        // übers Netz verrät schon die Liste, wo welche Zugangsdaten liegen
        if pfad.starts_with("/api/geheim") && !self.lokal() && !self.frisch() {
            return self.nicht_frisch();
        }
        if pfad == "/api/github" {
            if !self.posteingang_frei() {
                // ohne Antwort von GitHub weiß niemand, wessen Posteingang es ist: das ist eine Störung, keine fehlende Anmeldung
                if self.sitzung.as_ref().is_some_and(|s| s["quelle"] == "github") && self.l.projekte.z().gh_konto.is_none() {
                    return self.json(400, json!({"fehler": "GitHub nicht erreichbar."}));
                }
                return self.json(200, json!({"anmelden": true}));
            }
            return match crate::signale::posteingang(self.l) {
                Ok(d) => self.json(200, d),
                Err(e) => self.json(400, json!({"fehler": e})),
            };
        }
        let l = self.l;
        let einst = l.einst().unwrap_or_default();
        let r = match pfad {
            "/api/planung" => crate::planung::laden(&l.ordner),
            "/api/kalender" => Ok(crate::kalender::bericht(l)),
            "/api/geheim/kalender" => crate::kalender::links(l),
            "/api/tokens" => Ok(crate::tokens::bericht(l)),
            "/api/iphone" => Ok(iphone(&l.projekte.git.join("ios"))),
            "/api/archiv" => crate::planung::archiv(&l.ordner),
            "/api/projekte" => l.projekte.antwort(&einst).map_err(|_| "Projekte nicht lesbar.".into()).map(|mut d| {
                if !self.lokal() {
                    crate::pruefen::maskieren(&mut d); // "status" kommt aus fremden Programmen
                }
                d["seite"] = json!(*SEITE_STAND);
                d
            }),
            "/api/terminal" => wert(q, "ab").unwrap_or("0").parse().map_err(|_| "ab muss eine Zahl sein.".into())
                .and_then(|ab| crate::terminal::stand(l, wert(q, "id").unwrap_or(""), ab)),
            "/api/geheimnisse" => match l.projekte.liste(&einst) {
                Ok(p) => Ok(crate::geheim::finden(l, &p)),
                Err(_) => Err("Projekte nicht lesbar.".into()),
            },
            "/api/log" | "/api/datei" | "/api/ports" | "/api/verlauf" | "/api/updates" | "/api/issues" | "/api/autostart" | "/api/programme" | "/api/signale" | "/api/symbol" => {
                let Ok(projekte) = l.projekte.liste(&einst) else {
                    return self.json(400, json!({"fehler": "Projekte nicht lesbar."}));
                };
                match pfad {
                    "/api/programme" => Ok(crate::programme::bericht(l, &projekte)),
                    "/api/signale" => Ok(crate::signale::bericht(l, &projekte)),
                    "/api/symbol" => match crate::programme::symbol(l, &projekte, wert(q, "id").unwrap_or("")) {
                        Some(b) => return self.senden(200, b, "image/x-icon"),
                        None => return self.json(404, json!({"fehler": "Kein Symbol."})),
                    },
                    "/api/ports" => Ok(json!(l.projekte.ports(&projekte))),
                    "/api/verlauf" => l.projekte.verlauf(&projekte).map_err(|_| "Verlauf nicht lesbar.".into()),
                    "/api/updates" => Ok(l.projekte.updates(&projekte, wert(q, "neu") == Some("1"))),
                    "/api/autostart" => Ok(json!(l.projekte.autostart_liste(&projekte))),
                    "/api/issues" => wert(q, "p").map(|p| json!(l.projekte.issues(&projekte, p))).ok_or("Projekt fehlt.".into()),
                    _ => {
                        let p = projekte.iter().find(|p| p["name"].as_str() == wert(q, "p"));
                        let t = match p {
                            None => Err("Unbekanntes Projekt."),
                            Some(p) if pfad == "/api/log" => wert(q, "n").unwrap_or("200").parse().map_err(|_| "Zeilenzahl ungültig.")
                                .and_then(|n| crate::verlauf::log(p, n).map_err(|_| "Log nicht lesbar.")),
                            Some(p) => einstellungsdatei(p, wert(q, "f").unwrap_or(""), self.lokal()),
                        };
                        match t {
                            Ok(t) => {
                                let t = self.ohne_geheimnisse(t);
                                return self.senden(200, t.into_bytes(), "text/plain; charset=utf-8");
                            }
                            Err(e) => Err(e.into()),
                        }
                    }
                }
            }
            _ => return self.json(404, json!({"fehler": "Gibt es nicht."})),
        };
        match r {
            // fremde Logs und Befehlszeilen; nicht die Planung, die schickt die Seite so wieder zurück
            Ok(d) if ["/api/verlauf", "/api/terminal", "/api/autostart", "/api/programme", "/api/signale"].contains(&pfad) => {
                let t = self.ohne_geheimnisse(d.to_string());
                self.senden(200, t.into_bytes(), "application/json; charset=utf-8")
            }
            Ok(d) => self.json(200, d),
            Err(e) => self.json(400, json!({"fehler": e})),
        }
    }

    /// Anmeldung oder Face ID höchstens `FRISCH` alt; ohne Sitzung (am PC ohne Anmeldung oder mit Schlüssel) zählt das nicht
    fn frisch(&self) -> bool {
        self.sitzung.as_ref().is_none_or(|s| ["erstellt", "bestaetigt"].iter().any(|f| anm::jetzt() - s[f].as_f64().unwrap_or(0.0) <= FRISCH))
    }

    /// `POST /api/gesicht`: `{"schluessel"}` bestätigt die Sitzung, mit `"neu": true` wird er hinterlegt, das nur kurz nach der echten Anmeldung
    fn gesicht(self, d: &Value) {
        let Some(s) = &self.sitzung else { return self.json(400, json!({"fehler": "Dafür bitte anmelden."})) };
        let k = d["schluessel"].as_str().unwrap_or("");
        let r = if d["neu"] != true {
            self.l.anm.gesicht_pruefen(self.keks(anm::COOKIE).as_deref(), k, &self.echte_ip(), anm::jetzt())
        } else if anm::jetzt() - s["erstellt"].as_f64().unwrap_or(0.0) <= FRISCH {
            self.l.anm.gesicht_merken(s["nutzer"].as_str().unwrap_or(""), k)
                .inspect(|()| self.l.projekte.ereignis("stellwerk", "Face ID für die App eingerichtet", "info"))
        } else {
            return self.nicht_frisch();
        };
        match r {
            Ok(()) => self.json(200, json!({"ok": true})),
            Err(e) => self.json(403, json!({"fehler": e.text()})),
        }
    }

    fn nicht_frisch(self) {
        self.json(403, json!({"fehler": "Dafür bitte neu anmelden (Seite /anmelden), danach geht es 10 Minuten lang.",
            "neu_anmelden": "/anmelden?zurueck=%2F"}))
    }

    /// Der Posteingang gehört dem GitHub-Konto der gh-Anmeldung: nur wer mit genau diesem angemeldet ist, sieht ihn und antwortet
    fn posteingang_frei(&mut self) -> bool {
        (self.sitzung.is_some() || self.angemeldet()) && self.sitzung.as_ref().is_some_and(|s| s["quelle"] == "github" && {
            let n = self.l.anm.nutzer(s["nutzer"].as_str().unwrap_or("")).unwrap_or_default();
            n["github_id"].as_u64().is_some_and(|id| crate::signale::konto(self.l) == Some(id))
        })
    }

    fn ohne_geheimnisse(&self, t: String) -> String {
        if self.lokal() { t } else { crate::pruefen::schwaerzen(&t) }
    }

    fn post(mut self, pfad: &str) {
        if !self.erlaubt() {
            return self.json(403, json!({"fehler": "Nicht erlaubt."}));
        }
        if pfad == "/anmelden" {
            return self.anmelden_post();
        }
        if self.braucht_anmeldung() {
            if !self.angemeldet() {
                return self.json(401, json!({"fehler": "Bitte anmelden."}));
            }
            let erwartet = self.sitzung.as_ref().and_then(|s| s["csrf"].as_str().map(str::to_owned));
            if !anm::csrf_gleich(erwartet.as_deref(), self.kopf("X-CSRF").as_deref()) {
                return self.json(403, json!({"fehler": "CSRF-Token fehlt oder falsch."}));
            }
        } else if self.kopf("X-Stellwerk").as_deref() != Some("1") {
            // Eigener Header: fremde Webseiten können ihn ohne CORS-Freigabe nicht setzen (Schutz vor CSRF).
            return self.json(403, json!({"fehler": "Nicht erlaubt."}));
        }
        if pfad == "/abmelden" {
            self.l.anm.abmelden(self.keks(anm::COOKIE).as_deref());
            let s = self.https();
            self.kekse.push(anm::cookie_weg(anm::COOKIE, s));
            return self.json(200, json!({"ok": true, "weiter": "/anmelden"}));
        }
        let Some(b) = self.body(crate::pruefen::BODY_MAX) else { return self.json(413, json!({"fehler": "Zu groß."})) };
        let d = if b.is_empty() { Ok(json!({})) } else { serde_json::from_slice(&b) };
        let Some(d) = d.ok().filter(Value::is_object) else { return self.json(400, json!({"fehler": "Kein gültiges JSON."})) };
        // Eine geklaute Sitzung allein soll hier nicht reichen. Die Anmeldeseite fragt immer nach Passwort oder GitHub.
        let heikel = ["/api/terminal", "/api/datei", "/api/projekt-neu", "/api/projekt-weg", "/api/geheimnis"].contains(&pfad)
            || pfad == "/api/aktion" && d["was"] == "update";
        if heikel && !self.frisch() {
            return self.nicht_frisch();
        }
        if pfad == "/api/gesicht" {
            return self.gesicht(&d);
        }
        if pfad == "/api/github" && !self.posteingang_frei() {
            return self.json(403, json!({"fehler": "Dafür bitte mit GitHub anmelden."}));
        }
        match ausfuehren(self.l, pfad, &d, self.lokal()) {
            Ok(Some(a)) => self.json(200, a),
            Ok(None) => self.json(404, json!({"fehler": "Gibt es nicht."})),
            Err(e) => self.json(if e == planung::VERALTET { 409 } else { 400 }, json!({"fehler": e})),
        }
    }
}

/// Die POST-Endpunkte unter /api/; None: gibt es nicht
fn ausfuehren(l: &Arc<Stellwerk>, pfad: &str, d: &Value, lokal: bool) -> Result<Option<Value>, String> {
    let s = |k: &str| d[k].as_str().ok_or_else(|| format!("{k} fehlt."));
    let planung_ereignis = |k: &Value, text: &str| l.projekte.ereignis(k["projekt"].as_str().unwrap_or("Planung"), text, "info");
    let ok = |()| json!({"ok": true});
    match pfad {
        "/api/planung" => planung::speichern(&l.ordner, d),
        "/api/kalender" => crate::kalender::setzen(l, d),
        "/api/karte" => {
            let k = planung::karte(&l.ordner, d)?;
            let t = k["titel"].as_str().unwrap_or("");
            planung_ereignis(&k, &match (d["id"].as_str().filter(|i| !i.is_empty()), d.get("spalte").and_then(Value::as_u64)) {
                (None, _) => format!("Neue Karte „{t}“"),
                (_, Some(s)) => format!("Karte „{t}“ → {}", planung::SPALTEN[s as usize]), // karte() lässt nur 0 bis 3 durch
                _ => format!("Karte „{t}“ geändert"),
            });
            Ok(k)
        }
        "/api/archivieren" => {
            let a = planung::archivieren(&l.ordner, d)?;
            match a["zahl"].as_u64() {
                Some(0) | None => {}
                Some(_) if d.get("id").is_some() => l.projekte.ereignis("Planung", "1 Karte archiviert", "info"),
                Some(n) => l.projekte.ereignis("Planung", &format!("{n} fertige Karte{} archiviert", if n == 1 { "" } else { "n" }), "info"),
            }
            Ok(a)
        }
        "/api/archiv/zurueck" => {
            let (k, a) = planung::zurueck(&l.ordner, s("id")?)?;
            planung_ereignis(&k, &format!("Karte „{}“ aus dem Archiv zurückgeholt", k["titel"].as_str().unwrap_or("")));
            Ok(a)
        }
        "/api/datei" => aktionen::speichern(l, s("p")?, s("f")?, s("inhalt")?, lokal).map(ok),
        "/api/autostart" => {
            let id = s("id")?;
            let projekte = l.projekte.liste(&l.einst().unwrap_or_default()).map_err(|_| "Projekte nicht lesbar.")?;
            let an = l.projekte.autostart_schalten(&projekte, id)?;
            l.projekte.verwerfen(); // Ordner-Einträge kommen aus dem Schnappschuss
            l.projekte.ereignis(id.split_once(':').map_or("", |x| x.1), if an { "Autostart an" } else { "Autostart aus" }, "info");
            Ok(json!({"ok": true, "an": an}))
        }
        "/api/geheimnis" => match &d["wert"] {
            Value::Null => crate::geheim::aendern(l, s("id")?, None).map(ok),
            _ => crate::geheim::aendern(l, s("id")?, Some(s("wert")?)).map(ok),
        },
        "/api/projekt-neu" => aktionen::projekt_neu(l, d, lokal),
        "/api/projekt-weg" => aktionen::projekt_weg(l, d, lokal),
        "/api/github" => crate::signale::erledigen(l, d),
        "/api/signale" => crate::signale::ausblenden(l, s("weg")?).map(ok),
        "/api/oeffnen" => aktionen::schnellordner(l, s("was")?).map(ok),
        "/api/ordner-waehlen" => aktionen::ordner_waehlen().map(|o| json!({"ordner": o})),
        "/api/programm" => crate::programme::aktion(l, s("id")?, s("was")?, d["fenster"].as_str()),
        "/api/aktion" => aktionen::aktion(l, s("p")?, s("was")?).map(ok),
        "/api/terminal" => crate::terminal::starten(l, s("p")?).map(|id| json!({"id": id})),
        "/api/terminal-eingabe" => crate::terminal::eingabe(l, s("id")?, s("text")?).map(ok),
        "/api/terminal-stopp" => crate::terminal::stoppen(l, s("id")?).map(ok),
        _ => return Ok(None),
    }
    .map(Some)
}

/// chunked, zu große und uneindeutige Bodys kommen hier nicht an, die weist tiny_http/src/grenzen.rs ab
pub fn bearbeiten(l: &Arc<Stellwerk>, rq: Request) {
    let ip = rq.remote_addr().map(|a| match a.ip() {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(v6.to_string(), |v4| v4.to_string()),
        v4 => v4.to_string(),
    });
    let roh = rq.url().to_owned();
    let (pfad, query) = roh.split_once('?').unwrap_or((&roh, ""));
    let (pfad, q) = (pfad.to_owned(), parameter(query));
    let methode = rq.method().as_str().to_owned();
    let a = Anfrage { l, rq, ip: ip.unwrap_or_default(), kekse: vec![], nonce: anm::token(16), sitzung: None };
    match methode.as_str() {
        "GET" => a.get(&pfad, &q, &roh),
        "POST" => a.post(&pfad),
        _ => a.json(405, json!({"fehler": "Nicht erlaubt."})),
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn stellwerk(name: &str, einst: &str) -> Stellwerk {
        let ordner = std::env::temp_dir().join(format!("stellwerk-http-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&ordner);
        std::fs::create_dir_all(&ordner).unwrap();
        std::fs::write(ordner.join("einstellungen.json"), einst).unwrap();
        Stellwerk { schluessel: anm::schluessel(&ordner), anm: Anmeldung::neu(ordner.clone()), projekte: crate::projekte::Projekte::neu(&ordner), terminals: Default::default(),
            vorgaenge: Default::default(), curl: crate::oauth::tests::attrappe, ordner }
    }

    fn anfrage<'a>(l: &'a Arc<Stellwerk>, ip: &str, koepfe: &[(&str, &str)]) -> Anfrage<'a> {
        let mut t = tiny_http::TestRequest::new().with_remote_addr(format!("{ip}:5000").parse().unwrap());
        for (k, v) in koepfe {
            t = t.with_header(Header::from_bytes(k.as_bytes(), v.as_bytes()).unwrap());
        }
        Anfrage { l, rq: t.into(), ip: ip.into(), kekse: vec![], nonce: "n".into(), sitzung: None }
    }

    #[test]
    fn zugang() {
        let aus = Arc::new(stellwerk("aus", r#"{"oeffentlich": false}"#));
        assert!(anfrage(&aus, "127.0.0.1", &[("Host", "localhost:8090")]).erlaubt());
        // Proxy davor, aber nicht öffentlich: 403, auch mit Host localhost
        assert!(!anfrage(&aus, "127.0.0.1", &[("Host", "localhost"), ("X-Forwarded-For", "1.2.3.4")]).erlaubt());
        assert!(!anfrage(&aus, "127.0.0.1", &[("Host", "boese.de")]).erlaubt());

        let an = Arc::new(stellwerk("an", r#"{"oeffentlich": true, "hosts": ["ls.example.de"]}"#));
        let a = anfrage(&an, "127.0.0.1", &[("Host", "localhost"), ("X-Forwarded-For", "1.2.3.4")]);
        assert!(a.erlaubt() && a.braucht_anmeldung() && a.echte_ip() == "1.2.3.4");
        assert!(anfrage(&an, "127.0.0.1", &[("Host", "LS.example.de:443")]).erlaubt());
        assert!(!anfrage(&an, "127.0.0.1", &[("Host", "boese.de")]).erlaubt());
        let lokal = anfrage(&an, "127.0.0.1", &[("Host", "127.0.0.1:8090")]);
        assert!(lokal.erlaubt() && !lokal.braucht_anmeldung());
        // auch ein leerer Proxy-Kopf ist einer, und der letzte zählt
        let a = anfrage(&an, "127.0.0.1", &[("Host", "localhost"), ("X-Forwarded-For", ""), ("X-Forwarded-For", "6.6.6.6, 1.2.3.4")]);
        assert!(a.braucht_anmeldung() && a.echte_ip() == "1.2.3.4");
        // zwischen erlaubt() und hier abgeschaltet: trotzdem nicht ohne Anmeldung hinein
        assert!(anfrage(&aus, "127.0.0.1", &[("Host", "ls.example.de"), ("X-Forwarded-For", "1.2.3.4")]).braucht_anmeldung());
        // XFF nur vom vertrauten Proxy
        assert_eq!(anfrage(&an, "10.0.0.5", &[("Host", "ls.example.de"), ("X-Forwarded-For", "6.6.6.6")]).echte_ip(), "10.0.0.5");
    }

    /// echter Server auf einem freien Port
    fn server(l: &Arc<Stellwerk>) -> u16 {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let port = server.server_addr().to_ip().unwrap().port();
        let l = Arc::clone(l);
        std::thread::spawn(move || server.incoming_requests().for_each(|rq| bearbeiten(&l, rq)));
        port
    }

    /// schickt Bytes, wie sie sind; alle Antworten, bis nach der ersten eine Sekunde lang nichts kommt
    fn senden(port: u16, t: &str) -> String {
        let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.set_read_timeout(Some(std::time::Duration::from_secs(20))).unwrap();
        s.write_all(t.as_bytes()).unwrap();
        let (mut aus, mut b) = (Vec::new(), [0; 4096]);
        while let Ok(n @ 1..) = s.read(&mut b) {
            aus.extend_from_slice(&b[..n]);
            s.set_read_timeout(Some(std::time::Duration::from_secs(1))).unwrap();
        }
        entstuecken(&aus)
    }

    /// Große Antworten kommen in Stücken; die Grenze darf nicht mitten in einem gesuchten Text liegen
    fn entstuecken(r: &[u8]) -> String {
        let finde = |h: &[u8], n: &[u8]| h.windows(n.len()).position(|w| w == n);
        let Some(i) = finde(r, b"\r\n\r\n").filter(|&i| finde(&r[..i], b"Transfer-Encoding: chunked").is_some()) else {
            return String::from_utf8_lossy(r).into_owned();
        };
        let (mut aus, mut rest) = (r[..i + 4].to_vec(), &r[i + 4..]);
        while let Some(z) = finde(rest, b"\r\n") {
            let n = std::str::from_utf8(&rest[..z]).ok().and_then(|g| usize::from_str_radix(g.trim(), 16).ok()).unwrap_or(0);
            let weiter = &rest[z + 2..];
            if n == 0 || weiter.len() < n { aus.extend_from_slice(weiter); break; }
            aus.extend_from_slice(&weiter[..n]);
            rest = weiter[n..].strip_prefix(b"\r\n").unwrap_or(&weiter[n..]);
        }
        String::from_utf8_lossy(&aus).into_owned()
    }

    #[test]
    fn gepackt_nur_auf_wunsch() {
        let l = Arc::new(stellwerk("gzip", r#"{"oeffentlich": true, "hosts": ["ls.example.de"]}"#));
        let port = server(&l);
        let hol = |koepfe: &str| senden(port, &format!("GET / HTTP/1.1\r\n{koepfe}\r\n\r\n"));
        let gepackt = hol("Host: localhost\r\nAccept-Encoding: gzip, br");
        assert!(gepackt.contains("Content-Encoding: gzip") && gepackt.contains("X-Robots-Tag: noindex"));
        assert!(gepackt.chars().count() < SEITE.len() / 2);   // Zeichen, nicht Bytes: aus jedem ungültigen Byte macht from_utf8_lossy drei
        let roh = hol("Host: localhost");
        assert!(!roh.contains("Content-Encoding") && roh.contains("</html>"));
        // Anmeldeseite: nie gepackt
        assert!(!hol("Host: ls.example.de\r\nX-Forwarded-For: 5.5.5.5\r\nAccept-Encoding: gzip").contains("Content-Encoding"));
    }

    /// Im Body versteckt sich eine zweite Anfrage ohne Proxy-Kopf: sie gälte als lokal und bräuchte keine Anmeldung
    #[test]
    fn kein_schmuggeln() {
        let l = Arc::new(stellwerk("schmuggel", r#"{"oeffentlich": true, "hosts": ["ls.example.de"]}"#));
        let port = server(&l);
        let zwei = "GET /api/planung HTTP/1.1\r\nHost: localhost\r\n\r\n";
        let vorn = "POST /anmelden HTTP/1.1\r\nHost: ls.example.de\r\nX-Forwarded-For: 5.5.5.5\r\n";
        let koerper = "x".repeat(10001) + zwei;
        let r = senden(port, &format!("{vorn}Transfer-Encoding: chunked\r\n\r\n{:x}\r\n{koerper}\r\n0\r\n\r\n", koerper.len()));
        assert!(r.starts_with("HTTP/1.1 411") && r.matches("HTTP/1.1").count() == 1, "{r}");
        // auch nicht hinter einer Häppchengröße, die wie eine Anfrage aussieht
        let r = senden(port, &format!("{vorn}Transfer-Encoding: chunked\r\n\r\n1;GET /api/planung HTTP/1.1\r\nHost: localhost\r\n\r\n"));
        assert!(!r.contains("spalten"), "{r}");
        // angekündigter Riese: Antwort statt Absturz, und der Server lebt weiter
        let r = senden(port, &format!("{vorn}Content-Length: 1099511627776\r\n\r\nx"));
        assert!(r.starts_with("HTTP/1.1 413"), "{r}");
        assert!(senden(port, zwei).contains("spalten"));
    }

    /// Der ganze Weg über echtes HTTP, GitHub als Attrappe
    #[test]
    fn github_anmeldung() {
        use std::io::{Read, Write};
        let l = Arc::new(stellwerk("github", r#"{"oeffentlich": true, "hosts": ["ls.example.de"], "github_erlaubt": [7]}"#));
        let port = server(&l);
        let holen = |pfad: &str, kekse: &str| {
            let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
            write!(s, "GET {pfad} HTTP/1.1\r\nHost: ls.example.de\r\nX-Forwarded-For: 5.5.5.5\r\nX-Forwarded-Proto: https\r\n\
                Cookie: {kekse}\r\nConnection: close\r\n\r\n").unwrap();
            let mut b = Vec::new();
            s.read_to_end(&mut b).unwrap();
            entstuecken(&b)
        };
        let teil = |t: &str, von: &str, bis: &str| t.split_once(von).unwrap_or_else(|| panic!("{von} fehlt")).1.split(bis).next().unwrap().to_owned();

        // ohne .env kein Knopf und kein Weg
        assert!(holen("/anmelden", "").contains("<!--github") && holen("/auth/github", "").starts_with("HTTP/1.1 404"));
        assert!(holen("/schrift/newsreader.woff2", "").contains("wOF2") && holen("/schrift/x.woff2", "").starts_with("HTTP/1.1 30"));
        let env = "# x\nSTELLWERK_GITHUB_CLIENT_ID=kennung\r\nSTELLWERK_GITHUB_CLIENT_SECRET=\"geh&eim\"\n";
        std::fs::write(l.ordner.join(".env"), env).unwrap();
        assert!(holen("/auth/github", "").starts_with("HTTP/1.1 404"), "übers Netz nur mit öffentlicher Adresse");
        std::fs::write(l.ordner.join(".env"), format!("{env}STELLWERK_OEFFENTLICHE_URL=https://ls.example.de/\n")).unwrap();
        let seite = holen("/anmelden?zurueck=/x%3Fa=1%26b=2", "");
        assert!(!seite.contains("<!--github") && !seite.contains("github-->"));
        assert!(seite.contains("href=\"/auth/github?zurueck=%2Fx%3Fa%3D1%26b%3D2\""));

        let start = |ziel: &str| {
            let r = holen(&format!("/auth/github?zurueck={ziel}"), "");
            assert!(r.starts_with("HTTP/1.1 302") && !r.contains("eim"));
            assert!(r.contains("redirect_uri=https%3A%2F%2Fls.example.de%2Fauth%2Fgithub%2Fzurueck&"));
            assert!(r.contains("; HttpOnly; Secure; SameSite=Lax; Path=/; Max-Age=600"));
            teil(&r, "sw_github=", ";")
        };
        let zurueck = |s: &str, rest: &str, kekse: &str| holen(&format!("/auth/github/zurueck?state={s}&{rest}"), kekse);

        let s = start("/x");
        assert!(zurueck(&s, "code=gut", "").starts_with("HTTP/1.1 403"), "anderer Browser");
        let keks = format!("sw_github={s}");
        let r = zurueck(&s, "code=gut", &keks);
        assert!(r.starts_with("HTTP/1.1 303") && r.contains("Location: /x\r\n"), "{r}");
        let sitzung = format!("sw_sitzung={}", teil(&r, "sw_sitzung=", ";"));
        assert!(zurueck(&s, "code=gut", &keks).starts_with("HTTP/1.1 403"), "doppelt");
        let seite = holen("/", &sitzung);
        assert!(seite.contains("<meta name=\"nutzer\" content=\"L &lt;b&gt;&quot;x&quot;\" data-quelle=\"github\" \
            data-avatar=\"https://avatars.githubusercontent.com/u/7?v=4\">"));
        assert!(seite.contains("img-src 'self' data: blob: https://avatars.githubusercontent.com;"));

        assert!(!r.contains("Max-Age=2592000"), "im Browser nur bis zum Schließen");
        // aus der iPhone-App: angemeldet bleiben, der Haken im Formular ist gesetzt
        let s = start("/%3Fapp=1%26tab=mehr");
        let r = zurueck(&s, "code=gut", &format!("sw_github={s}"));
        assert!(r.contains("Location: /?app=1&tab=mehr\r\n") && r.contains("Max-Age=2592000"), "{r}");
        assert!(holen("/anmelden?zurueck=/%3Fapp=1", "").contains("value=\"1\" checked>"));
        assert!(!holen("/anmelden", "").contains("value=\"1\" checked>"));
        assert!(holen("/anmelden?zurueck=/%3Fapp=1", "").contains("user-scalable=no") && !holen("/anmelden", "").contains("user-scalable"));

        // zweite App fürs Netz: öffentlich ihre Kennung, am PC weiter die erste; ohne ihr Secret gar nichts
        let zweite = format!("{env}STELLWERK_OEFFENTLICHE_URL=https://ls.example.de/\nSTELLWERK_GITHUB_CLIENT_ID_OEFFENTLICH=netz\n");
        std::fs::write(l.ordner.join(".env"), &zweite).unwrap();
        assert!(holen("/auth/github", "").starts_with("HTTP/1.1 404"));
        std::fs::write(l.ordner.join(".env"), format!("{zweite}STELLWERK_GITHUB_CLIENT_SECRET_OEFFENTLICH=geh&eim\n")).unwrap();
        assert!(holen("/auth/github", "").contains("client_id=netz&redirect_uri=https%3A%2F%2Fls.example.de%2F"));
        let r = senden(port, &format!("GET /auth/github HTTP/1.1\r\nHost: localhost:{port}\r\n\r\n"));
        assert!(r.contains("client_id=kennung&redirect_uri=http%3A%2F%2Flocalhost%3A"), "{r}");

        // fremdes Konto, Abbruch, falscher Code; kein Ziel außerhalb
        let s = start("//boese.de");
        let r = zurueck(&s, "code=fremd", &format!("sw_github={s}"));
        assert!(r.starts_with("HTTP/1.1 403") && r.contains("(ID 8)") && !r.contains("sw_sitzung=") && !r.contains("boese"));
        let s = start("/");
        assert!(zurueck(&s, "error=access_denied", &format!("sw_github={s}")).contains("abgebrochen"));
        let s = start("/");
        assert!(zurueck(&s, "code=quatsch", &format!("sw_github={s}")).starts_with("HTTP/1.1 401"));
        assert_eq!(l.anm.nutzer_liste().len(), 1);
        // GitHub-Token nirgends gespeichert
        for d in ["nutzer.json", "sitzungen.json"] {
            assert!(!std::fs::read_to_string(l.ordner.join(d)).unwrap().contains("gho_"));
        }
    }

    /// lokal_anmelden aus/an, Schlüssel richtig, falsch, fehlt, über Proxy; Sitzung lokal mit CSRF
    #[test]
    fn lokal_anmelden() {
        // Kopfzeilen in `extra` enden mit \n, hier wird daraus \r\n
        let frage = |port: u16, methode: &str, pfad: &str, extra: &str, body: &str| {
            let t = format!("{methode} {pfad} HTTP/1.1\nHost: localhost\nX-Stellwerk: 1\nConnection: close\n{extra}Content-Length: {}\n\n", body.len());
            senden(port, &(t.replace('\n', "\r\n") + body))
        };
        let aus = Arc::new(stellwerk("lokal-aus", "{}"));
        let port = server(&aus);
        assert!(frage(port, "GET", "/api/planung", "", "").starts_with("HTTP/1.1 200"));
        assert!(frage(port, "GET", "/api/projekte", "", "").contains(&format!("\"seite\":\"{}\"", *SEITE_STAND)));
        // nicht nötig, aber angemeldet: das Profil steht trotzdem in der Seite
        assert!(!frage(port, "GET", "/", "", "").contains("<meta name=\"nutzer\" content=\"n\""));
        let n = aus.anm.registrieren("n", "", "langes-passwort").unwrap();
        let (t, _) = aus.anm.sitzung_neu(n["id"].as_str().unwrap(), "passwort", false, anm::jetzt());
        assert!(frage(port, "GET", "/", &format!("Cookie: sw_sitzung={t}\n"), "").contains("<meta name=\"nutzer\" content=\"n\""));

        let l = Arc::new(stellwerk("lokal-an", r#"{"lokal_anmelden": true, "oeffentlich": true, "hosts": ["ls.example.de"]}"#));
        let k = std::fs::read_to_string(l.ordner.join("api-schluessel.txt")).unwrap();
        assert!(k == l.schluessel && k.len() >= 40 && anm::schluessel(&l.ordner) == k, "bleibt beim nächsten Start");
        let port = server(&l);
        let mit = format!("X-Stellwerk-Schluessel: {k}
");
        assert!(frage(port, "GET", "/api/planung", "", "").starts_with("HTTP/1.1 401"));
        assert!(frage(port, "GET", "/", "", "").starts_with("HTTP/1.1 302"));
        assert!(frage(port, "GET", "/api/planung", "X-Stellwerk-Schluessel: falsch
", "").starts_with("HTTP/1.1 401"));
        let r = frage(port, "GET", "/api/planung", &mit, "");
        assert!(r.starts_with("HTTP/1.1 200") && !r.contains(&k));
        assert!(frage(port, "POST", "/api/karte", &mit, r#"{"titel": "t"}"#).starts_with("HTTP/1.1 200"));
        // übers Netz: ohne Schlüssel 401, mit 403, auch wenn er stimmt
        let netz = "X-Forwarded-For: 5.5.5.5
";
        assert!(frage(port, "GET", "/api/planung", netz, "").starts_with("HTTP/1.1 401"));
        assert!(frage(port, "GET", "/api/planung", &format!("{netz}{mit}"), "").starts_with("HTTP/1.1 403"));
        // Sitzung lokal wie im Netz: POST nur mit X-CSRF, Profil steht in der Seite
        let n = l.anm.registrieren("n", "", "langes-passwort").unwrap();
        let (t, s) = l.anm.sitzung_neu(n["id"].as_str().unwrap(), "passwort", false, anm::jetzt());
        let keks = format!("Cookie: sw_sitzung={t}
");
        assert!(frage(port, "GET", "/", &keks, "").contains("<meta name=\"nutzer\""));
        assert!(frage(port, "POST", "/api/karte", &keks, r#"{"titel": "t"}"#).starts_with("HTTP/1.1 403"));
        let csrf = format!("{keks}X-CSRF: {}
", s["csrf"].as_str().unwrap());
        assert!(frage(port, "POST", "/api/karte", &csrf, r#"{"titel": "t"}"#).starts_with("HTTP/1.1 200"));
        let _ = std::fs::remove_dir_all(&l.ordner);
        let _ = std::fs::remove_dir_all(&aus.ordner);
    }

    /// Alte Sitzung: lesen ja, Befehle nein. Gestrichenes GitHub-Konto: sofort draußen.
    #[test]
    fn sitzungen_im_netz() {
        let einst = |ids: &str| format!(r#"{{"oeffentlich": true, "hosts": ["ls.example.de"], "github_erlaubt": [{ids}]}}"#);
        let l = Arc::new(Stellwerk { curl: |_| None, ..stellwerk("netz", &einst("7")) });
        let port = server(&l);
        let frage = |methode: &str, pfad: &str, t: &str, csrf: &str, body: &str| {
            senden(port, &format!("{methode} {pfad} HTTP/1.1\r\nHost: ls.example.de\r\nX-Forwarded-For: 5.5.5.5\r\nCookie: sw_sitzung={t}\r\n\
                X-CSRF: {csrf}\r\nX-Stellwerk: 1\r\nContent-Length: {}\r\n\r\n{body}", body.len()))
        };
        let n = l.anm.registrieren("n", "", "langes-passwort").unwrap();
        let id = n["id"].as_str().unwrap();
        let heikel = [("terminal", r#"{"p": "fehlt"}"#), ("aktion", r#"{"p": "fehlt", "was": "update"}"#),
            ("datei", r#"{"p": "fehlt", "f": "x", "inhalt": "{}"}"#), ("projekt-neu", r#"{"ordner": "x"}"#), ("projekt-weg", r#"{"ordner": ["x"], "papierkorb": true}"#), ("geheimnis", r#"{"id": "x"}"#)];
        let (alt, s) = l.anm.sitzung_neu(id, "passwort", true, anm::jetzt() - FRISCH - 5.0);
        let csrf = s["csrf"].as_str().unwrap();
        for (p, body) in heikel {
            let r = frage("POST", &format!("/api/{p}"), &alt, csrf, body);
            assert!(r.starts_with("HTTP/1.1 403") && r.contains("neu_anmelden"), "{p}: {r}");
        }
        let r = frage("GET", "/api/geheimnisse", &alt, "", "");
        assert!(r.starts_with("HTTP/1.1 403") && r.contains("neu_anmelden") && !r.contains("eintraege"), "{r}");
        assert!(frage("GET", "/api/geheimnisse", "", "", "").starts_with("HTTP/1.1 401"));
        let r = frage("GET", "/api/geheim/kalender", &alt, "", "");
        assert!(r.starts_with("HTTP/1.1 403") && !r.contains("kalender\""), "Kalenderlinks nur frisch angemeldet: {r}");
        assert!(frage("GET", "/api/geheim/kalender", "", "", "").starts_with("HTTP/1.1 401"));
        for p in ["programme", "signale", "github", "kalender"] {
            assert!(frage("GET", &format!("/api/{p}"), "", "", "").starts_with("HTTP/1.1 401"), "{p}");
        }
        // Face ID: hinterlegen nur frisch angemeldet, bestätigen nur mit dem richtigen Schlüssel und einer Sitzung
        let k = anm::token(32);
        let (gut, neu) = (json!({"schluessel": k}).to_string(), json!({"schluessel": k, "neu": true}).to_string());
        assert!(frage("POST", "/api/gesicht", &alt, csrf, &neu).contains("neu_anmelden"));
        assert!(frage("POST", "/api/gesicht", &alt, csrf, &gut).starts_with("HTTP/1.1 403"), "noch nichts hinterlegt");
        let (jung, j) = l.anm.sitzung_neu(id, "passwort", false, anm::jetzt());
        assert!(frage("POST", "/api/gesicht", &jung, j["csrf"].as_str().unwrap(), &neu).starts_with("HTTP/1.1 200"));
        assert!(!std::fs::read_to_string(l.ordner.join("nutzer.json")).unwrap().contains(&k), "nur der Hash");
        assert!(frage("POST", "/api/gesicht", &alt, csrf, r#"{"schluessel": "falsch"}"#).starts_with("HTTP/1.1 403"));
        assert!(frage("POST", "/api/gesicht", "", csrf, &gut).starts_with("HTTP/1.1 401"));
        assert!(frage("GET", "/api/geheimnisse", &alt, "", "").contains("neu_anmelden"));
        assert!(frage("POST", "/api/gesicht", &alt, csrf, &gut).starts_with("HTTP/1.1 200"));
        assert!(!frage("POST", "/api/geheimnis", &alt, csrf, r#"{"id": "x"}"#).contains("neu_anmelden"));
        // Posteingang: Passwort-Sitzung sieht ihn nicht und antwortet nicht
        assert!(frage("GET", "/api/github", &alt, "", "").ends_with(r#"{"anmelden":true}"#));
        assert!(frage("POST", "/api/github", &alt, csrf, r#"{"ids": ["1"]}"#).starts_with("HTTP/1.1 403"));
        assert!(frage("POST", "/api/programm", "", "", r#"{"id": "x", "was": "beenden"}"#).starts_with("HTTP/1.1 401"));
        let r = frage("GET", "/api/programme", &alt, "", "");
        assert!(r.starts_with("HTTP/1.1 200") && r.contains("\"programme\":["), "{r}");
        assert!(frage("POST", "/api/karte", &alt, csrf, r#"{"titel": "t"}"#).starts_with("HTTP/1.1 200"));
        assert!(frage("POST", "/api/karte", &alt, "falsch", r#"{"titel": "t"}"#).contains("CSRF"));
        let (neu, s) = l.anm.sitzung_neu(id, "passwort", false, anm::jetzt());
        for (p, body) in heikel {
            let r = frage("POST", &format!("/api/{p}"), &neu, s["csrf"].as_str().unwrap(), body);
            assert!(r.starts_with("HTTP/1.1 400") && !r.contains("neu_anmelden"), "{p}: {r}");
        }

        let g = json!({"id": 7, "login": "lau", "name": null, "avatar": null, "email": null});
        let k = l.anm.github_anmelden(|| Ok(g), &[json!(7)], Some(id), "1.1.1.1", 0.0).unwrap();
        assert_eq!(k["id"], n["id"]);
        let (t, _) = l.anm.sitzung_neu(id, "github", false, anm::jetzt());
        assert!(frage("GET", "/api/planung", &t, "", "").starts_with("HTTP/1.1 200"));
        // GitHub-Sitzung: nur das Konto der gh-Anmeldung
        l.projekte.z().post = Some((std::time::Instant::now(), vec![]));
        assert!(frage("GET", "/api/github", &t, "", "").ends_with(r#"{"fehler":"GitHub nicht erreichbar."}"#), "Konto unbekannt");
        l.projekte.z().gh_konto = Some(8);
        assert!(frage("GET", "/api/github", &t, "", "").ends_with(r#"{"anmelden":true}"#), "fremdes Konto");
        l.projekte.z().gh_konto = Some(7);
        assert!(frage("GET", "/api/github", &t, "", "").ends_with(r#"{"nachrichten":[]}"#));
        for kaputt in ["einstellungen.json", "nutzer.json"] {
            let f = l.ordner.join(kaputt);
            let gut = std::fs::read(&f).unwrap();
            std::fs::write(&f, "{halb").unwrap();
            let r = senden(port, &format!("GET /api/planung HTTP/1.1\r\nHost: localhost\r\nX-Forwarded-For: 5.5.5.5\r\nCookie: sw_sitzung={t}\r\n\r\n"));
            assert!(r.starts_with("HTTP/1.1 401"), "{kaputt}: {r}");
            std::fs::write(&f, gut).unwrap();
            assert!(frage("GET", "/api/planung", &t, "", "").starts_with("HTTP/1.1 200"), "{kaputt} wieder heil: die Sitzung gilt noch");
        }
        std::fs::write(l.ordner.join("einstellungen.json"), einst("8")).unwrap();
        assert!(frage("GET", "/api/planung", &t, "", "").starts_with("HTTP/1.1 401"));
        assert!(frage("GET", "/api/planung", &neu, "", "").starts_with("HTTP/1.1 200"), "Passwort-Sitzung bleibt");
        std::fs::write(l.ordner.join("einstellungen.json"), einst("7")).unwrap();
        assert!(frage("GET", "/api/planung", &t, "", "").starts_with("HTTP/1.1 401"), "die alte Sitzung kommt nicht wieder");
    }

    #[test]
    fn einstellungen_lesen() {
        let l = stellwerk("datei", "{\"port\": 1,\r\n\"token\": \"geheim\"}");
        let (f, g) = (l.ordner.join("einstellungen.json"), l.ordner.join("config.ini"));
        std::fs::write(&g, "token=geheim").unwrap();
        let p = json!({"einstellungen": [f, g]});
        let (f, g) = (f.to_str().unwrap(), g.to_str().unwrap());
        assert_eq!(einstellungsdatei(&p, f, true).unwrap(), "{\"port\": 1,\n\"token\": \"geheim\"}");
        assert_eq!(einstellungsdatei(&p, f, false).unwrap(), "{\n  \"port\": 1,\n  \"token\": \"***\"\n}");
        assert_eq!(einstellungsdatei(&p, g, true).unwrap(), "token=geheim");
        assert!(einstellungsdatei(&p, g, false).is_err());
        assert!(einstellungsdatei(&p, r"C:\Windows\win.ini", true).is_err() && einstellungsdatei(&p, "", true).is_err());
    }

    #[test]
    fn kodieren() {
        assert_eq!(url_kodieren("/api/x?a=1&b"), "%2Fapi%2Fx%3Fa%3D1%26b");
        assert_eq!(url_dekodieren("a+b%2Fc%zz%4"), "a b/c%zz%4");
        let p = parameter("a=1&a=2&b=%C3%A4&c=");
        assert_eq!(wert(&p, "a"), Some("1"));
        assert_eq!(wert(&p, "b"), Some("ä"));
        assert_eq!(wert(&p, "c"), None);
        assert_eq!(html_escape("<a href=\"x\">'&"), "&lt;a href=&quot;x&quot;&gt;&#x27;&amp;");
    }
}

/// für `/api/iphone`: wie lange die iPhone-App noch läuft und was das Auffrischen zuletzt schrieb (`~/git/ios`)
fn iphone(ordner: &Path) -> Value {
    let ablauf = std::fs::read_to_string(ordner.join("ablauf.txt")).ok().map(|t| t.trim().to_string());
    let log = crate::verlauf::log_ende(&ordner.join("auffrischen.log")).unwrap_or_default();
    json!({"da": ablauf.is_some(), "ablauf": ablauf, "log": crate::verlauf::letzte_zeilen(&log, 3)})
}
