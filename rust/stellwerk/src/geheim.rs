//! `/api/geheimnisse`, nur direkt am PC: findet Zugangsdaten in Projekten, Umgebungsvariablen und der Windows-Anmeldeinformationsverwaltung.
//! Werte verlassen das Programm nie: Die Seite bekommt höchstens die ersten sechs Zeichen und eine id, mit der sie ersetzt oder leert.

use crate::aktionen::lauf;
use crate::autostart::{reg_text, reg_werte};
use crate::http::Stellwerk;
use crate::projekte::{hat_endung, klein, liste, name, text};
use regex::Regex;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{LazyLock, Mutex};
use windows::Win32::Security::Credentials::{CREDENTIALW, CredEnumerateW, CredFree};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};

const KONFIG: [&str; 14] = ["env", "json", "toml", "yml", "yaml", "ini", "cfg", "conf", "config", "properties", "txt", "xml", "pem", "key"];
const CODE: [&str; 20] = ["py", "pyw", "js", "mjs", "cjs", "ts", "tsx", "jsx", "rs", "ps1", "psm1", "vbs", "cmd", "bat", "sh", "java", "kt", "swift", "gradle", "html"];
/// fremder oder erzeugter Inhalt. shortcut: eigene Schlüssel in geklonten Projekten unter "_fremd" fehlen in der Liste
const OHNE: [&str; 16] = ["_fremd", ".git", "node_modules", "target", "build", "dist", "out", "venv", ".venv", "site-packages", "__pycache__", ".gradle", ".next", ".pio", "vendor", "run"];
/// Kennzeichen von Paketspeichern und Python-Umgebungen, die Ordner heißen beliebig
const FREMD: [&str; 2] = ["CACHEDIR.TAG", "pyvenv.cfg"];
/// gehören der Anmeldung des Stellwerks; von Hand geändert käme niemand mehr hinein
const EIGENE: [&str; 3] = ["sitzungen.json", "nutzer.json", "api-schluessel.txt"];
/// übliche Ablagen im Benutzerordner
const DAHEIM: [&str; 7] = [".npmrc", ".pypirc", ".git-credentials", r".aws\credentials", r".gradle\gradle.properties", r".cargo\credentials.toml", r".docker\config.json"];
const GROESSE: u64 = 1 << 20;

#[derive(Debug, PartialEq)]
struct Fund {
    name: String,
    von: usize,
    bis: usize,
    in_quotes: bool,
    /// private Schlüssel nur anzeigen: mehrzeilig, und ohne das Gegenstück wertlos
    aenderbar: bool,
}

#[derive(Clone)]
enum Ort {
    Datei(PathBuf),
    Umgebung(String),
}

/// id -> Ort und Projekt aus der letzten Suche: Pfade kommen so nie von der Seite
static ORTE: LazyLock<Mutex<HashMap<String, (Ort, String)>>> = LazyLock::new(Mutex::default);

/// Hash mit einem Zufallswert je Programmlauf, damit sich aus der id kein kurzes Passwort erraten lässt
fn id(teile: &[&str]) -> String {
    static SALZ: LazyLock<String> = LazyLock::new(|| crate::anmeldung::token(32));
    let mut h = Sha256::new();
    for t in [SALZ.as_str()].iter().chain(teile) {
        h.update((t.len() as u64).to_le_bytes());
        h.update(t);
    }
    h.finalize()[..16].iter().map(|b| format!("{b:02x}")).collect()
}

/// die ersten sechs Zeichen; bei kurzen Werten nichts, sonst stünde fast alles da
fn anfang(w: &str) -> String {
    if w.chars().count() < 16 { String::new() } else { w.chars().take(6).collect() }
}

