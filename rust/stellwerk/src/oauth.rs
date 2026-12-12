//! GitHub-Anmeldung: Authorization-Code-Flow mit `state` und PKCE.
//! Wer hinein darf, entscheidet `Anmeldung::github_anmelden`. Das GitHub-Token lebt nur in `nutzer_holen`.

use crate::anmeldung::{csrf_gleich, netz, token};
use crate::github::{Curl, antwort, api_anfrage};
use crate::http::url_kodieren;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::Mutex;

/// trägt den `state`: nur der Browser, der angefangen hat, kann ihn einlösen
pub const COOKIE: &str = "sw_github";
pub const GUELTIG: f64 = 600.0;
const OFFEN_MAX: usize = 1000;
/// Davon je Netz: sonst verdrängt einer allein die Anmeldung, die der Besitzer gerade begonnen hat
const OFFEN_JE_NETZ: usize = 10;

pub struct Vorgang {
    pub verifier: String,
    pub zurueck: String,
    bis: f64,
    netz: String,
}

/// Angefangene Anmeldungen nach `state`, nur im Speicher
#[derive(Default)]
pub struct Vorgaenge(Mutex<HashMap<String, Vorgang>>);

impl Vorgaenge {
    /// (state, verifier)
    pub fn neu(&self, zurueck: &str, ip: &str, jetzt: f64) -> (String, String) {
        let (state, verifier) = (token(32), token(32));
        let mut m = self.0.lock().unwrap();
        m.retain(|_, v| jetzt <= v.bis);
        // ohne Anmeldung erreichbar, deshalb begrenzt: der älteste weicht, zuerst aus demselben Netz
        let netz = netz(ip);
        let voll = m.values().filter(|v| v.netz == netz).count() >= OFFEN_JE_NETZ;
        if (voll || m.len() >= OFFEN_MAX)
            && let Some(k) = m.iter().filter(|(_, v)| !voll || v.netz == netz).min_by(|a, b| a.1.bis.total_cmp(&b.1.bis)).map(|(k, _)| k.clone())
        {
            m.remove(&k);
        }
        let zurueck = if zurueck.len() > 2000 { "/" } else { zurueck }.to_owned();
        m.insert(state.clone(), Vorgang { verifier: verifier.clone(), zurueck, bis: jetzt + GUELTIG, netz });
        (state, verifier)
    }

    /// Gilt genau einmal, zehn Minuten lang und nur im selben Browser
    pub fn einloesen(&self, state: Option<&str>, keks: Option<&str>, jetzt: f64) -> Option<Vorgang> {
        if !csrf_gleich(keks, state) {
            return None;
        }
        self.0.lock().unwrap().remove(state?).filter(|v| jetzt <= v.bis)
    }
}

fn formular(felder: &[(&str, &str)]) -> String {
    felder.iter().map(|(k, v)| format!("{k}={}", url_kodieren(v))).collect::<Vec<_>>().join("&")
}

/// `user:email` reicht: ID, Name und Bild sind öffentlich, nur die bestätigte E-Mail braucht ein Recht.
pub fn github_adresse(client_id: &str, rueckruf: &str, state: &str, verifier: &str) -> String {
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier));
    format!("https://github.com/login/oauth/authorize?{}", formular(&[
        ("client_id", client_id), ("redirect_uri", rueckruf), ("scope", "user:email"), ("state", state),
        ("code_challenge", &challenge), ("code_challenge_method", "S256"), ("allow_signup", "false"),
    ]))
}

