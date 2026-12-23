//! Update im Terminal der Seite: der Installer läuft als Kind des Stellwerks, seine Ausgabe geht
//! an die Seite, Eingaben von dort zurück an Read-Host.

use crate::aktionen::{KEIN_FENSTER, ps_text};
use crate::http::Stellwerk;
use crate::projekte::{liste, text};
use regex::Regex;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::os::windows::process::CommandExt;
use std::process::{Child, ChildStdin, Command};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

/// Zeichen Ausgabe je Terminal, darüber fällt die ältere Hälfte weg
const MAX: usize = 200_000;
const VORSPANN: &str = "$OutputEncoding = [Console]::InputEncoding = [Console]::OutputEncoding = [Text.UTF8Encoding]::new($false); \
                        $ProgressPreference = 'SilentlyContinue'; ";

pub struct Terminal {
    p: String,
    proc: Child,
    /// eigene Sperre: ein volles Rohr hält so nur die Eingabe auf
    eingabe: Arc<Mutex<ChildStdin>>,
    text: Vec<char>,
    /// so viele Zeichen sind vorn schon gekappt; hält die Zählung für ?ab= stabil
    weg: usize,
    code: Option<u32>,
}

pub type Terminals = Mutex<HashMap<String, Terminal>>;

impl Terminal {
    fn anhaengen(&mut self, s: &str) {
        static ANSI: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\x1b\[[0-9;?]*[A-Za-z]").unwrap());
        self.text.extend(ANSI.replace_all(s, "").chars().filter(|c| *c != '\r'));
        if self.text.len() > MAX {
            let n = self.text.len() - MAX / 2;
            self.text.drain(..n);
            self.weg += n;
        }
    }
}

/// Nimmt alles Vollständige aus dem Puffer; ein am Ende zerschnittenes UTF-8-Zeichen bleibt für den nächsten Block liegen.
fn dekodieren(puffer: &mut Vec<u8>) -> String {
    let anfang = (1..=puffer.len().min(3)).find(|i| puffer[puffer.len() - i] & 0xc0 != 0x80); // letztes Byte, das kein Folgebyte ist
    let offen = anfang.filter(|i| match puffer[puffer.len() - i] {
        0xf0..=0xf4 => *i < 4,
        0xe0..=0xef => *i < 3,
        0xc0..=0xdf => *i < 2,
        _ => false,
    });
    let rest = puffer.split_off(puffer.len() - offen.unwrap_or(0));
    String::from_utf8_lossy(&std::mem::replace(puffer, rest)).into_owned()
}

/// Für Installer, die sich mit -Verb RunAs selbst neu starten (PhoneLock): das Fenster kriegt weder Eingabe noch zeigt es
/// hier etwas. Darum startet das Stellwerk die Admin-PowerShell selbst, minimiert und lesbar, reicht die Menüwahl per Pipe hinein
/// und liest ihre Ausgabe aus einer Datei mit.
fn erhoeht(befehl: &str, wahl: &str) -> String {
    let log = std::env::temp_dir().join(format!("stellwerk-update-{}.log", crate::anmeldung::token(6)));
    let log = ps_text(&log.to_string_lossy());
    let innen = format!(
        "$ProgressPreference = 'SilentlyContinue'; '{wahl}' | powershell -NoProfile -ExecutionPolicy Bypass \
         -Command {} *> {log}; exit $LASTEXITCODE",
        ps_text(befehl)
    );
    let lesen = format!(
        "try {{ $s = [IO.File]::Open({log}, 'Open', 'Read', 'ReadWrite'); $t = [IO.StreamReader]::new($s, $true).ReadToEnd(); $s.Close(); \
         if ($t.Length -gt $n) {{ [Console]::Out.Write($t.Substring($n)); $n = $t.Length }} }} catch {{}}"
    );
    format!(
        "Write-Host 'Braucht Adminrechte: Windows fragt gleich nach. Antworten hier gehen dabei nicht, Update ist schon ausgesucht.'; \
         $p = Start-Process powershell -Verb RunAs -WindowStyle Minimized -PassThru -ArgumentList {}; $n = 0; \
         while (-not $p.HasExited) {{ Start-Sleep -Milliseconds 300; {lesen} }}; {lesen}; \
         Remove-Item {log} -ErrorAction SilentlyContinue; exit $p.ExitCode",
        ps_text(&format!("-NoProfile -Command \"{innen}\""))
    )
}

/// `ausliefern.ps1` aus dem Repo, nur für das Stellwerk selbst
pub fn ausliefern(p: &Value) -> Option<std::path::PathBuf> {
    let skript = std::path::Path::new(p["git"].as_str().filter(|_| p["selbst"] == true)?).join("ausliefern.ps1");
    skript.is_file().then_some(skript)
}

/// `/api/terminal`: startet den Installer des Projekts mit vorgewähltem Update; gibt die id zurück, Null heißt eigene Konsole.
pub fn starten(l: &Arc<Stellwerk>, name: &str) -> Result<Value, String> {
    static SPERRE: Mutex<()> = Mutex::new(()); // ein Doppelklick startet sonst zwei Installer
    let _g = SPERRE.lock().unwrap();
    let projekte = l.projekte.liste(&l.einst().unwrap_or_default()).map_err(|_| "Projekte nicht lesbar.")?;
    let p = projekte.iter().find(|p| p["name"] == name).ok_or_else(|| format!("Unbekanntes Projekt: {name}"))?;
    let repo = p["repo"].as_str().ok_or("Kein Installer (irm …/install.ps1) gefunden.")?;
    if let Some((id, _)) = l.terminals.lock().unwrap().iter().find(|(_, t)| t.p == name && t.code.is_none()) {
        return Ok(json!(id));
    }
    // Liegt das Repo des Stellwerks hier, veröffentlicht „Update“ den Stand daraus und spielt ihn ein. Im sichtbaren Fenster:
    // unsichtbar die eigene exe zu bauen und zu ersetzen hielt der Virenscanner für Schadsoftware.
    if let Some(skript) = ausliefern(p) {
        crate::aktionen::konsole(&format!("& {}", ps_text(&skript.to_string_lossy())), p["git"].as_str().unwrap_or(""))?;
        l.projekte.ereignis(name, "Update in eigenem Fenster gestartet", "info");
        return Ok(Value::Null);
    }
    // nur auf einen neueren Stand; aus dem Zwischenspeicher, spart GitHub-Abfragen
    let u = l.projekte.updates(&projekte, false);
    let stand = liste(&u, "projekte").iter().find(|e| e["p"] == name).cloned().unwrap_or_default();
    if stand["neu"] != true {
        let sonst = if stand["neu"] == false { "Schon aktuell." } else { "Ob es neuer ist, lässt sich nicht sagen." };
        return Err(stand["fehler"].as_str().unwrap_or(sonst).into());
    }
    if p["selbst"] == true {
        // der Installer beendet das Stellwerk, das Terminal stürbe mit
        return crate::aktionen::aktion(l, name, "update").map(|()| Value::Null);
    }
    // privates Repo (raw.githubusercontent gibt 404) oder offline: der Installer im eigenen Repo-Ordner, sonst der von GitHub
    let lokal = std::path::Path::new(text(p, "git")).join("install.ps1");
    let (befehl, installer) = match crate::github::installer(repo) {
        Some(i) => (format!("irm https://raw.githubusercontent.com/{repo}/main/install.ps1 | iex"), i),
        None if !text(p, "git").is_empty() && lokal.is_file() => (format!("& {}", ps_text(&lokal.to_string_lossy())), l.projekte.lies(&lokal).to_string()),
        // offline ist der installierte die beste Schätzung
        None => (format!("irm https://raw.githubusercontent.com/{repo}/main/install.ps1 | iex"),
                 l.projekte.lies(&std::path::Path::new(text(p, "ordner")).join("install.ps1")).to_string()),
    };
    let wahl = if installer.contains("[U]pdate") { "u" } else { "1" };
    let skript = if installer.contains("-Verb RunAs") { erhoeht(&befehl, wahl) } else { befehl.clone() };
    ausfuehren(l, name, &befehl, &skript, wahl).map(Value::String).map_err(|_| "Der Installer ließ sich nicht starten.".into())
}

fn ausfuehren(l: &Arc<Stellwerk>, name: &str, befehl: &str, skript: &str, wahl: &str) -> std::io::Result<String> {
    let (mut aus, hinein) = std::io::pipe()?;
    // der Command hält die Schreibseite, deshalb endet er vor dem Lesen: sonst käme nie ein Dateiende
    let mut proc = Command::new("powershell")
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &format!("{VORSPANN}{skript}")])
        .stdin(std::process::Stdio::piped())
        .stderr(hinein.try_clone()?)
        .stdout(hinein)
        .current_dir(std::env::var_os("USERPROFILE").unwrap_or_else(|| ".".into()))
        .creation_flags(KEIN_FENSTER)
        .spawn()?;
    let mut eingabe = proc.stdin.take().ok_or(std::io::ErrorKind::BrokenPipe)?;
    let _ = eingabe.write_all(format!("{wahl}\r\n").as_bytes()); // liegt bereit, bis das Menü fragt
    let id = crate::anmeldung::token(12);
    let t = Terminal {
        p: name.into(),
        proc,
        eingabe: Arc::new(Mutex::new(eingabe)),
        text: format!("PS> {befehl}\n").chars().collect(),
        weg: 0,
        code: None,
    };
    {
        let mut alle = l.terminals.lock().unwrap();
        alle.retain(|_, t| t.p != name || t.code.is_none());
        alle.insert(id.clone(), t);
    }
    l.projekte.still(name);
    l.projekte.ereignis(name, "Update gestartet", "info");

    let (a, ida) = (Arc::clone(l), id.clone());
    let leser = std::thread::spawn(move || {
        let (mut b, mut puffer) = ([0; 4096], vec![]);
        while let Ok(n @ 1..) = aus.read(&mut b) {
            puffer.extend_from_slice(&b[..n]);
            let s = dekodieren(&mut puffer);
            if let Some(t) = a.terminals.lock().unwrap().get_mut(&ida) {
                t.anhaengen(&s);
            }
        }
    });
    let (a, ida, name) = (Arc::clone(l), id.clone(), name.to_owned());
    std::thread::spawn(move || {
        let code = loop {
            std::thread::sleep(Duration::from_millis(100));
            match a.terminals.lock().unwrap().get_mut(&ida).map(|t| t.proc.try_wait()) {
                Some(Ok(None)) => {}
                Some(Ok(Some(s))) => break s.code().unwrap_or(-1) as u32,
                _ => break u32::MAX,
            }
        };
        // vom Installer gestartete Programme können die Leitung offen halten
        for _ in 0..30 {
            if leser.is_finished() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        if let Some(t) = a.terminals.lock().unwrap().get_mut(&ida) {
            t.code = Some(code);
        }
        a.projekte.z().updates = None; // nächste Abfrage prüft frisch, sonst steht 15 Min. lang „Update verfügbar“
        a.projekte.still(&name);
        match code {
            0 => a.projekte.ereignis(&name, "Update fertig", "info"),
            c => a.projekte.ereignis(&name, &format!("Update fehlgeschlagen (Code {c})"), "fehler"),
        }
        a.projekte.verwerfen();
    });
    Ok(id)
}