/// None: wird nicht durchsucht. Some(true): Code, da zählen nur Werte in Anführungszeichen, die nach Zufall aussehen
fn als_code(p: &Path) -> Option<bool> {
    let n = name(p).to_lowercase();
    if ["example", "beispiel", "sample", "template", "-lock.", ".min."].iter().any(|x| n.contains(x)) || EIGENE.contains(&n.as_str()) {
        return None;
    }
    if n.starts_with(".env") || hat_endung(p, &KONFIG) { Some(false) } else { hat_endung(p, &CODE).then_some(true) }
}

/// Platzhalter, Pfade, Verweise auf Variablen und Texte sind keine Geheimnisse
fn echt(n: &str, w: &str, code: bool) -> bool {
    static VARIABLE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Z0-9]+(?:_[A-Z0-9]+)+$|^[\w]+(?:\.[A-Za-z_]+)+$").unwrap());
    let k = w.to_lowercase();
    let ziffer = w.chars().any(|c| c.is_ascii_digit()) && w.chars().any(char::is_alphabetic);
    w.chars().count() >= if code { 16 } else { 8 }
        && (!code || ziffer)
        && !w.contains(|c: char| c.is_whitespace() || c.is_control() || c == '\\' || code && "<>{}()*".contains(c))
        && !w.starts_with(['/', '.', '~', '$', '%', '#', '<', '{'])
        && (!k.starts_with("http") || n.to_lowercase().contains("webhook"))
        && !["example", "beispiel", "changeme", "your", "dein", "placeholder", "platzhalter", "xxxx", "...", "***", "${", "{{"].iter().any(|x| k.contains(x))
        && !VARIABLE.is_match(w)
}

/// Zuweisungen wie `API_KEY=…` in einer Zeile, die bei `ab` beginnt
fn zuweisungen(zeile: &str, ab: usize, code: bool, json: bool, aus: &mut Vec<Fund>) {
    static ZUWEISUNG: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?i)([\w.-]*(?:token|secret|passwor[dt]|passwd|credential|webhook|schl(?:ue|ü)ssel|(?:api|access|private|auth|client|encryption)[_-]?key)[\w.-]*)",
            r#"["']?[ \t]*[=:][ \t]*(?:"((?:[^"\\\r\n]|\\.)*)"|'([^'\r\n]*)'|([^\s"'#;,\[\]{}()][^\s"',;]*))"#
        )).unwrap()
    });
    for c in ZUWEISUNG.captures_iter(zeile) {
        let Some(w) = c.get(2).or(c.get(3)).or(c.get(4)) else { continue };
        let in_quotes = c.get(4).is_none();
        if (in_quotes || !(code || json)) && echt(&c[1], w.as_str(), code) {
            aus.push(Fund { name: c[1].trim_matches(['.', '-']).into(), von: ab + w.start(), bis: ab + w.end(), in_quotes, aenderbar: true });
        }
    }
}

