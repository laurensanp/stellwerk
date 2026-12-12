//! Was etwas am PC tut: Projekte starten und stoppen, Dateien speichern, Projekte aufnehmen, Fenster öffnen.
//! Fenster und Programme gehen über ShellExecute: sonst erben sie die Standardausgabe des Stellwerks (sein Log).

use crate::http::Stellwerk;
use crate::projekte::{AUFGABE, hat_endung, klein, liste, name, text, variablen, zu_breit};
use regex::Regex;
use serde_json::{Value, json};
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::Ordering;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, PCWSTR};

pub const KEIN_FENSTER: u32 = 0x0800_0000; // CREATE_NO_WINDOW

/// Text als PowerShell-Zeichenkette in '…'; PowerShell beendet sie auch mit typografischen Anführungszeichen
pub fn ps_text(s: &str) -> String {
    let mut aus = String::from("'");
    for c in s.chars() {
        aus.push(c);
        if matches!(c, '\'' | '‘' | '’' | '‚' | '‛') {
            aus.push(c);
        }
    }
    aus + "'"
}

/// Programm ohne Fenster laufen lassen; seine Ausgabe, wenn es rechtzeitig mit 0 endet
pub fn lauf(befehl: &mut Command, sekunden: u64) -> Option<String> {
    let mut k = befehl.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).creation_flags(KEIN_FENSTER).spawn().ok()?;
    let mut aus = k.stdout.take()?;
    let leser = std::thread::spawn(move || {
        let mut b = vec![];
        let _ = aus.read_to_end(&mut b);
        b
    });
    let ende = Instant::now() + Duration::from_secs(sekunden);
    loop {
        match k.try_wait() {
            Ok(Some(s)) => return s.success().then(|| leser.join().ok()).flatten().map(|b| String::from_utf8_lossy(&b).into_owned()),
            Ok(None) if Instant::now() < ende => std::thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = k.kill();
                return None;
            }
        }
    }
}

pub fn powershell(skript: &str, sekunden: u64) -> Option<String> {
    lauf(Command::new("powershell").args(["-NoProfile", "-NonInteractive", "-STA", "-Command", skript]), sekunden)
}

/// wie ein Doppelklick; mit `parameter` und `ordner` für Programme
fn oeffnen(datei: &str, parameter: &str, ordner: &str) -> Result<(), String> {
    let o = HSTRING::from(ordner);
    let o = if ordner.is_empty() { PCWSTR::null() } else { PCWSTR(o.as_ptr()) };
    let r = unsafe { ShellExecuteW(None, PCWSTR::null(), &HSTRING::from(datei), &HSTRING::from(parameter), o, SW_SHOWNORMAL) };
    // laut Doku: über 32 heißt gestartet
    if r.0 as isize > 32 { Ok(()) } else { Err("Windows konnte es nicht starten.".into()) }
}

/// Explorer direkt: die Standardaktion für Ordner kann in der Registry „none“ sein
fn explorer(ordner: &str) -> Result<(), String> {
    oeffnen("explorer.exe", &format!("\"{ordner}\""), "")
}

/// sichtbares PowerShell-Fenster, das offen bleibt; `befehl` darf kein " enthalten
fn konsole(befehl: &str, ordner: &str) -> Result<(), String> {
    oeffnen("powershell.exe", &format!("-NoExit -Command \"{befehl}\""), ordner)
}