const FEHLT: &str = "Dieses Terminal gibt es nicht.";

/// GET `/api/terminal`: Ausgabe ab Zeichen `ab`
pub fn stand(l: &Stellwerk, id: &str, ab: usize) -> Result<Value, String> {
    let alle = l.terminals.lock().unwrap();
    let t = alle.get(id).ok_or(FEHLT)?;
    let text: String = t.text.iter().skip(ab.saturating_sub(t.weg)).collect();
    Ok(json!({"p": t.p, "text": text, "ende": t.weg + t.text.len(), "code": t.code}))
}

/// `/api/terminal-eingabe`: PowerShell zeigt die Zeile selbst an
pub fn eingabe(l: &Stellwerk, id: &str, zeile: &str) -> Result<(), String> {
    const ENDE: &str = "Der Installer ist schon beendet.";
    let e = match l.terminals.lock().unwrap().get(id) {
        None => return Err(FEHLT.into()),
        Some(t) if t.code.is_some() => return Err(ENDE.into()),
        Some(t) => Arc::clone(&t.eingabe),
    };
    let zeile = zeile.replace(['\r', '\n'], " ") + "\r\n";
    e.lock().unwrap().write_all(zeile.as_bytes()).map_err(|_| ENDE.into())
}

/// `/api/terminal-stopp`: nur die eigene PowerShell, keine Projektprozesse
pub fn stoppen(l: &Stellwerk, id: &str) -> Result<(), String> {
    let _ = l.terminals.lock().unwrap().get_mut(id).ok_or(FEHLT)?.proc.kill();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn warten(l: &Stellwerk, id: &str, fertig: impl Fn(&Value) -> bool) -> Value {
        for _ in 0..300 {
            let s = stand(l, id, 0).unwrap();
            if fertig(&s) {
                return s;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        panic!("Terminal hängt: {}", stand(l, id, 0).unwrap());
    }

    /// ohne Adminabfrage: der Befehl kommt durch alle Anführungszeichen, Ausgabe und Exitcode kommen zurück
    #[test]
    fn admin_aufruf_kommt_an() {
        use crate::aktionen::powershell;
        let s = erhoeht("Write-Output ([string]7 + $input)", "1").replace("-Verb RunAs", "");
        assert!(powershell(&s, 60).unwrap().contains("71"));
        // Installer aus dem Repo-Ordner, dessen Name ein Leerzeichen hat
        let o = std::env::temp_dir().join(format!("stellwerk erhöht {}", std::process::id()));
        std::fs::create_dir_all(&o).unwrap();
        std::fs::write(o.join("install.ps1"), "\"da$input\"").unwrap();
        let s = erhoeht(&format!("& {}", ps_text(&o.join("install.ps1").to_string_lossy())), "1").replace("-Verb RunAs", "");
        let aus = powershell(&s, 60).unwrap();
        assert!(aus.contains("da"), "{aus}");
        let _ = std::fs::remove_dir_all(&o);
    }

    #[test]
    fn ausliefern_nur_fuer_sich() {
        let repo = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
        assert!(ausliefern(&json!({"git": repo, "selbst": true})).is_some());
        assert!(ausliefern(&json!({"git": repo, "selbst": false})).is_none());
        assert!(ausliefern(&json!({"git": env!("CARGO_MANIFEST_DIR"), "selbst": true})).is_none());
        assert!(ausliefern(&json!({"git": null, "selbst": true})).is_none());
    }

    #[test]
    fn zerschnittenes_utf8() {
        let mut p = "a€".as_bytes()[..3].to_vec();
        assert_eq!((dekodieren(&mut p).as_str(), p.len()), ("a", 2));
        p.push(0xac);
        assert_eq!((dekodieren(&mut p).as_str(), p.len()), ("€", 0));
        p = vec![b'x', 0x80, 0xff, b'y'];
        assert_eq!(dekodieren(&mut p), "x\u{fffd}\u{fffd}y");
    }

    #[test]
    fn ein_und_ausgabe() {
        let l = Arc::new(crate::http::tests::stellwerk("terminal", "{}"));
        let skript = "$w = Read-Host 'Menü'; Write-Host \"$([char]27)[31mWahl=$w ä€\"; [Console]::Error.WriteLine('Fehlerkanal'); $n = Read-Host 'Name'; \"Hallo=$n\"; exit 3";
        let id = ausfuehren(&l, "attrappe", "irm test", skript, "u").unwrap();
        let s = warten(&l, &id, |s| text(s, "text").contains("Fehlerkanal"));
        assert!(text(&s, "text").starts_with("PS> irm test\n") && text(&s, "text").contains("Wahl=u ä€") && !text(&s, "text").contains('\u{1b}'));
        assert!(s["code"].is_null());
        eingabe(&l, &id, "Jörg\nx").unwrap();
        let s = warten(&l, &id, |s| !s["code"].is_null());
        assert!(text(&s, "text").contains("Hallo=Jörg x") && text(&s, "text").contains("Fehlerkanal"), "{s}");
        assert_eq!(s["code"], 3);
        let ende = s["ende"].as_u64().unwrap() as usize;
        assert_eq!(stand(&l, &id, ende).unwrap()["text"], "");
        assert_eq!(stand(&l, &id, ende + 99).unwrap()["text"], "");
        assert!(eingabe(&l, &id, "x").is_err() && stand(&l, "fehlt", 0).is_err() && stoppen(&l, "fehlt").is_err());
        {
            // vorn kappen, Zählung bleibt
            let mut alle = l.terminals.lock().unwrap();
            let t = alle.get_mut(&id).unwrap();
            t.anhaengen(&"z".repeat(MAX));
            assert_eq!((t.text.len(), t.weg + t.text.len()), (MAX / 2, ende + MAX));
        }
        // neues Terminal räumt das beendete weg; Stopp beendet es
        let neu = ausfuehren(&l, "attrappe", "irm test", "Start-Sleep 60", "1").unwrap();
        assert!(stand(&l, &id, 0).is_err());
        stoppen(&l, &neu).unwrap();
        assert_eq!(warten(&l, &neu, |s| !s["code"].is_null())["code"], 1);
        let _ = std::fs::remove_dir_all(&l.ordner);
    }
}
