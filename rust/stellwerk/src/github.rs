//! Updates und Issues: installierter Stand gegen GitHub. Versionsnummer gegen das neueste
//! Release, wo es eine gibt, sonst Datum: neuester Code im Installordner gegen den letzten Commit.

use crate::aktionen::KEIN_FENSTER;
use crate::projekte::{Projekte, dateien_in, hat_endung, text};
use regex::Regex;
use serde_json::{Value, json};
use std::io::Write;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{LazyLock, Mutex, OnceLock, mpsc};
use std::time::{Duration, Instant, SystemTime};

/// Python oder PowerShell
static VERSION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?m)^(?:__version__|\$version)\s*=\s*["']v?([\d.]+)["']"#).unwrap());

/// Token der gh-Anmeldung (schreibend nur für Antworten und „Gelesen“ in signale.rs): 5000 statt 60 Abfragen pro Stunde. Ohne gh geht es anonym.
pub fn gh_token() -> &'static str {
    static TOKEN: OnceLock<String> = OnceLock::new();
    static LEER: Mutex<Option<Instant>> = Mutex::new(None);
    merken(&TOKEN, &LEER, Duration::from_secs(60), || {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let r = Command::new("gh").args(["auth", "token"]).stdin(Stdio::null()).creation_flags(KEIN_FENSTER).output();
            let _ = tx.send(r.map(|r| String::from_utf8_lossy(&r.stdout).trim().to_owned()).unwrap_or_default());
        });
        rx.recv_timeout(Duration::from_secs(5)).unwrap_or_default()
    })
}

/// Ein Token gilt, bis das Stellwerk endet. Keines (gh zu langsam, noch nicht angemeldet) gilt nur für `pause`, dann wird neu gefragt.
fn merken<'a>(token: &'a OnceLock<String>, leer: &Mutex<Option<Instant>>, pause: Duration, holen: impl FnOnce() -> String) -> &'a str {
    if let Some(t) = token.get() {
        return t;
    }
    let mut leer = leer.lock().unwrap(); // gleichzeitige Abfragen warten auf dieselbe Antwort
    if token.get().is_none() && leer.is_none_or(|z| z.elapsed() >= pause) {
        match holen() {
            t if t.is_empty() => *leer = Some(Instant::now()),
            t => _ = token.set(t),
        }
    }
    token.get().map_or("", |t| t)
}

/// `curl`, in Tests eine Attrappe
pub type Curl = fn(&str) -> Option<String>;