fn stoppen(l: &Stellwerk, p: &Value) -> Result<(), String> {
    let ich = std::process::id();
    let pids: Vec<String> =
        liste(p, "prozesse").iter().filter(|x| x["pid"] != ich).flat_map(|x| ["/PID".into(), x["pid"].to_string()]).collect();
    if !pids.is_empty() {
        lauf(Command::new("taskkill").arg("/F").args(pids), 30);
    }
    for _ in 0..20 {
        if liste(&l.finde(text(p, "name"), true)?, "prozesse").is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    Ok(())
}

fn starten(p: &Value) -> Result<(), String> {
    let starter = text(p, "starter");
    if starter.is_empty() {
        return Err("Weder Autostart-Eintrag noch Startdatei gefunden.".into());
    }
    if !liste(p, "prozesse").is_empty() {
        return Ok(());
    }
    match starter.strip_prefix(AUFGABE) {
        Some(a) => powershell(&format!("Start-ScheduledTask -TaskPath '\\' -TaskName {} -ErrorAction Stop", ps_text(a)), 30)
            .map(drop)
            .ok_or("Die geplante Aufgabe ließ sich nicht starten.".into()),
        None => oeffnen(starter, "", ""),
    }
}

/// Startet den eigenen Nachfolger und beendet sich; erst geht noch die Antwort raus, dann wird der Port frei.
fn neu_starten(l: &Stellwerk) -> Result<(), String> {
    // die eingespielte exe, nicht die umbenannte alte, die gerade läuft
    let neu = l.ordner.join("stellwerk.exe");
    let exe = if neu.is_file() { Ok(neu) } else { std::env::current_exe() };
    exe.and_then(|exe| Command::new(exe).current_dir(&l.ordner).creation_flags(0x8 | 0x200).spawn()) // DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP
        .map_err(|_| "Neustart hat nicht geklappt.")?;
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_millis(500));
        std::process::exit(0)
    });
    Ok(())
}

fn autostart(l: &Stellwerk, p: &Value) -> Result<(), String> {
    let (startup, starter) = (&l.projekte.startup, text(p, "starter"));
    let frei = |z: PathBuf| if z.exists() { Err(format!("{} gibt es schon.", z.display())) } else { Ok(z) };
    let Some(eintrag) = p["eintrag"].as_str() else {
        if starter.is_empty() || starter.starts_with(AUFGABE) {
            return Err("Keine Startdatei, auf die ein Autostart zeigen könnte.".into());
        }
        let lnk = frei(startup.join(format!("{}.lnk", text(p, "name"))))?;
        let skript = format!(
            "$ErrorActionPreference = 'Stop'; $l = (New-Object -ComObject WScript.Shell).CreateShortcut({}); \
             $l.TargetPath = {}; $l.WorkingDirectory = {}; $l.Save()",
            ps_text(&lnk.to_string_lossy()),
            ps_text(starter),
            ps_text(text(p, "ordner"))
        );
        return powershell(&skript, 30).map(drop).ok_or("Die Verknüpfung ließ sich nicht anlegen.".into());
    };
    let aus = l.projekte.hier.join("autostart-aus");
    let ordner = if p["autostart"] == true { &aus } else { startup };
    let ziel = frei(ordner.join(name(Path::new(eintrag))))?;
    std::fs::create_dir_all(ordner)
        .and_then(|()| std::fs::rename(eintrag, ziel))
        .map_err(|_| "Der Eintrag ließ sich nicht verschieben.".into())
}

fn ausfuehren(l: &Stellwerk, projekt: &str, was: &str) -> Result<(), String> {
    let p = l.finde(projekt, true)?;
    match was {
        "neustart" if p["selbst"] == true => neu_starten(l),
        "start" | "stop" if p["selbst"] == true => Err("Das Stellwerk startet und stoppt sich nicht selbst.".into()),
        "start" => starten(&p),
        "stop" => stoppen(l, &p),
        "neustart" => stoppen(l, &p).and_then(|()| starten(&l.finde(projekt, true)?)),
        "autostart" => autostart(l, &p),
        "ordner" => explorer(text(&p, "ordner")),
        "repo" if p["git"].is_string() => explorer(text(&p, "git")),
        "update" if p["repo"].is_string() => {
            konsole(&format!("irm https://raw.githubusercontent.com/{}/main/install.ps1 | iex", text(&p, "repo")), "")
        }
        _ => Err(format!("Aktion {was} geht hier nicht.")),
    }
}