fn suchen(t: &str, code: bool, json: bool) -> Vec<Fund> {
    static FORMAT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"\b(?:gh[pousr]_[A-Za-z0-9]{36,}|github_pat_\w{50,}|sk-[A-Za-z0-9_-]{20,}|(?:AKIA|ASIA)[0-9A-Z]{16}|AIza[\w-]{35}|xox[abeoprs]-[A-Za-z0-9-]{10,}",
            r"|glpat-[\w-]{20,}|mrp_[A-Za-z0-9]{40,}|npm_[A-Za-z0-9]{36}|[sr]k_(?:live|test)_[A-Za-z0-9]{16,}|hf_[A-Za-z0-9]{30,}|\d{8,10}:AA[\w-]{33}",
            r"|https://(?:\w+\.)?discord(?:app)?\.com/api/webhooks/\d+/[\w-]+)"
        )).unwrap()
    });
    static PRIVAT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^-----BEGIN [A-Z ]*PRIVATE KEY-----").unwrap());
    // die Wörter allein finden sich viel schneller als mit dem beliebigen Anfang davor
    static WORT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)token|secret|passw|credential|webhook|schl(?:ue|ü)ssel|key").unwrap());
    let (mut aus, mut ab): (Vec<Fund>, usize) = (vec![], 0);
    while let Some(m) = WORT.find_at(t, ab) {
        let von = t[..m.start()].rfind('\n').map_or(0, |i| i + 1);
        let bis = t[m.end()..].find('\n').map_or(t.len(), |i| m.end() + i);
        ab = bis;
        zuweisungen(&t[von..bis], von, code, json, &mut aus);
    }
    for m in FORMAT.find_iter(t) {
        let w = m.as_str();
        let frei = !aus.iter().any(|f| f.von < m.end() && m.start() < f.bis);
        if frei && w.contains(|c: char| c.is_ascii_digit()) && !w.to_lowercase().contains("xxxx") {
            let n = match w {
                _ if w.starts_with("gh") || w.starts_with("github") => "GitHub-Token",
                _ if w.starts_with("sk-ant") => "Anthropic-Schlüssel",
                _ if w.starts_with("https") => "Discord-Webhook",
                _ if w.starts_with("mrp_") => "Modrinth-Token",
                _ => "API-Schlüssel",
            };
            aus.push(Fund { name: n.into(), von: m.start(), bis: m.end(), in_quotes: false, aenderbar: true });
        }
    }
    aus.extend(PRIVAT.find_iter(t).map(|m| Fund { name: "Privater Schlüssel".into(), von: m.start(), bis: m.end(), in_quotes: false, aenderbar: false }));
    aus.sort_by_key(|f| f.von);
    aus
}

fn lesen(p: &Path) -> Option<String> {
    // shortcut: nur UTF-8; Dateien in UTF-16 oder ANSI mit Umlauten fehlen in der Liste
    p.metadata().ok().filter(|m| m.len() <= GROESSE)?;
    String::from_utf8(std::fs::read(p).ok()?).ok()
}

/// Funde einer Datei mit ihren ids
fn in_datei(p: &Path, t: &str) -> Vec<(String, Fund)> {
    let json = hat_endung(p, &["json"]);
    let funde = suchen(t, als_code(p).unwrap_or(false), json);
    funde.into_iter().enumerate().map(|(i, f)| (id(&["datei", &klein(p), &i.to_string(), &f.name, &t[f.von..f.bis]]), f)).collect()
}

/// folgt keinen Verknüpfungen, sonst ginge es aus dem Projekt hinaus oder im Kreis
fn sammeln(ordner: &Path, tiefe: u8, projekt: &str, aus: &mut BTreeMap<String, (PathBuf, String)>) {
    for e in std::fs::read_dir(ordner).into_iter().flatten().flatten() {
        let (Ok(typ), p) = (e.file_type(), e.path()) else { continue };
        if typ.is_dir() {
            if name(&p) == ".git" {
                let c = p.join("config"); // ein Token in der Adresse von origin
                if c.is_file() {
                    aus.entry(klein(&c)).or_insert((c, projekt.into()));
                }
            } else if tiefe > 0 && !OHNE.contains(&name(&p).to_lowercase().as_str()) && !FREMD.iter().any(|f| p.join(f).exists()) {
                sammeln(&p, tiefe - 1, projekt, aus);
            }
        } else if typ.is_file() && als_code(&p).is_some() {
            aus.entry(klein(&p)).or_insert((p, projekt.into()));
        }
    }
}

/// Pfad -> "drin" (von Git verfolgt) oder "offen" (weder verfolgt noch ausgeschlossen)
fn git_stand(dateien: &HashSet<PathBuf>) -> HashMap<String, &'static str> {
    let mut repos: HashMap<&Path, Vec<&Path>> = HashMap::new();
    for d in dateien {
        if let Some(r) = d.ancestors().skip(1).find(|a| a.join(".git").exists()) {
            repos.entry(r).or_default().push(d);
        }
    }
    let mut aus = HashMap::new();
    for (repo, d) in repos {
        for (stand, art) in [("drin", "--cached"), ("offen", "--others")] {
            let mut k = Command::new("git");
            k.args(["--literal-pathspecs", "-c", "core.fsmonitor=false", "-C"]).arg(repo).args(["ls-files", "-z", art, "--exclude-standard", "--"]);
            let raus = lauf(k.args(d.iter().filter_map(|d| d.strip_prefix(repo).ok())), 10).unwrap_or_default();
            aus.extend(raus.split('\0').filter(|x| !x.is_empty()).map(|x| (klein(&repo.join(x.replace('/', "\\"))), stand)));
        }
    }
    aus
}