/// Anfrage über das curl.exe von Windows; `c` ist eine curl-Konfiguration. Hinten hängt eine Zeile mit dem HTTP-Status.
pub fn curl(c: &str) -> Option<String> {
    let holen = || -> std::io::Result<Vec<u8>> {
        let curl = Path::new(&std::env::var_os("SystemRoot").unwrap_or_default()).join(r"System32\curl.exe");
        let mut k = Command::new(curl)
            .args(["-q", "-sL", "--proto", "=https", "--max-time", "8", "-w", "\n%{http_code}", "-K", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(KEIN_FENSTER)
            .spawn()?;
        let geschrieben = k.stdin.take().map_or(Ok(()), |mut s| s.write_all(c.as_bytes()));
        let aus = k.wait_with_output()?;
        geschrieben.map(|()| aus.stdout)
    };
    holen().ok().map(|b| String::from_utf8_lossy(&b).into_owned())
}

/// curl-Konfiguration für GET api.github.com, ohne Token anonym
pub fn api_anfrage(pfad: &str, token: &str) -> String {
    // Token über stdin: in der Befehlszeile könnte ihn jeder Prozess lesen
    let mut c = format!("url = \"https://api.github.com/{pfad}\"\nuser-agent = \"stellwerk\"\nheader = \"Accept: application/vnd.github+json\"\n");
    if !token.is_empty() {
        c += &format!("header = \"Authorization: Bearer {token}\"\n");
    }
    c
}

/// GET api.github.com. Err: HTTP-Status, 0 wenn gar keine brauchbare Antwort kam.
fn github(pfad: &str) -> Result<Value, u16> {
    antwort(&curl(&api_anfrage(pfad, gh_token())).ok_or(0u16)?)
}

/// Der Installer, den `irm` gleich lädt; None, wenn GitHub ihn nicht liefert
pub fn installer(repo: &str) -> Option<String> {
    let t = curl(&format!("url = \"https://raw.githubusercontent.com/{repo}/main/install.ps1\"\n"))?;
    t.strip_suffix("\n200").map(Into::into)
}

/// Body, dann in der letzten Zeile der HTTP-Status
pub fn antwort(t: &str) -> Result<Value, u16> {
    let (body, code) = t.rsplit_once('\n').ok_or(0u16)?;
    match code.parse().unwrap_or(0) {
        200..=299 => serde_json::from_str(body).map_err(|_| 0),
        code => Err(code),
    }
}

fn als_zahlen(v: &str) -> Vec<u64> {
    v.split(|c: char| !c.is_ascii_digit()).filter_map(|x| x.parse().ok()).collect()
}

/// None, wenn sich nichts vergleichen lässt. Commit-Zeiten sind UTC im ISO-Format, also als Text vergleichbar.
fn neuer(installiert: Option<SystemTime>, version: Option<&str>, commit: &str, release: Option<&str>) -> Option<bool> {
    if let (Some(v), Some(r)) = (version, release) {
        return Some(als_zahlen(r) > als_zahlen(v));
    }
    installiert.map(|t| commit > format!("{}Z", crate::utc(t + Duration::from_secs(60))).as_str())
}

impl Projekte {
    fn installiert(&self, ordner: &Path) -> (Option<SystemTime>, Option<String>) {
        let dateien: Vec<_> =
            dateien_in(ordner).into_iter().filter(|f| hat_endung(f, &["py", "ps1", "js", "vbs", "cs", "exe", "dll"])).collect();
        // Entpackte Zips behalten die alte Änderungszeit, erstellt werden sie beim Update neu
        let zeit = dateien.iter().filter_map(|f| f.metadata().ok()).flat_map(|m| [m.modified().ok(), m.created().ok()]).flatten().max();
        let version = dateien
            .iter()
            .filter(|f| hat_endung(f, &["py", "ps1"]))
            .find_map(|f| VERSION.captures(&self.lies(f)).map(|m| m[1].to_owned()));
        (zeit, version)
    }

    fn update_stand(&self, p: &Value) -> Value {
        let (zeit, version) = self.installiert(Path::new(text(p, "ordner")));
        let repo = text(p, "repo");
        let mut e = json!({"p": p["name"], "repo": repo, "version": version, "installiert": zeit.map(crate::ortszeit),
            "ausliefern": crate::terminal::ausliefern(p).is_some()});
        let mut fuellen = || -> Result<(), u16> {
            let c = github(&format!("repos/{repo}/commits?per_page=1"))?;
            let commit = c[0]["commit"]["committer"]["date"].as_str().ok_or(0u16)?;
            e["commit"] = json!(commit);
            let nachricht = text(&c[0]["commit"], "message").lines().next().unwrap_or("");
            e["nachricht"] = json!(nachricht.chars().take(120).collect::<String>());
            let mut release = None;
            if version.is_some() {
                match github(&format!("repos/{repo}/releases/latest")) {
                    Ok(r) => release = Some(r["tag_name"].as_str().ok_or(0u16)?.trim_start_matches('v').to_owned()),
                    Err(0) => return Err(0),
                    Err(_) => {} // Repo ohne Release: dann zählt das Datum
                }
            }
            e["neu"] = json!(neuer(zeit, version.as_deref(), commit, release.as_deref()));
            if let Some(r) = release {
                e["release"] = json!(r);
            }
            Ok(())
        };
        if let Err(code) = fuellen() {
            e["fehler"] = json!(match code {
                0 => "GitHub nicht erreichbar.".to_owned(),
                404 => "Nicht auf GitHub.".to_owned(),
                c => format!("GitHub antwortet mit {c}."),
            });
        }
        e
    }

    /// für `/api/updates`: höchstens alle 15 Minuten neu, GitHub erlaubt ohne Anmeldung 60 Abfragen pro Stunde
    pub fn updates(&self, projekte: &[Value], neu: bool) -> Value {
        let alt = self.z().updates.clone();
        let (zeit, daten) = match alt {
            Some((zeit, d)) if !neu && zeit.elapsed().is_ok_and(|t| t < Duration::from_secs(900)) => (zeit, d),
            alt => {
                let daten: Vec<Value> = std::thread::scope(|s| {
                    let faeden: Vec<_> =
                        projekte.iter().filter(|p| !p["repo"].is_null()).map(|p| s.spawn(|| self.update_stand(p))).collect();
                    faeden.into_iter().filter_map(|f| f.join().ok()).collect()
                });
                let alt = alt.map_or(vec![], |a| a.1);
                let daten = daten.into_iter().map(|e| letzter_guter(&alt, e)).collect();
                let stand = (SystemTime::now(), daten);
                self.z().updates = Some(stand.clone());
                stand
            }
        };
        json!({"stand": crate::ortszeit(zeit), "projekte": daten})
    }

    /// für `/api/issues`: offene Issues ohne Pull Requests, höchstens alle 10 Minuten neu
    pub fn issues(&self, projekte: &[Value], name: &str) -> Vec<Value> {
        let Some(repo) = projekte.iter().find(|p| p["name"] == name).and_then(|p| p["repo"].as_str()) else { return vec![] };
        let alt = self.z().issues.get(repo).cloned();
        if let Some((zeit, l)) = &alt
            && zeit.elapsed().is_ok_and(|t| t < Duration::from_secs(600))
        {
            return l.clone();
        }
        let liste = match github(&format!("repos/{repo}/issues?state=open&per_page=30")) {
            Ok(Value::Array(a)) => a
                .iter()
                .filter(|i| i.get("pull_request").is_none())
                .map(|i| json!({"nummer": i["number"], "titel": text(i, "title").chars().take(200).collect::<String>(), "url": i["html_url"]}))
                .collect(),
            _ => alt.map_or(vec![], |a| a.1),
        };
        self.z().issues.insert(repo.into(), (SystemTime::now(), liste.clone()));
        liste
    }
}

/// GitHub kurz gesperrt (403): letzten guten Stand behalten
fn letzter_guter(alt: &[Value], e: Value) -> Value {
    match alt.iter().find(|a| a["p"] == e["p"]) {
        Some(a) if e.get("fehler").is_some() && a.get("fehler").is_none() => a.clone(),
        _ => e,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leeres_token_gilt_nur_kurz() {
        let (token, leer) = (OnceLock::new(), Mutex::new(None));
        let h = Duration::from_secs(3600);
        assert_eq!(merken(&token, &leer, h, String::new), "");
        assert_eq!(merken(&token, &leer, h, || unreachable!("in der Pause nicht neu fragen")), "");
        assert_eq!(merken(&token, &leer, Duration::ZERO, || "x".into()), "x");
        assert_eq!(merken(&token, &leer, Duration::ZERO, || unreachable!()), "x");
    }

    #[test]
    fn vergleich() {
        assert_eq!(neuer(None, Some("1.9.0"), "", Some("1.10.0")), Some(true)); // Zahlen, nicht Text
        assert_eq!(neuer(None, Some("1.10"), "", Some("1.10")), Some(false));
        let t = SystemTime::UNIX_EPOCH + Duration::from_millis(1_000_000_000_500); // 2001-09-09T01:46:40.5Z
        assert_eq!(neuer(Some(t), None, "2001-09-09T01:47:40Z", None), Some(false)); // eine Minute Spielraum
        assert_eq!(neuer(Some(t), Some("1"), "2001-09-09T01:47:41Z", None), Some(true));
        assert_eq!(neuer(None, Some("1"), "2001-09-09T01:47:41Z", None), None);
        assert_eq!(&VERSION.captures("x\n$version = 'v1.2.3'\n").unwrap()[1], "1.2.3");
    }

    #[test]
    fn antworten() {
        assert_eq!(antwort("{\n\"a\": 1}\n200"), Ok(json!({"a": 1})));
        assert_eq!(antwort("{}\n404"), Err(404));
        assert_eq!(antwort("\n000"), Err(0)); // curl ohne Verbindung
        assert_eq!(antwort(""), Err(0));
        let alt = [json!({"p": "a", "neu": false}), json!({"p": "b", "fehler": "x"})];
        assert_eq!(letzter_guter(&alt, json!({"p": "a", "fehler": "403"})), alt[0]);
        assert_eq!(letzter_guter(&alt, json!({"p": "b", "fehler": "403"}))["fehler"], "403");
    }
}