/// `/api/aktion`
pub fn aktion(l: &Stellwerk, projekt: &str, was: &str) -> Result<(), String> {
    crate::log(&format!("Aktion {} {}", was.escape_debug(), projekt.escape_debug())); // wer hat was gestoppt
    l.projekte.still(projekt);
    let r = ausfuehren(l, projekt, was);
    let (wort, getan, art) = match was {
        "start" => ("Start", "gestartet", "an"),
        "stop" => ("Stop", "gestoppt", "aus"),
        "neustart" => ("Neustart", "neu gestartet", "info"),
        "autostart" => ("Autostart", "Autostart umgeschaltet", "info"),
        "update" => ("Update", "Installer geöffnet", "info"),
        _ => return r, // Ordner/Repo öffnen gehört nicht in den Verlauf
    };
    match &r {
        Ok(()) => l.projekte.ereignis(projekt, getan, art),
        Err(e) => l.projekte.ereignis(projekt, &format!("{wort} fehlgeschlagen: {e}"), "fehler"),
    }
    l.projekte.verwerfen();
    r
}

/// Pfad einer Einstellungsdatei; nur Dateien aus der Liste des Projekts, übers Netz nie Konten und Sitzungen.
pub fn einstellungspfad<'a>(p: &Value, datei: &'a str, lokal: bool) -> Result<&'a Path, &'static str> {
    let pfad = Path::new(datei);
    if !liste(p, "einstellungen").iter().any(|f| f == datei) {
        return Err("Keine Einstellungsdatei dieses Projekts.");
    }
    if !lokal && ["nutzer.json", "sitzungen.json"].contains(&name(pfad).to_lowercase().as_str()) {
        return Err("Diese Datei geht nur direkt am PC.");
    }
    Ok(pfad)
}

/// `/api/datei`
pub fn speichern(l: &Stellwerk, projekt: &str, datei: &str, inhalt: &str, lokal: bool) -> Result<(), String> {
    let pfad = einstellungspfad(&l.finde(projekt, false)?, datei, lokal)?;
    if hat_endung(pfad, &["json"]) {
        let v = serde_json::from_str(inhalt).map_err(|e| format!("Kein gültiges JSON (Zeile {}, Spalte {}).", e.line(), e.column()))?;
        if !lokal && crate::pruefen::maskiert(&v) {
            return Err("Die Datei enthält verdeckte Geheimnisse (***) und lässt sich nur direkt am PC speichern.".into());
        }
    } else if !lokal {
        return Err("Diese Datei geht nur direkt am PC.".into()); // wie beim Lesen: da lässt sich nichts maskieren
    }
    let inhalt = inhalt.replace("\r\n", "\n").replace('\n', "\r\n"); // die Seite bekommt und schickt \n
    crate::pruefen::ersetzen(pfad, inhalt.as_bytes()).map_err(|e| match e.kind() {
        std::io::ErrorKind::PermissionDenied => {
            format!("Keine Schreibrechte für {} (Admin nötig). Über Update im Installer ändern.", pfad.display())
        }
        _ => "Datei nicht schreibbar.".into(),
    })?;
    l.projekte.still(projekt);
    l.projekte.ereignis(projekt, &format!("{} gespeichert", name(pfad)), "info");
    Ok(())
}

