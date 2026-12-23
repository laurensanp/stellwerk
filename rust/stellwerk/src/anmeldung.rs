//! Anmeldung.
//!
//! Passwörter: scrypt (n=2^15, r=8, p=1, 16 Byte Salz), Format `scrypt$n$r$p$salz_b64$hash_b64` wie Python.
//! Sitzungen: nur SHA-256 (hex) des Tokens wird in `sitzungen.json` gespeichert.
//! Nutzer und Sitzung tragen `quelle` ("passwort" | "github"): womit das Konto angelegt, womit angemeldet wurde.
//! Fehlt das Feld (von Python angelegt), gilt "passwort".

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

pub const COOKIE: &str = "sw_sitzung";
pub const VOR_COOKIE: &str = "sw_vor";
const LEERLAUF: f64 = 12.0 * 3600.0;
pub const BLEIBEN: f64 = 30.0 * 86400.0;
/// Spätestens dann neu anmelden, auch wenn die Seite durchgehend offen ist: sonst gälte ein geklautes Cookie ewig
const LAENGSTENS: f64 = 7.0 * 86400.0;
const ROTIEREN: f64 = 86400.0;
const GNADE: f64 = 30.0;
const FREI_VERSUCHE: u32 = 5;
const SPERRE_MAX: f64 = 15.0 * 60.0;
const SCRYPT_LOG_N: u8 = 15;

pub fn jetzt() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs_f64()
}

/// Wie Pythons `secrets.token_urlsafe(n)`.
pub fn token(n: usize) -> String {
    URL_SAFE_NO_PAD.encode(zufall(n))
}

/// api-schluessel.txt im Ordner lesen, sonst zufällig anlegen. Nie ins Log.
pub fn schluessel(ordner: &Path) -> String {
    let datei = ordner.join("api-schluessel.txt");
    match std::fs::read_to_string(&datei) {
        Ok(t) if t.trim().len() >= 32 => t.trim().to_owned(),
        _ => {
            let k = token(32);
            if std::fs::write(&datei, &k).is_err() {
                crate::log("api-schluessel.txt nicht schreibbar, Skripte kommen bei lokal_anmelden nicht hinein.");
            }
            k
        }
    }
}