/// nur die Namen der Einträge, nie deren Inhalt; ohne die Anmeldungen von Spielen und Programmen, die verwalten sich selbst
fn windows_eintraege() -> Vec<String> {
    let (mut n, mut liste) = (0u32, std::ptr::null_mut::<*mut CREDENTIALW>());
    if unsafe { CredEnumerateW(None, None, &mut n, &mut liste) }.is_err() || liste.is_null() {
        return vec![];
    }
    let namen = unsafe { std::slice::from_raw_parts(liste, n as usize) }.iter().filter_map(|c| unsafe { (**c).TargetName.to_string() }.ok()).filter(|n: &String| {
        ["git:", "gh:", "docker", "npm", "cargo", "aws"].iter().any(|w| n.to_lowercase().starts_with(w))
    }).collect();
    unsafe { CredFree(liste.cast()) };
    namen
}

/// Umgebungsvariablen, die nach Zugangsdaten aussehen, als (Name, Wert)
fn umgebung(alle: bool) -> Vec<(String, String)> {
    let (wurzel, pfad) = if alle { (HKEY_LOCAL_MACHINE, r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment") } else { (HKEY_CURRENT_USER, "Environment") };
    let werte = reg_werte(wurzel, pfad).into_iter().map(|(n, typ, d)| (n, reg_text(typ, &d)));
    // Name passt und Wert ist echt, oder der Wert hat ein bekanntes Format; am Stück gesucht bräche ein " den Wert ab
    let passt = |n: &str, w: &str| !suchen(&format!("{n}=abcd1234"), false, false).is_empty() && echt(n, w, false) || !suchen(w, false, false).is_empty();
    werte.filter(|(n, w)| passt(n, w)).collect()
}

fn umgebung_id(n: &str, w: &str) -> String {
    id(&["umgebung", n, w])
}

/// `GET /api/geheimnisse`
pub fn finden(l: &Stellwerk, projekte: &[Value]) -> Value {
    let mut dateien = BTreeMap::new();
    for p in projekte {
        let orte = [text(p, "ordner"), text(p, "git")].into_iter().chain(liste(p, "daten").iter().filter_map(Value::as_str));
        for o in orte.filter(|o| !o.is_empty()) {
            sammeln(Path::new(o), 8, text(p, "name"), &mut dateien);
        }
    }
    for e in std::fs::read_dir(&l.projekte.git).into_iter().flatten().flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir()) && !OHNE.contains(&name(&e.path()).to_lowercase().as_str())) {
        sammeln(&e.path(), 8, &name(&e.path()), &mut dateien);
    }
    let daheim = l.projekte.git.parent().unwrap_or(&l.projekte.git);
    let ssh = std::fs::read_dir(daheim.join(".ssh")).into_iter().flatten().flatten().map(|e| e.path());
    for p in DAHEIM.iter().map(|d| daheim.join(d)).chain(ssh).filter(|p| p.is_file()) {
        dateien.entry(klein(&p)).or_insert((p, String::new()));
    }

    let (mut orte, mut aus, mut werte, mut mit) = (HashMap::new(), vec![], HashMap::<String, u32>::new(), HashSet::new());
    let mut dazu = |id: String, ort: Option<(Ort, String)>, wert: &str, mut e: Value| {
        // gleicher Wert an mehreren Stellen: hier nur der Hash, nicht der Wert
        let h = crate::geheim::id(&["wert", wert]);
        *werte.entry(h.clone()).or_default() += 1;
        (e["id"], e["anfang"], e["h"], e["aenderbar"]) = (json!(id), json!(anfang(wert)), json!(h), json!(ort.is_some()));
        orte.extend(ort.map(|o| (id, o)));
        aus.push(e);
    };
    for (p, projekt) in dateien.into_values() {
        let Some(t) = lesen(&p) else { continue };
        for (id, f) in in_datei(&p, &t) {
            let geaendert = p.metadata().and_then(|m| m.modified()).map(crate::ortszeit).ok();
            let e = json!({"art": "datei", "name": f.name, "ort": p.to_string_lossy(), "projekt": projekt, "geaendert": geaendert});
            mit.insert(p.clone());
            // vom privaten Schlüssel ist nur die Kopfzeile bekannt, die ist überall gleich
            let w = if f.aenderbar { &t[f.von..f.bis] } else { &id };
            dazu(id.clone(), f.aenderbar.then(|| (Ort::Datei(p.clone()), projekt.clone())), w, e);
        }
    }
    for alle in [false, true] {
        for (n, w) in umgebung(alle) {
            let ort = if alle { "Umgebungsvariable, alle Konten" } else { "Umgebungsvariable, dein Konto" };
            let e = json!({"art": "umgebung", "name": n, "ort": ort, "projekt": ""});
            dazu(umgebung_id(&n, &w), (!alle).then(|| (Ort::Umgebung(n.clone()), String::new())), &w, e);
        }
    }
    let git = git_stand(&mit);
    for e in &mut aus {
        e["git"] = json!(git.get(&text(e, "ort").to_lowercase()));
        e["mehrfach"] = json!(werte[text(e, "h")]);
        if !e["aenderbar"].as_bool().unwrap_or(false) && text(e, "name") == "Privater Schlüssel" {
            e["anfang"] = json!("");
        }
        e.as_object_mut().unwrap().remove("h");
    }
    *ORTE.lock().unwrap() = orte;
    json!({"eintraege": aus, "windows": windows_eintraege()})
}