/// `/api/projekt-neu`: Ordner als Projekt aufnehmen. Legt ihn auf Wunsch an, macht git init und trägt ihn in "projekte" ein,
/// wenn die Suche ihn nicht von selbst findet. Der Projektname ist der Ordnername. Übers Netz nur direkt unter ~\git.
pub fn projekt_neu(l: &Stellwerk, d: &Value, lokal: bool) -> Result<Value, String> {
    static NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[\w.\- ]{1,60}$").unwrap());
    static SPERRE: Mutex<()> = Mutex::new(());
    let _g = SPERRE.lock().unwrap();
    let roh = variablen(text(d, "ordner").trim());
    let roh = match roh.strip_prefix('~') {
        Some(r) if r.is_empty() || r.starts_with(['\\', '/']) => std::env::var("USERPROFILE").unwrap_or_default() + r,
        _ => roh,
    };
    // absolute() löst auch „..“ auf; ohne vollen Pfad davor zählte der Arbeitsordner des Stellwerks
    let p = Some(Path::new(&roh)).filter(|p| p.is_absolute()).and_then(|p| std::path::absolute(p).ok());
    let p: PathBuf = p.ok_or(r"Bitte einen vollständigen Ordnerpfad angeben, etwa %USERPROFILE%\git\MeinProjekt.")?.components().collect();
    // vor dem ersten Zugriff auf den Pfad: schon exists() meldet sich bei einem fremden \\server mit dem Windows-Konto an
    if !lokal && p.parent().map(klein) != Some(klein(&l.projekte.git)) {
        return Err(r"Übers Netz gehen nur Ordner direkt unter %USERPROFILE%\git. Alles andere bitte am PC hinzufügen.".into());
    }
    let (n, neu) = (name(&p), !p.exists());
    if !NAME.is_match(&n) {
        return Err("Der Ordnername (= Projektname) darf nur Buchstaben, Ziffern, Leerzeichen, . _ - enthalten.".into());
    }
    // was es noch nicht gibt, kann nichts umfassen
    if !neu && zu_breit(&p, &l.projekte.sperre()) {
        return Err(format!(
            "{} ist zu allgemein: „Stop“ würde alle Programme darin beenden. Bitte den Ordner des Projekts selbst wählen.",
            p.display()
        ));
    }
    if neu && d["anlegen"] != true {
        return Err(format!("{} gibt es nicht. Häkchen „Ordner anlegen“ setzen oder einen vorhandenen wählen.", p.display()));
    }
    if !neu && !p.is_dir() {
        return Err(format!("{} ist eine Datei, kein Ordner.", p.display()));
    }
    std::fs::create_dir_all(&p).map_err(|_| "Der Ordner ließ sich nicht anlegen.")?;
    if d["git"] == true && !p.join(".git").exists() {
        lauf(Command::new("git").arg("init").current_dir(&p), 30).ok_or("git init hat nicht geklappt.")?;
    }
    // Unter %LOCALAPPDATA% mit install.ps1 findet die Suche das Projekt selbst; alles andere kommt in die Liste
    if p.parent().map(klein) != Some(klein(&l.projekte.local)) || !p.join("install.ps1").is_file() {
        eintragen(l, &p)?;
    }
    l.projekte.ereignis(&n, if neu { "Projekt angelegt" } else { "Projekt hinzugefügt" }, "info");
    l.projekte.verwerfen();
    Ok(json!({"name": n, "ordner": p.to_string_lossy(), "angelegt": neu, "ok": true}))
}

fn eintragen(l: &Stellwerk, p: &Path) -> Result<(), String> {
    let datei = l.ordner.join("einstellungen.json");
    // strenger als `einst()`: was nicht lesbar ist, wird auch nicht überschrieben
    let mut einst = match std::fs::read_to_string(&datei) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Default::default(),
        r => match r.ok().and_then(|t| serde_json::from_str(t.trim_start_matches('\u{feff}')).ok()) {
            Some(Value::Object(m)) => m,
            _ => return Err("einstellungen.json ist kaputt oder nicht lesbar.".into()),
        },
    };
    let echt = p.canonicalize().ok();
    if l.projekte.zusatz_ordner(&einst).iter().any(|o| o.canonicalize().ok() == echt) {
        return Ok(());
    }
    let e = einst.entry("projekte").or_insert(Value::Null);
    if e.is_null() {
        *e = json!([]);
    }
    e.as_array_mut().ok_or("\"projekte\" in einstellungen.json ist keine Liste.")?.push(json!(p.to_string_lossy()));
    serde_json::to_vec_pretty(&einst)
        .map_err(Into::into)
        .and_then(|t| crate::pruefen::ersetzen(&datei, &t))
        .map_err(|_| "einstellungen.json ist nicht schreibbar.".into())
}