fn zufall(n: usize) -> Vec<u8> {
    let mut b = vec![0u8; n];
    getrandom::getrandom(&mut b).expect("Zufallsquelle");
    b
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Wofür die Bremse zählt: bei IPv6 das /64, darin hat ein einzelner Anschluss beliebig viele Adressen
pub fn netz(ip: &str) -> String {
    match ip.parse::<std::net::Ipv6Addr>() {
        Ok(v6) if v6.to_ipv4_mapped().is_none() => {
            let s = v6.segments();
            format!("{:x}:{:x}:{:x}:{:x}::/64", s[0], s[1], s[2], s[3])
        }
        _ => ip.to_owned(),
    }
}

/// Vergleich in konstanter Zeit (bei gleicher Länge), wie `hmac.compare_digest`.
pub fn gleich(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

// --- Passwort ------------------------------------------------------------------------------------------

fn scrypt_roh(pw: &str, salz: &[u8], n: u64, r: u32, p: u32) -> Option<Vec<u8>> {
    if !n.is_power_of_two() || n < 2 {
        return None;
    }
    let params = scrypt::Params::new(n.trailing_zeros() as u8, r, p, 32).ok()?;
    let mut aus = vec![0u8; 32];
    scrypt::scrypt(pw.as_bytes(), salz, &params, &mut aus).ok()?;
    Some(aus)
}

pub fn passwort_hash(pw: &str) -> String {
    let salz = zufall(16);
    let n = 1u64 << SCRYPT_LOG_N;
    let h = scrypt_roh(pw, &salz, n, 8, 1).expect("scrypt");
    format!("scrypt${n}$8$1${}${}", STANDARD.encode(&salz), STANDARD.encode(h))
}

pub fn passwort_pruefen(pw: &str, gespeichert: &str) -> bool {
    let t: Vec<&str> = gespeichert.split('$').collect();
    let [art, n, r, p, salz, h] = t[..] else { return false };
    if art != "scrypt" {
        return false;
    }
    // Obergrenzen gegen manipulierte Dateien (Speicher/Zeit), Python-Werte liegen weit darunter
    let (Ok(n), Ok(r), Ok(p)) = (n.parse::<u64>(), r.parse::<u32>(), p.parse::<u32>()) else { return false };
    if n > 1 << 20 || r > 32 || p > 16 {
        return false;
    }
    let (Ok(salz), Ok(h)) = (STANDARD.decode(salz), STANDARD.decode(h)) else { return false };
    scrypt_roh(pw, &salz, n, r, p).is_some_and(|x| gleich(&x, &h))
}

// --- Speicher ------------------------------------------------------------------------------------------

/// Alles, was die Anmeldung braucht: Ordner mit nutzer.json/sitzungen.json, Bremse im Speicher.
pub struct Anmeldung {
    ordner: PathBuf,
    sperre: Mutex<()>,
    fehler: Mutex<HashMap<String, (u32, f64)>>,
    /// (letzte Meldung, seitdem gezählt): Fehlversuche stehen höchstens einmal je Minute im Log
    gemeldet: Mutex<(f64, u32)>,
    attrappe: OnceLock<String>,
    /// Je Weg (Passwort, GitHub) nur ein Versuch gleichzeitig: sonst kämen parallele Anfragen an der Bremse vorbei,
    /// und jeder Versuch kostet 32 MB oder ein curl
    reihe: [Mutex<()>; 2],
}

#[derive(Debug)]
pub enum Fehler {
    /// falsche Angaben (immer dieselbe Meldung)
    Falsch(String),
    /// verboten (Registrierung zu, Bremse)
    Verboten(String),
    Warten(String),
}

impl Fehler {
    pub fn text(&self) -> &str {
        match self {
            Fehler::Falsch(t) | Fehler::Verboten(t) | Fehler::Warten(t) => t,
        }
    }
}

fn lesen(p: &Path, leer: Value) -> Value {
    std::fs::read_to_string(p).ok().and_then(|t| serde_json::from_str(t.trim_start_matches('\u{feff}')).ok()).unwrap_or(leer)
}

fn schreiben(p: &Path, d: &Value) {
    let _ = crate::pruefen::json_ersetzen(p, d);
}

pub fn sha(t: &str) -> String {
    hex(&Sha256::digest(t.as_bytes()))
}

impl Anmeldung {
    pub fn neu(ordner: PathBuf) -> Self {
        Anmeldung { ordner, sperre: Mutex::new(()), fehler: Mutex::new(HashMap::new()), gemeldet: Default::default(), attrappe: OnceLock::new(), reihe: Default::default() }
    }

    fn nutzer_datei(&self) -> PathBuf {
        self.ordner.join("nutzer.json")
    }
    fn sitzungen_datei(&self) -> PathBuf {
        self.ordner.join("sitzungen.json")
    }

    pub fn nutzer_liste(&self) -> Vec<Value> {
        match lesen(&self.nutzer_datei(), json!([])) {
            Value::Array(a) => a,
            _ => vec![],
        }
    }

    pub fn nutzer(&self, id: &str) -> Option<Value> {
        self.nutzer_liste().into_iter().find(|n| n["id"] == id)
    }

    pub fn registrierung_offen(&self) -> bool {
        // unlesbar ist nicht leer: sonst überschriebe eine Registrierung die Konten
        match std::fs::read_to_string(self.nutzer_datei()) {
            Err(e) => e.kind() == std::io::ErrorKind::NotFound,
            Ok(_) => lesen(&self.nutzer_datei(), Value::Null) == json!([]),
        }
    }

    /// Legt das erste Konto an. Danach ist die Registrierung zu (Einzelnutzer-Dashboard).
    pub fn registrieren(&self, name: &str, email: &str, pw: &str) -> Result<Value, Fehler> {
        let (name, email) = (name.trim(), email.trim());
        if name.is_empty() || pw.chars().count() < 10 {
            return Err(Fehler::Falsch("Name nötig, Passwort mindestens 10 Zeichen.".into()));
        }
        let _g = self.sperre.lock().unwrap();
        if !self.registrierung_offen() {
            return Err(Fehler::Verboten("Registrierung ist geschlossen.".into()));
        }
        let n = json!({"id": hex(&zufall(8)), "name": name, "email": email, "pw_hash": passwort_hash(pw),
            "quelle": "passwort", "github_id": null, "github_login": null, "anzeige": name, "avatar": null});
        schreiben(&self.nutzer_datei(), &json!([n.clone()]));
        Ok(n)
    }

    pub fn finde_nutzer(&self, name_oder_mail: &str) -> Option<Value> {
        let k = name_oder_mail.trim().to_lowercase();
        if k.is_empty() {
            return None;
        }
        self.nutzer_liste().into_iter().find(|n| {
            let f = |s| n.get(s).and_then(Value::as_str).unwrap_or("").to_lowercase();
            k == f("name") || k == f("email")
        })
    }

    // --- Bremse ---

    pub fn gesperrt_fuer(&self, schluessel: &[String], jetzt: f64) -> f64 {
        let f = self.fehler.lock().unwrap();
        schluessel.iter().map(|s| f.get(s).map_or(0.0, |x| x.1 - jetzt)).fold(0.0, f64::max)
    }

    pub fn fehlversuch(&self, schluessel: &[String], jetzt: f64) {
        {
            let mut g = self.gemeldet.lock().unwrap();
            g.1 += 1;
            if jetzt - g.0 >= 60.0 {
                crate::log(&format!("Anmeldung abgewiesen: {} seit der letzten Meldung, zuletzt {}", g.1, schluessel[0]));
                *g = (jetzt, 0);
            }
        }
        let mut f = self.fehler.lock().unwrap();
        for s in schluessel {
            let e = f.entry(s.clone()).or_insert((0, 0.0));
            e.0 += 1;
            if e.0 >= FREI_VERSUCHE {
                e.1 = jetzt + 2f64.powi((e.0 - FREI_VERSUCHE) as i32).min(SPERRE_MAX);
            }
        }
        // Speicher begrenzen: erst IPs ohne laufende Sperre weg, notfalls alle ohne laufende Sperre; Sperren bleiben
        if f.len() > 10000 {
            f.retain(|k, v| k.starts_with("konto:") || v.1 > jetzt);
        }
        if f.len() > 10000 {
            f.retain(|_, v| v.1 > jetzt);
        }
    }

    fn erfolg(&self, schluessel: &[String]) {
        let mut f = self.fehler.lock().unwrap();
        for s in schluessel {
            f.remove(s);
        }
    }

    fn bremse(&self, schluessel: &[String], jetzt: f64) -> Result<(), Fehler> {
        let warten = self.gesperrt_fuer(schluessel, jetzt);
        if warten > 0.0 {
            return Err(Fehler::Warten(format!("Zu viele Fehlversuche. Bitte {} s warten.", warten as u64 + 1)));
        }
        Ok(())
    }

    /// Gibt den Nutzer zurück; Fehlermeldung bei falschen Angaben immer gleich.
    pub fn anmelden(&self, name: &str, pw: &str, ip: &str, jetzt: f64) -> Result<Value, Fehler> {
        let schluessel = [format!("ip:{}", netz(ip)), format!("konto:{}", sha(&name.trim().to_lowercase()))];
        let _r = self.reihe[0].lock().unwrap();
        self.bremse(&schluessel, jetzt)?;
        let n = self.finde_nutzer(name);
        // Nur Konten mit Passwort; für unbekannte Namen trotzdem rechnen (kein Timing-Leck)
        let hash = n.as_ref().and_then(|n| n.get("pw_hash")).and_then(Value::as_str).map(str::to_owned);
        let ok = passwort_pruefen(pw, hash.as_deref().unwrap_or_else(|| self.attrappe.get_or_init(|| passwort_hash(&token(8)))));
        match n {
            Some(n) if ok && hash.is_some() => {
                self.erfolg(&schluessel);
                Ok(n)
            }
            _ => {
                self.fehlversuch(&schluessel, jetzt);
                Err(Fehler::Falsch("Name oder Passwort falsch.".into()))
            }
        }
    }

    /// Anmeldung mit dem GitHub-Konto aus `holen`. Hinein kommt nur, wessen ID in `erlaubt` steht.
    /// `angemeldet`: Nutzer der laufenden Sitzung, sein Konto wird verknüpft.
    pub fn github_anmelden(&self, holen: impl FnOnce() -> Result<Value, u16>, erlaubt: &[Value], angemeldet: Option<&str>,
        ip: &str, jetzt: f64) -> Result<Value, Fehler> {
        let schluessel = [format!("ip:{}", netz(ip))];
        let _r = self.reihe[1].lock().unwrap();
        self.bremse(&schluessel, jetzt)?;
        let r = holen()
            .map_err(|code| {
                crate::log(&format!("GitHub-Anmeldung ging nicht (Status {code})"));
                Fehler::Falsch("GitHub-Anmeldung ging nicht, bitte nochmal.".into())
            })
            .and_then(|g| self.github_konto(&g, erlaubt, angemeldet));
        match r {
            Ok(_) => self.erfolg(&schluessel),
            Err(_) => self.fehlversuch(&schluessel, jetzt),
        }
        r
    }

    /// Konto zur GitHub-ID; sonst das angemeldete oder das mit derselben bestätigten E-Mail verknüpfen; sonst ein neues.
    fn github_konto(&self, g: &Value, erlaubt: &[Value], angemeldet: Option<&str>) -> Result<Value, Fehler> {
        let id = &g["id"];
        // nur die feste ID zählt, Namen lassen sich ändern und neu vergeben
        if !id.is_u64() || !erlaubt.contains(id) {
            crate::log(&format!("GitHub-Konto {id} steht nicht in github_erlaubt"));
            return Err(Fehler::Verboten(format!("Dieses GitHub-Konto (ID {id}) ist nicht freigegeben.")));
        }
        let _g = self.sperre.lock().unwrap();
        let mut liste = self.nutzer_liste();
        if liste.is_empty() && self.nutzer_datei().exists() {
            return Err(Fehler::Verboten("nutzer.json ist nicht lesbar.".into())); // nicht überschreiben
        }
        let email = g["email"].as_str().unwrap_or("").to_lowercase();
        let frei = |f: &dyn Fn(&Value) -> bool| liste.iter().position(|n| n["github_id"].is_null() && f(n));
        let platz = liste.iter().position(|n| n["github_id"] == *id)
            .or_else(|| frei(&|n| angemeldet.is_some() && n["id"].as_str() == angemeldet))
            .or_else(|| frei(&|n| !email.is_empty() && n["email"].as_str().is_some_and(|e| e.to_lowercase() == email)));
        let platz = platz.unwrap_or_else(|| {
            let anzeige = g["name"].as_str().filter(|n| !n.trim().is_empty()).map_or(&g["login"], |_| &g["name"]);
            liste.push(json!({"id": hex(&zufall(8)), "name": g["login"], "email": "", "pw_hash": null, "quelle": "github", "anzeige": anzeige}));
            liste.len() - 1
        });
        let n = &mut liste[platz];
        n["github_id"] = id.clone();
        n["github_login"] = g["login"].clone();
        n["avatar"] = json!(g["avatar"].as_str().filter(|a| a.starts_with("https://avatars.githubusercontent.com/")));
        let n = n.clone();
        schreiben(&self.nutzer_datei(), &json!(liste));
        Ok(n)
    }

    // --- Sitzungen ---

    fn alle_sitzungen(&self) -> serde_json::Map<String, Value> {
        match lesen(&self.sitzungen_datei(), json!({})) {
            Value::Object(m) => m,
            _ => Default::default(),
        }
    }

    /// Neue Sitzung (neue ID bei jedem Login, keine Fixierung). Gibt (Token, Sitzung) zurück.
    pub fn sitzung_neu(&self, nutzer_id: &str, quelle: &str, bleiben: bool, jetzt: f64) -> (String, Value) {
        let t = token(32);
        let s = json!({"nutzer": nutzer_id, "quelle": quelle, "csrf": token(32), "bleiben": bleiben,
            "erstellt": jetzt, "zuletzt": jetzt, "gedreht": jetzt});
        let _g = self.sperre.lock().unwrap();
        let mut alle = self.alle_sitzungen();
        alle.retain(|_, v| !abgelaufen(v, jetzt));
        alle.insert(sha(&t), s.clone());
        schreiben(&self.sitzungen_datei(), &Value::Object(alle));
        (t, s)
    }

    /// (Sitzung, neues Token falls gedreht); None wenn ungültig.
    pub fn sitzung_pruefen(&self, token_: Option<&str>, jetzt: f64) -> Option<(Value, Option<String>)> {
        let token_ = token_.filter(|t| !t.is_empty())?;
        let _g = self.sperre.lock().unwrap();
        let mut alle = self.alle_sitzungen();
        let mut k = sha(token_);
        let mut gnade = false;
        let mut s = match alle.get(&k) {
            Some(s) => s.clone(),
            None => {
                // Gnadenfrist: altes Token gilt nach der Rotation noch kurz (parallele Abfragen mit dem alten Cookie)
                let (nk, ns) = alle.iter().find(|(_, v)| {
                    v.get("vorher").and_then(Value::as_str) == Some(k.as_str())
                        && v.get("vorher_bis").and_then(Value::as_f64).is_some_and(|b| jetzt <= b)
                })?;
                gnade = true;
                k = nk.clone();
                ns.clone()
            }
        };
        let nutzer = s.get("nutzer").and_then(Value::as_str).unwrap_or("");
        let konten = self.nutzer_liste();
        if abgelaufen(&s, jetzt) || !konten.iter().any(|n| n.get("id").and_then(Value::as_str) == Some(nutzer)) {
            // leer heißt auch: nutzer.json ist gerade nicht lesbar, dann bleibt die Sitzung für später
            if abgelaufen(&s, jetzt) || !konten.is_empty() {
                alle.remove(&k);
                schreiben(&self.sitzungen_datei(), &Value::Object(alle));
            }
            return None;
        }
        let zahl = |s: &Value, f: &str| s.get(f).and_then(Value::as_f64).unwrap_or(0.0);
        let mut neu = None;
        if !gnade && s.get("bleiben") == Some(&Value::Bool(true)) && jetzt - zahl(&s, "gedreht") > ROTIEREN {
            let t = token(32);
            alle.remove(&k);
            s["vorher"] = json!(k);
            s["vorher_bis"] = json!(jetzt + GNADE);
            k = sha(&t);
            s["gedreht"] = json!(jetzt);
            neu = Some(t);
        }
        if neu.is_some() || jetzt - zahl(&s, "zuletzt") > 60.0 {
            // nicht bei jeder Abfrage (alle 2,5 s) auf die Platte
            s["zuletzt"] = json!(jetzt);
            alle.insert(k, s.clone());
            schreiben(&self.sitzungen_datei(), &Value::Object(alle));
        }
        Some((s, neu))
    }

    /// Face ID: Die App legt einen Zufallsschlüssel in den Schlüsselbund des iPhones, heraus gibt ihn nur Face ID. Hier liegt nur sein SHA-256.
    /// shortcut: ein iPhone je Konto, das zuletzt eingerichtete gilt; eine Liste erst beim zweiten Gerät
    pub fn gesicht_merken(&self, nutzer_id: &str, schluessel: &str) -> Result<(), Fehler> {
        if !(40..=100).contains(&schluessel.len()) {
            return Err(Fehler::Falsch("Schlüssel ungültig.".into()));
        }
        let _g = self.sperre.lock().unwrap();
        let mut liste = self.nutzer_liste();
        let n = liste.iter_mut().find(|n| n["id"] == nutzer_id).ok_or(Fehler::Verboten("Konto fehlt.".into()))?;
        n["gesicht"] = json!(sha(schluessel));
        schreiben(&self.nutzer_datei(), &json!(liste));
        Ok(())
    }

    /// Der Schlüssel passt zum Konto der Sitzung: sie gilt wieder als eben angemeldet, läuft aber nicht länger als sonst.
    pub fn gesicht_pruefen(&self, token_: Option<&str>, schluessel: &str, ip: &str, jetzt: f64) -> Result<(), Fehler> {
        let bremse = [format!("ip:{}", netz(ip))];
        self.bremse(&bremse, jetzt)?;
        let (k, _g) = (sha(token_.unwrap_or("")), self.sperre.lock().unwrap());
        let mut alle = self.alle_sitzungen();
        let s = alle.iter_mut().find(|(x, v)| **x == k || v["vorher"] == k).map(|(_, v)| v);
        let soll = |s: &Value| self.nutzer_liste().iter().find(|n| n["id"] == s["nutzer"]).and_then(|n| n["gesicht"].as_str().map(str::to_owned));
        match s {
            Some(s) if soll(s).is_some_and(|h| gleich(h.as_bytes(), sha(schluessel).as_bytes())) => {
                s["bestaetigt"] = json!(jetzt);
                schreiben(&self.sitzungen_datei(), &Value::Object(alle));
                Ok(())
            }
            _ => {
                self.fehlversuch(&bremse, jetzt);
                Err(Fehler::Falsch("Face ID ist hier nicht eingerichtet. Bitte einmal neu anmelden.".into()))
            }
        }
    }

    pub fn abmelden(&self, token_: Option<&str>) {
        let _g = self.sperre.lock().unwrap();
        let mut alle = self.alle_sitzungen();
        let (k, vorher) = (sha(token_.unwrap_or("")), alle.len());
        // auch die Sitzung, die in derselben Anfrage ein neues Token bekommen hat
        alle.retain(|x, v| *x != k && v["vorher"] != k);
        if alle.len() != vorher {
            schreiben(&self.sitzungen_datei(), &Value::Object(alle));
        }
    }
}

fn abgelaufen(s: &Value, jetzt: f64) -> bool {
    let zuletzt = s.get("zuletzt").and_then(Value::as_f64).unwrap_or(0.0);
    let erstellt = s.get("erstellt").and_then(Value::as_f64).unwrap_or(0.0);
    let (leerlauf, laengstens) = if s.get("bleiben") == Some(&Value::Bool(true)) { (BLEIBEN, BLEIBEN) } else { (LEERLAUF, LAENGSTENS) };
    jetzt - zuletzt > leerlauf || jetzt - erstellt > laengstens
}

/// sicher = nur über https senden (hinter dem Proxy); auf http://localhost ohne.
pub fn cookie(t: &str, bleiben: bool, sicher: bool) -> String {
    let alter = if bleiben { format!("; Max-Age={}", BLEIBEN as u64) } else { String::new() };
    format!("{COOKIE}={t}; HttpOnly;{} SameSite=Lax; Path=/{alter}", if sicher { " Secure;" } else { "" })
}

pub fn cookie_weg(name: &str, sicher: bool) -> String {
    format!("{name}=; HttpOnly;{} SameSite=Lax; Path=/; Max-Age=0", if sicher { " Secure;" } else { "" })
}

pub fn csrf_gleich(erwartet: Option<&str>, bekommen: Option<&str>) -> bool {
    match (erwartet, bekommen) {
        (Some(a), Some(b)) if !a.is_empty() && !b.is_empty() => gleich(a.as_bytes(), b.as_bytes()),
        _ => false,
    }
}

/// Nur relative Pfade auf dieser Seite (kein Open Redirect).
pub fn sicheres_ziel(ziel: Option<&str>) -> String {
    let z = ziel.filter(|z| !z.is_empty()).unwrap_or("/");
    if !z.starts_with('/') || z.starts_with("//") || z.contains('\\') || z.chars().any(|c| (c as u32) < 32) {
        return "/".into();
    }
    z.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ordner(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("stellwerk-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn hash_aus_python_passt() {
        // erzeugt mit anmeldung.passwort_hash('geheimes-passwort-1')
        let h = "scrypt$32768$8$1$oF5c2/bQHfPKD/STFXozGg==$KNaEZvlgT+dDr9dkOKfOwWMZUA75gKjqxR7joeKvFjY=";
        assert!(passwort_pruefen("geheimes-passwort-1", h));
        assert!(!passwort_pruefen("geheimes-passwort-2", h));
        assert!(!passwort_pruefen("x", "kaputt"));
        assert!(!passwort_pruefen("x", "scrypt$99999999999$8$1$AA==$AA=="));
        let eigen = passwort_hash("abc");
        assert!(passwort_pruefen("abc", &eigen) && !passwort_pruefen("abd", &eigen));
    }

    #[test]
    fn ziel_und_csrf() {
        assert_eq!(sicheres_ziel(Some("/x?y=1")), "/x?y=1");
        for b in ["//boese.de", "https://boese.de", "/\\boese", "/a\nb", ""] {
            assert_eq!(sicheres_ziel(Some(b)), "/");
        }
        assert!(csrf_gleich(Some("ab"), Some("ab")));
        assert!(!csrf_gleich(Some(""), Some("")) && !csrf_gleich(Some("ab"), None) && !csrf_gleich(Some("ab"), Some("ac")));
    }

    #[test]
    fn registrieren_anmelden_sitzung() {
        let a = Anmeldung::neu(ordner("ablauf"));
        assert!(a.registrierung_offen());
        assert!(matches!(a.registrieren("x", "", "kurz"), Err(Fehler::Falsch(_))));
        let n = a.registrieren("Erika", "l@x.de", "langes-passwort").unwrap();
        assert!(matches!(a.registrieren("b", "", "langes-passwort"), Err(Fehler::Verboten(_))));
        let t0 = 1_000_000.0;
        assert!(a.anmelden("L@X.DE", "langes-passwort", "1.2.3.4", t0).is_ok());
        assert!(matches!(a.anmelden("erika", "falsch", "1.2.3.4", t0), Err(Fehler::Falsch(_))));
        assert!(matches!(a.anmelden("niemand", "falsch", "1.2.3.4", t0), Err(Fehler::Falsch(_))));

        let id = n["id"].as_str().unwrap();
        let (t, s) = a.sitzung_neu(id, "passwort", false, t0);
        assert_eq!(a.sitzung_pruefen(Some(&t), t0 + 10.0).unwrap().0["csrf"], s["csrf"]);
        assert!(a.sitzung_pruefen(Some(&t), t0 + LEERLAUF + 100.0).is_none(), "Leerlauf");
        assert!(a.sitzung_pruefen(Some(&t), t0 + 10.0).is_none(), "abgelaufene wird gelöscht");

        let (t, _) = a.sitzung_neu(id, "passwort", true, t0);
        let (_, neu) = a.sitzung_pruefen(Some(&t), t0 + ROTIEREN + 1.0).unwrap();
        let neu = neu.expect("gedreht");
        let (_, wieder) = a.sitzung_pruefen(Some(&t), t0 + ROTIEREN + 20.0).expect("Gnadenfrist");
        assert!(wieder.is_none(), "keine zweite Rotation mit altem Token");
        assert!(a.sitzung_pruefen(Some(&t), t0 + ROTIEREN + 2.0 + GNADE).is_none(), "altes Token nach Frist tot");
        assert!(a.sitzung_pruefen(Some(&neu), t0 + ROTIEREN + 2.0).is_some());
        a.abmelden(Some(&neu));
        assert!(a.sitzung_pruefen(Some(&neu), t0 + ROTIEREN + 3.0).is_none());
        assert!(a.sitzung_pruefen(None, t0).is_none());

        let (t, _) = a.sitzung_neu(id, "passwort", true, t0);
        let neu = a.sitzung_pruefen(Some(&t), t0 + ROTIEREN + 1.0).unwrap().1.unwrap();
        a.abmelden(Some(&t));
        assert!(a.sitzung_pruefen(Some(&neu), t0 + ROTIEREN + 2.0).is_none(), "Abmelden trifft auch die gedrehte Sitzung");
    }

    #[test]
    fn github_konten() {
        let g = |id: u64, email: &str| json!({"id": id, "login": "lau", "name": null, "avatar": "https://boese.de/x", "email": email});
        let a = Anmeldung::neu(ordner("github"));
        let rein = |id, mail: &str, erlaubt: &[Value], wer: Option<&str>| a.github_anmelden(|| Ok(g(id, mail)), erlaubt, wer, "1.1.1.1", 0.0);
        let sieben = [json!(7)];
        // leere Liste, fremde ID, Name statt ID
        for e in [&[][..], &[json!(8)], &[json!("lau"), json!("7"), json!(null)]] {
            assert!(matches!(rein(7, "", e, None), Err(Fehler::Verboten(_))));
        }
        assert!(a.registrierung_offen(), "kein Konto angelegt");

        let n = a.registrieren("Erika", "L@x.de", "langes-passwort").unwrap();
        let gleiche = |r: Result<Value, Fehler>| assert_eq!(r.unwrap()["id"], n["id"]);
        // bestätigte E-Mail verknüpft, danach zählt nur noch die ID
        gleiche(rein(7, "l@X.de", &sieben, None));
        gleiche(rein(7, "neu@x.de", &sieben, None));
        let k = a.nutzer(n["id"].as_str().unwrap()).unwrap();
        assert!(k["github_id"] == 7 && k["avatar"].is_null() && k["anzeige"] == "Erika");
        gleiche(a.anmelden("Erika", "langes-passwort", "1.1.1.1", 0.0));
        // ein verknüpftes Konto übernimmt kein zweites GitHub-Konto, auch nicht aus der Sitzung heraus
        let zwei = rein(8, "l@x.de", &[json!(8)], n["id"].as_str()).unwrap();
        assert!(zwei["id"] != n["id"] && zwei["quelle"] == "github" && a.nutzer_liste().len() == 2);
        assert!(a.anmelden("lau", "", "2.2.2.2", 0.0).is_err(), "kein Passwort, kein Passwort-Login");

        // ohne gleiche E-Mail verknüpft nur die laufende Sitzung
        let a = Anmeldung::neu(ordner("github-sitzung"));
        let n = a.registrieren("Erika", "", "langes-passwort").unwrap();
        assert_eq!(a.github_anmelden(|| Ok(g(7, "")), &sieben, n["id"].as_str(), "1.1.1.1", 0.0).unwrap()["id"], n["id"]);

        // Bremse: nach fünf Fehlern wird GitHub nicht mehr gefragt
        for _ in 0..5 {
            assert!(matches!(a.github_anmelden(|| Err(401), &sieben, None, "3.3.3.3", 0.0), Err(Fehler::Falsch(_))));
        }
        assert!(matches!(a.github_anmelden(|| unreachable!(), &sieben, None, "3.3.3.3", 0.0), Err(Fehler::Warten(_))));

        // kaputte nutzer.json bleibt liegen
        std::fs::write(a.nutzer_datei(), "kaputt").unwrap();
        assert!(a.github_anmelden(|| Ok(g(7, "")), &sieben, None, "1.1.1.1", 0.0).is_err());
        assert!(!a.registrierung_offen() && a.registrieren("x", "", "langes-passwort").is_err());
        assert_eq!(std::fs::read_to_string(a.nutzer_datei()).unwrap(), "kaputt");
    }

    #[test]
    fn offene_seite_haelt_die_sitzung_nicht_ewig() {
        let a = Anmeldung::neu(ordner("laengstens"));
        let n = a.registrieren("n", "", "langes-passwort").unwrap();
        let t0 = 1e9;
        let (t, _) = a.sitzung_neu(n["id"].as_str().unwrap(), "github", false, t0);
        for i in 1..=14 {
            assert!(a.sitzung_pruefen(Some(&t), t0 + i as f64 * 43000.0).is_some(), "{i}");
        }
        assert!(a.sitzung_pruefen(Some(&t), t0 + LAENGSTENS + 1.0).is_none());
    }

    #[test]
    fn bremse() {
        let a = Anmeldung::neu(ordner("bremse"));
        a.registrieren("n", "", "langes-passwort").unwrap();
        let t0 = 5000.0;
        for _ in 0..5 {
            let _ = a.anmelden("n", "falsch", "9.9.9.9", t0);
        }
        assert!(matches!(a.anmelden("n", "langes-passwort", "9.9.9.9", t0), Err(Fehler::Warten(_))));
        assert!(a.anmelden("n", "langes-passwort", "9.9.9.9", t0 + 2.0).is_ok(), "nach 1 s frei, Erfolg setzt zurück");
        assert_eq!(a.gesperrt_fuer(&["ip:9.9.9.9".into()], t0 + 2.0), 0.0);

        assert_eq!(netz("2001:db8:1:2:3::4"), netz("2001:db8:1:2:ffff::9"));
        assert!(netz("2001:db8:1:2::1") != netz("2001:db8:1:3::1") && netz("1.2.3.4") == "1.2.3.4");

        // gleichzeitig geht es auch nicht öfter
        for _ in 0..4 {
            a.fehlversuch(&["ip:8.8.8.8".into()], t0);
        }
        let falsch = std::thread::scope(|s| {
            let f: Vec<_> = (0..3).map(|_| s.spawn(|| matches!(a.anmelden("x", "falsch", "8.8.8.8", t0), Err(Fehler::Falsch(_))))).collect();
            f.into_iter().map(|f| f.join().unwrap()).filter(|x| *x).count()
        });
        assert_eq!(falsch, 1);

        // Überlauf: alte IP-Einträge gehen, die Konto-Sperre bleibt
        for _ in 0..6 {
            a.fehlversuch(&["konto:n".into()], t0);
        }
        for i in 0..10001 {
            a.fehlversuch(&[format!("ip:{i}")], t0);
        }
        assert!(a.gesperrt_fuer(&["konto:n".into()], t0) > 0.0);
        assert!(a.fehler.lock().unwrap().len() < 100);
    }
}