/// Code gegen Token tauschen, Profil und E-Mail lesen. `email` nur, wenn sie bestätigt und die primäre ist.
pub fn nutzer_holen(curl: Curl, client_id: &str, secret: &str, code: &str, verifier: &str, rueckruf: &str) -> Result<Value, u16> {
    // alles URL-kodiert: `code` kommt aus der Anfrage und darf die curl-Konfiguration nicht verlassen
    let daten = formular(&[("client_id", client_id), ("client_secret", secret), ("code", code),
        ("code_verifier", verifier), ("redirect_uri", rueckruf)]);
    let t = curl(&format!("url = \"https://github.com/login/oauth/access_token\"\nuser-agent = \"stellwerk\"\n\
        header = \"Accept: application/json\"\nmax-redirs = 0\ndata = \"{daten}\"\n"));
    let t = antwort(&t.ok_or(0u16)?)?;
    // ein falscher Code kommt als 200 mit "error"
    let token = t["access_token"].as_str().ok_or(401u16)?;
    if token.is_empty() || !token.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b)) {
        return Err(0);
    }
    let holen = |pfad| antwort(&curl(&api_anfrage(pfad, token)).ok_or(0u16)?);
    let (n, mails) = (holen("user")?, holen("user/emails?per_page=100")?);
    let ja = |m: &Value, k: &str| m[k] == Value::Bool(true);
    let email = mails.as_array().and_then(|a| a.iter().find(|m| ja(m, "primary") && ja(m, "verified"))).map(|m| &m["email"]);
    Ok(json!({"id": n["id"].as_u64().ok_or(0u16)?, "login": n["login"], "name": n["name"], "avatar": n["avatar_url"], "email": email}))
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// GitHub als Attrappe: der Code "gut" gehört Konto 7, "fremd" Konto 8, alles andere ist ungültig
    pub fn attrappe(c: &str) -> Option<String> {
        let wer = |gut: &str, fremd: &str| Some(format!("{}\n200", if c.contains("gho_gut") { gut } else { fremd }));
        if c.contains("/login/oauth/access_token") {
            assert!(c.contains("client_secret=geh%26eim") && c.contains("&code_verifier=") && c.contains("max-redirs = 0"));
            let code = c.split("&code=").nth(1)?.split('&').next()?;
            return Some(match code {
                "gut" | "fremd" => format!("{{\"access_token\": \"gho_{code}\"}}\n200"),
                _ => "{\"error\": \"bad_verification_code\"}\n200".into(),
            });
        }
        assert!(c.contains("Authorization: Bearer gho_"));
        if c.contains("/user/emails") {
            return wer(r#"[{"email":"alt@x.de","primary":false,"verified":true},{"email":"L@x.de","primary":true,"verified":true}]"#,
                r#"[{"email":"l@x.de","primary":true,"verified":false}]"#);
        }
        wer(r#"{"id":7,"login":"lau","name":"L <b>\"x\"","avatar_url":"https://avatars.githubusercontent.com/u/7?v=4"}"#,
            r#"{"id":8,"login":"lau2","name":null,"avatar_url":"https://boese.de/x"}"#)
    }

    #[test]
    fn state_einmal_und_kurz() {
        let v = Vorgaenge::default();
        let (s, _) = v.neu("/x", "1.1.1.1", 100.0);
        assert!(v.einloesen(Some("falsch"), Some("falsch"), 101.0).is_none());
        assert!(v.einloesen(Some(&s), None, 101.0).is_none() && v.einloesen(Some(&s), Some("anderer"), 101.0).is_none(), "fremder Browser");
        assert!(v.einloesen(None, Some(&s), 101.0).is_none());
        assert_eq!(v.einloesen(Some(&s), Some(&s), 101.0).unwrap().zurueck, "/x");
        assert!(v.einloesen(Some(&s), Some(&s), 101.0).is_none(), "doppelt");
        let (s, _) = v.neu("/", "1.1.1.1", 100.0);
        assert!(v.einloesen(Some(&s), Some(&s), 100.0 + GUELTIG + 1.0).is_none(), "abgelaufen");
        let (meiner, _) = v.neu("/", "1.1.1.1", 100.0);
        for i in 0..OFFEN_MAX {
            v.neu("/", &format!("2001:db8::{i:x}"), 200.0);
        }
        assert_eq!(v.0.lock().unwrap().len(), OFFEN_JE_NETZ + 1, "ein Netz füllt die Liste nicht");
        assert!(v.einloesen(Some(&meiner), Some(&meiner), 201.0).is_some(), "und verdrängt keinen anderen");
        let (erster, _) = v.neu("/", "1.1.1.1", 100.0);
        for i in 0..OFFEN_MAX {
            v.neu("/", &format!("10.0.{}.{}", i / 256, i % 256), 200.0);
        }
        assert_eq!(v.0.lock().unwrap().len(), OFFEN_MAX);
        assert!(v.einloesen(Some(&erster), Some(&erster), 201.0).is_none());
    }

    #[test]
    fn adresse_mit_pkce() {
        // Beispiel aus RFC 7636, Anhang B
        let a = github_adresse("id", "http://localhost:1/z", "st", "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk");
        assert!(a.contains("code_challenge=E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM&code_challenge_method=S256"));
        assert!(a.contains("&redirect_uri=http%3A%2F%2Flocalhost%3A1%2Fz&scope=user%3Aemail&state=st&"));
    }

    #[test]
    fn nutzer_lesen() {
        let h = |code| nutzer_holen(attrappe, "id", "geh&eim", code, "v", "r");
        let n = h("gut").unwrap();
        assert!(n["id"] == 7 && n["email"] == "L@x.de");
        assert!(h("fremd").unwrap()["email"].is_null(), "unbestätigte E-Mail zählt nicht");
        assert_eq!(h("quatsch"), Err(401));
        // kein Ausbruch aus der curl-Konfiguration
        assert_eq!(h("gut\"\nurl = \"https://boese.de"), Err(401));
        assert_eq!(nutzer_holen(|_| None, "id", "s", "c", "v", "r"), Err(0));
    }
}