/// `t` mit neuem Wert an der Stelle von `f`; leer heißt: Wert entfernen, der Name bleibt
fn eingesetzt(t: &str, f: &Fund, wert: &str, p: &Path) -> Result<String, String> {
    let json = hat_endung(p, &["json"]);
    let neu = if json {
        let s = serde_json::to_string(wert).map_err(|_| "Der Wert geht nicht.")?;
        s[1..s.len() - 1].to_owned()
    } else {
        // was in .env, YAML, TOML oder Code eine eigene Bedeutung hat, veränderte den Wert oder die Datei
        let heikel = |c: char| !c.is_ascii_graphic() || "\"'\\`$".contains(c) || !f.in_quotes && "#;,%".contains(c);
        if wert.contains(heikel) || !f.in_quotes && wert.starts_with(|c: char| !c.is_ascii_alphanumeric()) {
            return Err("Der Wert enthält Zeichen, die in dieser Datei eine eigene Bedeutung haben. Bitte direkt in der Datei ändern.".into());
        }
        wert.to_owned()
    };
    let aus = format!("{}{neu}{}", &t[..f.von], &t[f.bis..]);
    let gueltig = |t: &str| serde_json::from_str::<Value>(t.trim_start_matches('\u{feff}')).is_ok();
    if json && gueltig(t) && !gueltig(&aus) {
        return Err("Die Datei wäre danach kein gültiges JSON mehr. Nichts geändert.".into());
    }
    Ok(aus)
}