/// `/api/oeffnen`
pub fn schnellordner(l: &Stellwerk, was: &str) -> Result<(), String> {
    let o = match was {
        "autostart" => &l.projekte.startup,
        "local" => &l.projekte.local,
        "git" => &l.projekte.git,
        _ => return Err("Unbekannter Ordner.".into()),
    };
    explorer(&o.to_string_lossy())
}

/// `/api/ordner-waehlen`: leer, wenn der Dialog abgebrochen wurde
pub fn ordner_waehlen() -> Result<String, String> {
    const DIALOG: &str = r"
Add-Type -AssemblyName System.Windows.Forms
$f = New-Object System.Windows.Forms.Form -Property @{ TopMost = $true }
$d = New-Object System.Windows.Forms.FolderBrowserDialog -Property @{ Description = 'Projektordner für das Stellwerk wählen'; SelectedPath = $env:LOCALAPPDATA }
[Console]::OutputEncoding = [Text.Encoding]::UTF8
if ($d.ShowDialog($f) -eq 'OK') { $d.SelectedPath }
";
    powershell(DIALOG, 600)
        .map(|s| s.trim_start_matches('\u{feff}').trim().to_owned())
        .ok_or("Der Ordnerdialog ging nicht auf.".into())
}

fn auftrag(k: &Value, port: u16, schluessel: &Path) -> String {
    let oder = |feld: &str, leer: &'static str| Some(text(k, feld)).filter(|t| !t.is_empty()).unwrap_or(leer).to_owned();
    format!(
        "Aufgabe aus dem Stellwerk, Projekt {}: {}

{}

Wenn du fertig bist, verschieb die Karte im Stellwerk nach „Fertig“ und schreib in einem Satz dazu, was du gemacht hast.
Ersetze dafür nur den Satz in diesem PowerShell-Befehl:
Invoke-RestMethod http://localhost:{port}/api/karte -Method Post -Headers @{{'X-Stellwerk'='1'; 'X-Stellwerk-Schluessel'=\"$(Get-Content -LiteralPath {} -ErrorAction SilentlyContinue)\"}} \
-ContentType 'application/json; charset=utf-8' -Body ([Text.Encoding]::UTF8.GetBytes((@{{id={}; spalte=3; notiz_dazu='Claude: EIN SATZ'}} | ConvertTo-Json)))
",
        oder("projekt", "ohne Projekt"),
        text(k, "titel"),
        oder("notiz", "(keine Notiz)"),
        ps_text(&schluessel.to_string_lossy()),
        ps_text(text(k, "id"))
    )
}

/// Ruft `programm` mit dem Inhalt von `datei` als genau einem Argument auf; für `konsole()`, deshalb steht `"` als `\"`.
/// PowerShell 5 maskiert Anführungszeichen in Argumenten nicht: aus `" --option "` in einem Kartentext würde eine eigene
/// Option. Also selbst maskieren und nach `--%` einsetzen, dort rührt PowerShell nichts mehr an.
fn mit_auftrag(programm: &str, datei: &Path) -> String {
    format!(
        r#"$env:STELLWERK_AUFTRAG = (Get-Content -Raw -Encoding UTF8 -LiteralPath {}) -replace '(\\*)\x22', ('$1$1\' + [char]34); {programm} --% \"%STELLWERK_AUFTRAG%\""#,
        ps_text(&datei.to_string_lossy())
    )
}