/// `POST /api/geheimnis`: `wert` ersetzt, ohne `wert` wird geleert
pub fn aendern(l: &Stellwerk, gesucht: &str, wert: Option<&str>) -> Result<(), String> {
    const ALT: &str = "Der Eintrag hat sich geändert. Bitte neu suchen.";
    static SPERRE: Mutex<()> = Mutex::new(());
    let _g = SPERRE.lock().unwrap();
    let wert = wert.map(str::trim);
    if wert.is_some_and(|w| w.len() > 4096 || w.chars().count() < 8 || w.contains(char::is_control)) {
        return Err("Der neue Wert braucht 8 bis 4096 Zeichen in einer Zeile.".into());
    }
    let (ort, projekt) = ORTE.lock().unwrap().get(gesucht).cloned().ok_or(ALT)?;
    let n = match ort {
        Ort::Datei(p) => {
            let t = lesen(&p).ok_or(ALT)?;
            let f = in_datei(&p, &t).into_iter().find(|(i, f)| i == gesucht && f.aenderbar).ok_or(ALT)?.1;
            let neu = eingesetzt(&t, &f, wert.unwrap_or(""), &p)?;
            crate::pruefen::ersetzen(&p, neu.as_bytes()).map_err(|_| "Die Datei ließ sich nicht schreiben. Nichts geändert.")?;
            f.name
        }
        Ort::Umgebung(n) => {
            umgebung(false).iter().find(|(x, w)| *x == n && umgebung_id(x, w) == gesucht).ok_or(ALT)?;
            // über die Umgebung des Hilfsprogramms: in dessen Befehlszeile könnte jedes Programm den Wert lesen
            let skript = "[Environment]::SetEnvironmentVariable($env:SW_NAME, $(if ($env:SW_WERT) { $env:SW_WERT } else { $null }), 'User')";
            let mut k = Command::new("powershell");
            k.args(["-NoProfile", "-NonInteractive", "-Command", skript]).env("SW_NAME", &n).env("SW_WERT", wert.unwrap_or(""));
            lauf(&mut k, 30).ok_or("Windows hat die Änderung nicht bestätigt. Bitte neu suchen und nachsehen.")?;
            n
        }
    };
    let was = if wert.is_some() { "ersetzt" } else { "gelöscht" };
    l.projekte.ereignis(if projekt.is_empty() { "Geheimnisse" } else { &projekt }, &format!("Geheimnis {n} {was}"), "info");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn werte(t: &str, code: bool, json: bool) -> Vec<(String, String)> {
        suchen(t, code, json).into_iter().map(|f| (f.name, t[f.von..f.bis].to_owned())).collect()
    }

    #[test]
    fn suche() {
        let gh = format!("ghp_{}", "a1B2".repeat(9));
        let env = format!("PORT=8090\r\nAPI_KEY=abc123def456\nexport DB_PASSWORT='geheim-99'\nTOKEN_PFAD=C:\\x\\token.txt\nLEER_TOKEN=\nX_TOKEN=${{Y}}\nURL=https://x:{gh}@github.com\nMAX_TOKENS=4096\nA_TOKEN=***\nB_TOKEN=<hier-eintragen>\nPASSWORT=so(nne)*9\n# password: changeme123\n");
        let p = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        assert_eq!(werte(&env, false, false), [p("API_KEY", "abc123def456"), p("DB_PASSWORT", "geheim-99"), p("GitHub-Token", &gh), p("PASSWORT", "so(nne)*9")]);
        assert_eq!(werte(r#"{"api_key":"a\"b12345","tokens":[1],"token_url":"https://x.de/a","passwort":"Bitte Passwort eingeben"}"#, false, true), []);
        assert_eq!(werte(r#"{"a":{"bot_token":"abcd1234"},"key":"F13"}"#, false, true), [p("bot_token", "abcd1234")]);
        // Code: nur Text in Anführungszeichen, der nach Zufall aussieht
        let w = "a1b2".repeat(4); // zusammengesetzt, sonst fände die Suche diesen Test
        let t = format!("token = hole_token(1)\nsecret = \"kein-geheimnis-nur-text\"\napi_key = '{w}'");
        assert_eq!(werte(&t, true, false), [p("api_key", &w)]);
        let k = suchen("-----BEGIN OPENSSH PRIVATE KEY-----\nabc", false, false);
        assert!(k.len() == 1 && !k[0].aenderbar);
        assert_eq!((anfang("abcdefgh12345678"), anfang("kurz-aber-drin")), ("abcdef".into(), String::new()));
    }

    #[test]
    fn einsetzen() {
        let j = Path::new("a.json");
        let t = r#"{"x": 1, "token": "abcd1234"}"#;
        let f = &suchen(t, false, true)[0];
        assert_eq!(eingesetzt(t, f, r#"neu"\$1"#, j).unwrap(), r#"{"x": 1, "token": "neu\"\\$1"}"#);
        assert_eq!(eingesetzt(t, f, "", j).unwrap(), r#"{"x": 1, "token": ""}"#);
        let (e, t) = (Path::new(".env"), "A=1\r\nTOKEN=abcd1234\r\nB=2\r\n");
        let f = &suchen(t, false, false)[0];
        assert_eq!(eingesetzt(t, f, "neu-5678", e).unwrap(), "A=1\r\nTOKEN=neu-5678\r\nB=2\r\n");
        for boese in ["a\nB=3", "a b", "a#b", "$(x)", "a\"b", "&anker"] {
            assert!(eingesetzt(t, f, boese, e).is_err(), "{boese}");
        }
    }

    #[test]
    fn finden_und_aendern() {
        let mut l = crate::http::tests::stellwerk("geheim", "{}");
        l.projekte.git = l.ordner.join("git");
        let repo = l.projekte.git.join("probe");
        std::fs::create_dir_all(repo.join("node_modules")).unwrap();
        std::fs::create_dir_all(l.projekte.git.join("_fremd")).unwrap();
        let (wert, env) = ("sehr-geheimer-wert-1234", repo.join(".env"));
        std::fs::write(&env, format!("TOKEN={wert}\nPORT=1\n")).unwrap();
        std::fs::write(repo.join("b.json"), format!(r#"{{"token":"{wert}"}}"#)).unwrap();
        std::fs::write(repo.join(r"node_modules\c.json"), format!(r#"{{"token":"{wert}"}}"#)).unwrap();
        std::fs::write(l.projekte.git.join(r"_fremd\d.json"), format!(r#"{{"token":"{wert}"}}"#)).unwrap();
        let d = finden(&l, &[]);
        assert!(!d.to_string().contains("_fremd") && !d.to_string().contains(wert) && !d.to_string().contains("geheimer"));
        let e: Vec<&Value> = liste(&d, "eintraege").iter().filter(|e| text(e, "projekt") == "probe").collect();
        assert!(e.len() == 2 && e.iter().all(|e| e["anfang"] == "sehr-g" && e["mehrfach"] == 2 && e["aenderbar"] == true), "{e:?}");
        let i = text(e.iter().find(|e| text(e, "ort").ends_with(".env")).unwrap(), "id").to_owned();
        assert!(aendern(&l, &i, Some("kurz")).is_err() && aendern(&l, "fremd", None).is_err());
        let l = std::sync::Arc::new(l);
        let netz = crate::http::ausfuehren(&l, "/api/geheimnis", &json!({"id": i, "wert": "von-aussen-1"}), false);
        assert!(matches!(netz, Ok(None)), "übers Netz gibt es den Weg nicht");
        aendern(&l, &i, Some(" neuer-wert-5678 ")).unwrap();
        assert_eq!(std::fs::read_to_string(&env).unwrap(), "TOKEN=neuer-wert-5678\nPORT=1\n");
        assert!(aendern(&l, &i, None).is_err(), "die alte id gilt nicht mehr");
        let d = finden(&l, &[]);
        let i = text(liste(&d, "eintraege").iter().find(|e| text(e, "ort").ends_with(r"probe\.env")).unwrap(), "id").to_owned();
        aendern(&l, &i, None).unwrap();
        assert_eq!(std::fs::read_to_string(&env).unwrap(), "TOKEN=\nPORT=1\n");
        let _ = std::fs::remove_dir_all(&l.ordner);
    }
}