/// `/api/claude`: öffnet ein PowerShell-Fenster im Repo des Projekts und startet Claude Code mit der Karte als Auftrag.
/// Der Auftrag geht über eine Datei, nicht über die Befehlszeile: so kann kein Kartentext den Befehl verändern.
pub fn claude(l: &Stellwerk, id: &str) -> Result<Value, String> {
    let pl = crate::planung::laden(&l.ordner);
    let k = liste(&pl, "karten").iter().find(|k| k["id"] == id).ok_or("Karte gibt es nicht.")?;
    let p = k["projekt"].as_str().and_then(|n| l.finde(n, false).ok()).unwrap_or_default();
    let ordner = p["git"].as_str().or(p["ordner"].as_str()).map_or_else(|| l.projekte.git.clone(), Into::into);
    let auftraege = std::env::temp_dir().join("stellwerk-claude");
    let datei = auftraege.join(format!("{}.md", id.chars().filter(char::is_ascii_alphanumeric).collect::<String>()));
    std::fs::create_dir_all(&auftraege)
        .and_then(|()| std::fs::write(&datei, auftrag(k, crate::PORT.load(Ordering::Relaxed), &l.ordner.join("api-schluessel.txt"))))
        .map_err(|_| "Die Auftragsdatei ließ sich nicht schreiben.")?;
    konsole(&mit_auftrag("claude", &datei), &ordner.to_string_lossy())?;
    if k["spalte"].as_u64().is_some_and(|s| s < 2) {
        crate::planung::karte(&l.ordner, &json!({"id": id, "spalte": 2}))?;
    }
    Ok(json!({"ordner": ordner.to_string_lossy()}))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Stellwerk, dessen Projektsuche, Autostart und Dateien nur einen Temp-Ordner kennen
    fn stellwerk(test: &str) -> (PathBuf, Stellwerk) {
        let mut l = crate::http::tests::stellwerk(test, "{}");
        let basis = l.ordner.clone();
        for d in [r"local\stellwerk", r"local\app", "roaming", "pf", "git", "startup"] {
            std::fs::create_dir_all(basis.join(d)).unwrap();
        }
        l.ordner = basis.join(r"local\stellwerk");
        let p = &mut l.projekte;
        (p.hier, p.local, p.appdata) = (l.ordner.clone(), basis.join("local"), basis.join("roaming"));
        (p.programme, p.git, p.startup) = (basis.join("pf"), basis.join("git"), basis.join("startup"));
        std::fs::write(basis.join(r"local\app\install.ps1"), "").unwrap();
        (basis, l)
    }

    #[test]
    fn auftrag_bleibt_ein_argument() {
        let o = std::env::temp_dir().join(format!("stellwerk-auftrag-{}", std::process::id()));
        std::fs::create_dir_all(&o).unwrap();
        let (text, echo) = ("Titel\" --gefaehrlich \"x\\\" y\n$(1) ende\n", o.join("echo.ps1"));
        std::fs::write(o.join("a.md"), text).unwrap();
        std::fs::write(&echo, "[Console]::Out.Write(\"$($args.Count)|\" + ($args -join '#'))").unwrap();
        let programm = format!("powershell -NoProfile -ExecutionPolicy Bypass -File {}", ps_text(&echo.to_string_lossy()));
        // wie in konsole(): der Befehl steht in Anführungszeichen
        let aus = Command::new("powershell").raw_arg(format!("-NoProfile -Command \"{}\"", mit_auftrag(&programm, &o.join("a.md")))).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&aus.stdout).replace("\r\n", "\n").trim_end(), format!("1|{text}").trim_end());
        let _ = std::fs::remove_dir_all(&o);
    }

    #[test]
    fn befehle() {
        assert_eq!(ps_text("a'b’c"), "'a''b’’c'");
        assert_eq!(powershell(&format!("[Console]::Out.Write({})", ps_text("x' ’; \"$(1)\" `")), 30).map(|s| s.len() > 10), Some(true));
        assert!(powershell("exit 3", 30).is_none());
        let t = Instant::now();
        assert!(powershell("Start-Sleep 30", 1).is_none() && t.elapsed() < Duration::from_secs(10));
        let a = auftrag(&json!({"id": "k'1", "titel": "'; calc; '", "projekt": null, "notiz": "{x}"}), 8091, Path::new(r"C:\l's\api-schluessel.txt"));
        assert!(a.contains("Projekt ohne Projekt: '; calc; '") && a.contains("{x}") && a.contains("localhost:8091/") && a.contains("@{id='k''1'; spalte=3")
            && a.contains(r"Get-Content -LiteralPath 'C:\l''s\api-schluessel.txt'"));
    }

    #[test]
    fn starten_stoppen_autostart() {
        let (basis, l) = stellwerk("aktion");
        let app = basis.join(r"local\app");
        // Attrappe: eine Kopie von ping, die sich nach 60 s selbst beendet
        let exe = app.join("attrappe.exe");
        std::fs::copy(Path::new(&std::env::var_os("SystemRoot").unwrap()).join(r"System32\PING.EXE"), &exe).unwrap();
        assert!(aktion(&l, "app", "start").is_err()); // noch keine Startdatei
        let vbs = format!("CreateObject(\"WScript.Shell\").Run \"\"\"{}\"\" -n 60 127.0.0.1\", 0", exe.display());
        std::fs::write(app.join("start.vbs"), vbs).unwrap();
        let pids = |warten: bool| {
            for _ in 0..40 {
                let p = l.finde("app", true).unwrap();
                let v: Vec<u64> = liste(&p, "prozesse").iter().filter(|x| text(x, "name").starts_with("attrappe")).filter_map(|x| x["pid"].as_u64()).collect();
                if !warten || !v.is_empty() {
                    return v;
                }
                std::thread::sleep(Duration::from_millis(250));
            }
            panic!("Attrappe läuft nicht");
        };
        aktion(&l, "app", "start").unwrap();
        let eins = pids(true);
        aktion(&l, "app", "start").unwrap(); // läuft schon
        assert_eq!(pids(true), eins);
        aktion(&l, "app", "neustart").unwrap();
        assert_ne!(pids(true), eins);
        aktion(&l, "app", "stop").unwrap();
        assert!(pids(false).is_empty());

        // Autostart: Verknüpfung anlegen, weglegen, zurückholen
        let lnk = basis.join(r"startup\app.lnk");
        let weg = l.ordner.join(r"autostart-aus\app.lnk");
        aktion(&l, "app", "autostart").unwrap();
        let p = l.finde("app", true).unwrap();
        assert!(lnk.exists() && p["autostart"] == true && p["eintrag"] == json!(lnk), "{p}");
        aktion(&l, "app", "autostart").unwrap();
        assert!(!lnk.exists() && weg.exists());
        std::fs::write(&lnk, "fremd").unwrap();
        assert!(aktion(&l, "app", "autostart").is_err()); // überschreibt nichts
        assert_eq!(std::fs::read_to_string(&lnk).unwrap(), "fremd");

        for (p, was) in [("stellwerk", "stop"), ("stellwerk", "start"), ("app", "repo"), ("app", "update"), ("app", "x"), ("fehlt", "stop")] {
            assert!(aktion(&l, p, was).is_err(), "{p} {was}");
        }
        // im Verlauf stehen die Aktionen, nicht zusätzlich „läuft“ und „beendet“
        let v = std::fs::read_to_string(l.ordner.join("verlauf.jsonl")).unwrap();
        assert!(v.contains("gestartet") && v.contains("gestoppt") && v.contains("Start fehlgeschlagen: Weder"));
        assert!(!v.contains("\"läuft\"") && !v.contains("\"beendet\""), "{v}");
        let _ = std::fs::remove_dir_all(&basis);
    }

    #[test]
    fn datei_speichern() {
        let (basis, l) = stellwerk("speichern");
        let app = basis.join(r"local\app");
        let (j, i) = (app.join("settings.json"), app.join("config.ini"));
        let alt = "{\"token\": \"geheim\"}";
        std::fs::write(&j, alt).unwrap();
        std::fs::write(&i, "a=1").unwrap();
        std::fs::write(app.join("nutzer.json"), "[]").unwrap();
        let s = |f: &Path, t: &str, lokal| speichern(&l, "app", f.to_str().unwrap(), t, lokal);
        assert!(s(&j, "{kaputt", true).is_err());
        assert!(s(&j, "{\"token\": \"***\"}", false).is_err());
        assert!(s(&j, "{\"a\": [{\"token\": \"\\u002a**\"}]}", false).is_err()); // auch anders geschrieben
        assert!(s(&i, "a=2", false).is_err() && s(&app.join("nutzer.json"), "[]", false).is_err());
        assert!(s(&app.join("install.ps1"), "x", true).is_err() && s(&app.join(r"..\app\settings.json"), "{}", true).is_err());
        assert_eq!(std::fs::read_to_string(&j).unwrap(), alt);
        s(&j, "{\"token\":\n\"neu\"}", false).unwrap();
        assert_eq!(std::fs::read_to_string(&j).unwrap(), "{\"token\":\r\n\"neu\"}");
        s(&i, "a=***\r\nb=2", true).unwrap();
        assert_eq!(std::fs::read_to_string(&i).unwrap(), "a=***\r\nb=2");
        assert!(!app.join("settings.json.neu").exists());
        let _ = std::fs::remove_dir_all(&basis);
    }

    #[test]
    fn projekt_aufnehmen() {
        let (basis, l) = stellwerk("neu");
        let einst = l.ordner.join("einstellungen.json");
        std::fs::write(&einst, "\u{feff}{\"port\": 1}").unwrap();
        let neu = |o: &Path, anlegen: bool| projekt_neu(&l, &json!({"ordner": o, "anlegen": anlegen, "git": anlegen}), true);
        let p = basis.join(r"woanders\Mein Projekt");
        assert!(neu(&p, false).is_err() && !p.exists());
        let r = neu(&p, true).unwrap();
        assert_eq!((&r["name"], &r["ordner"], &r["angelegt"]), (&json!("Mein Projekt"), &json!(p), &json!(true)));
        assert!(p.join(".git").is_dir());
        assert_eq!(neu(&p.join(r"..\mein projekt"), false).unwrap()["angelegt"], false); // schon drin: kein zweiter Eintrag
        neu(&basis.join(r"local\app"), false).unwrap(); // findet die Suche selbst
        let lesen = || serde_json::from_slice::<Value>(&std::fs::read(&einst).unwrap()).unwrap();
        assert_eq!(lesen(), json!({"port": 1, "projekte": [p]}));
        assert!(l.finde("Mein Projekt", false).is_ok());
        let profil = std::env::var("USERPROFILE").unwrap();
        for falsch in ["", "rel", r"C:rel", r"\x", r"C:\", r"C:\Windows", "%USERPROFILE%", "~", r"~\git\..", r"C:\Windows\Temp\..\..\Users", &format!(r"{profil}\git\a&b")] {
            assert!(projekt_neu(&l, &json!({"ordner": falsch, "anlegen": false}), true).is_err(), "{falsch}");
        }
        std::fs::write(basis.join("datei"), "").unwrap();
        assert!(neu(&basis.join("datei"), true).is_err());
        // übers Netz nur direkt unter git; die Meldung verrät keine Umgebungsvariablen
        let netz = |o: &Path| projekt_neu(&l, &json!({"ordner": o, "anlegen": true}), false);
        let git = basis.join("git");
        for falsch in [basis.join(r"woanders\drei"), git.clone(), git.join(r"a\b"), git.join(r"..\drei"), r"\\127.0.0.1\c$\x".into(),
            format!(r"\\?\{}\x", git.display()).into(), git.join("x:strom"), r"C:\%USERNAME%".into()] {
            let e = netz(&falsch).unwrap_err();
            assert!(!e.contains(&std::env::var("USERNAME").unwrap()), "{e}");
        }
        assert!(!basis.join(r"woanders\drei").exists() && std::fs::read_dir(&git).unwrap().next().is_none());
        assert_eq!(netz(&git.join("vier")).unwrap()["angelegt"], true);
        // kaputte Einstellungen bleiben, wie sie sind
        std::fs::write(&einst, "{kaputt").unwrap();
        assert!(neu(&basis.join(r"woanders\zwei"), true).is_err());
        assert_eq!(std::fs::read_to_string(&einst).unwrap(), "{kaputt");
        let _ = std::fs::remove_dir_all(&basis);
    }
}
