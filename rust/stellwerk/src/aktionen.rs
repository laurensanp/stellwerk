//! Was etwas am PC tut: Projekte starten und stoppen, Dateien speichern, Projekte aufnehmen, Fenster öffnen.
//! Fenster und Programme gehen über ShellExecute: sonst erben sie die Standardausgabe des Stellwerks (sein Log).

use crate::http::Stellwerk;
use crate::projekte::{AUFGABE, hat_endung, klein, liste, name, text, variablen, zu_breit};
use regex::Regex;
use serde_json::{Value, json};
use std::io::Read;
use std::os::windows::{ffi::OsStrExt, process::CommandExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::UI::Shell::{FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_WANTNUKEWARNING, SHFILEOPSTRUCTW, SHFileOperationW, ShellExecuteW};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, PCWSTR};

/// einstellungen.json lesen, ändern und schreiben immer nur einer
static EINTRAGEN: Mutex<()> = Mutex::new(());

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
pub fn konsole(befehl: &str, ordner: &str) -> Result<(), String> {
    oeffnen("powershell.exe", &format!("-NoExit -Command \"{befehl}\""), ordner)
}

fn stoppen(l: &Stellwerk, p: &Value) -> Result<(), String> {
    let ich = std::process::id();
    let pids: Vec<&Value> = liste(p, "prozesse").iter().map(|x| &x["pid"]).filter(|x| **x != ich).collect();
    if !pids.is_empty() {
        lauf(Command::new("taskkill").arg("/F").args(pids.iter().flat_map(|x| ["/PID".into(), x.to_string()])), 30);
    }
    let mut alte = false;
    for _ in 0..20 {
        let jetzt = l.finde(text(p, "name"), true)?;
        if liste(&jetzt, "prozesse").is_empty() {
            return Ok(());
        }
        alte = liste(&jetzt, "prozesse").iter().any(|x| pids.contains(&&x["pid"]));
        std::thread::sleep(Duration::from_millis(250));
    }
    if alte { Err("Es ließ sich nicht beenden. Es läuft vermutlich mit Admin-Rechten.".into()) } else { Ok(()) }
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
    let p = l.finde(projekt, false)?;
    let pfad = einstellungspfad(&p, datei, lokal)?;
    if hat_endung(pfad, &["json"]) {
        let v: Value = serde_json::from_str(inhalt).map_err(|e| format!("Kein gültiges JSON (Zeile {}, Spalte {}).", e.line(), e.column()))?;
        if p["selbst"] == true && name(pfad) == "einstellungen.json" && !v.is_object() {
            return Err("Die Einstellungen müssen in { } stehen.".into()); // alles andere gilt als kaputt, dann verlangt auch der PC eine Anmeldung
        }
        if !lokal && crate::pruefen::maskiert(&v) {
            return Err("Die Datei enthält verdeckte Geheimnisse (***) und lässt sich nur direkt am PC speichern.".into());
        }
    } else if !lokal {
        return Err("Diese Datei geht nur direkt am PC.".into()); // wie beim Lesen: da lässt sich nichts maskieren
    }
    if std::fs::read(pfad).is_ok_and(|b| String::from_utf8(b).is_err()) {
        return Err("Die Datei ist nicht in UTF-8 gespeichert, hier gingen ihre Umlaute verloren. Bitte in einem Editor ändern.".into());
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
    let _g = EINTRAGEN.lock().unwrap();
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

/// "projekte" in einstellungen.json ändern; was nicht lesbar ist, wird auch nicht überschrieben
fn eintraege_aendern(l: &Stellwerk, tun: impl FnOnce(&mut Vec<Value>)) -> Result<(), String> {
    let mut einst = l.einst().ok_or("einstellungen.json ist kaputt oder nicht lesbar.")?;
    let e = einst.entry("projekte").or_insert(Value::Null);
    if e.is_null() {
        *e = json!([]);
    }
    tun(e.as_array_mut().ok_or("\"projekte\" in einstellungen.json ist keine Liste.")?);
    serde_json::to_vec_pretty(&einst)
        .map_err(Into::into)
        .and_then(|t| crate::pruefen::ersetzen(&l.ordner.join("einstellungen.json"), &t))
        .map_err(|_| "einstellungen.json ist nicht schreibbar.".into())
}

fn eintragen(l: &Stellwerk, p: &Path) -> Result<(), String> {
    let einst = l.einst().ok_or("einstellungen.json ist kaputt oder nicht lesbar.")?;
    let echt = p.canonicalize().ok();
    if l.projekte.zusatz_ordner(&einst).iter().any(|o| o.canonicalize().ok() == echt) {
        return Ok(());
    }
    eintraege_aendern(l, |e| e.push(json!(p.to_string_lossy())))
}

/// `/api/projekt-weg`: Projekte austragen, mit `papierkorb` wandert auch ihr Ordner dorthin (nur am PC).
/// Eins, das nicht geht, hält die anderen nicht auf. Karten der Planung bleiben.
pub fn projekt_weg(l: &Stellwerk, d: &Value, lokal: bool) -> Result<Value, String> {
    let papierkorb = d["papierkorb"] == true;
    if papierkorb && !lokal {
        return Err("Ordner löschen geht nur direkt am PC. Aus dem Stellwerk entfernen geht auch von hier.".into());
    }
    let _g = EINTRAGEN.lock().unwrap();
    l.projekte.verwerfen(); // ob etwas läuft, muss frisch sein
    let einst = l.einst().ok_or("einstellungen.json ist kaputt oder nicht lesbar.")?;
    let projekte = l.projekte.liste(&einst).map_err(|_| "Projekte nicht lesbar.")?;
    let (mut weg, mut fehler) = (vec![], vec![]);
    for o in liste(d, "ordner").iter().filter_map(Value::as_str) {
        match austragen(l, &projekte, o, papierkorb) {
            Ok(()) => weg.push(o),
            Err(e) => fehler.push(json!({"ordner": o, "fehler": e})),
        }
    }
    l.projekte.verwerfen();
    Ok(json!({"weg": weg, "fehler": fehler}))
}

fn austragen(l: &Stellwerk, projekte: &[Value], ordner: &str, papierkorb: bool) -> Result<(), String> {
    let p = projekte.iter().find(|p| text(p, "ordner") == ordner).ok_or("Gibt es nicht mehr.")?;
    if p["zusatz"] != true || p["selbst"] == true {
        return Err("Findet das Stellwerk von selbst, bitte über den eigenen Installer entfernen.".into());
    }
    let pfad = Path::new(ordner);
    if papierkorb {
        if !liste(p, "prozesse").is_empty() {
            return Err("Läuft noch, bitte erst stoppen.".into());
        }
        if p["autostart"] == true {
            return Err("Startet noch mit Windows, bitte erst den Autostart ausschalten.".into());
        }
        let darin = projekte.iter().find(|q| text(q, "ordner") != ordner && Path::new(&text(q, "ordner").to_lowercase()).starts_with(klein(pfad)));
        if let Some(q) = darin {
            return Err(format!("Darin liegt auch das Projekt {}.", text(q, "name")));
        }
        in_papierkorb(pfad)?;
    }
    let gleich = |e: &Value| e.as_str().is_some_and(|e| klein(&Path::new(&variablen(e)).components().collect::<PathBuf>()) == klein(pfad));
    eintraege_aendern(l, |e| e.retain(|e| !gleich(e)))?;
    l.projekte.ereignis(text(p, "name"), if papierkorb { "Projekt entfernt, Ordner im Papierkorb" } else { "Projekt entfernt" }, "info");
    Ok(())
}

/// Passt etwas nicht in den Papierkorb, fragt Windows am PC nach, statt es endgültig zu löschen (FOF_WANTNUKEWARNING).
fn in_papierkorb(p: &Path) -> Result<(), String> {
    let von: Vec<u16> = p.as_os_str().encode_wide().chain([0, 0]).collect(); // die Liste endet mit zwei Nullen
    let mut op = SHFILEOPSTRUCTW {
        wFunc: FO_DELETE,
        pFrom: PCWSTR(von.as_ptr()),
        fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_WANTNUKEWARNING).0 as u16,
        ..Default::default()
    };
    let r = unsafe { SHFileOperationW(&mut op) };
    if r != 0 || op.fAnyOperationsAborted.as_bool() || p.exists() {
        return Err("Ließ sich nicht ganz in den Papierkorb legen. Ist noch eine Datei daraus offen?".into());
    }
    Ok(())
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
    fn befehle() {
        assert_eq!(ps_text("a'b’c"), "'a''b’’c'");
        assert_eq!(powershell(&format!("[Console]::Out.Write({})", ps_text("x' ’; \"$(1)\" `")), 30).map(|s| s.len() > 10), Some(true));
        assert!(powershell("exit 3", 30).is_none());
        let t = Instant::now();
        assert!(powershell("Start-Sleep 30", 1).is_none() && t.elapsed() < Duration::from_secs(10));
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

    /// Ein Prozess, den das Stellwerk nicht beenden darf (wie einer mit Admin-Rechten), gilt nicht als gestoppt
    #[test]
    fn stop_ohne_recht() {
        use std::os::windows::io::AsRawHandle;
        #[link(name = "advapi32")]
        unsafe extern "system" {
            fn ConvertStringSecurityDescriptorToSecurityDescriptorW(s: PCWSTR, version: u32, sd: *mut *mut std::ffi::c_void, n: *mut u32) -> i32;
            fn SetKernelObjectSecurity(h: *mut std::ffi::c_void, was: u32, sd: *mut std::ffi::c_void) -> i32;
        }
        let (basis, l) = stellwerk("stop");
        let exe = basis.join(r"local\app\attrappe.exe");
        std::fs::copy(r"C:\Windows\System32\PING.EXE", &exe).unwrap();
        let mut k = Command::new(&exe).args(["-n", "60", "127.0.0.1"]).stdout(Stdio::null()).spawn().unwrap();
        let mut sd = std::ptr::null_mut();
        // jeder darf nur abfragen und warten
        assert!(unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(windows::core::w!("D:(A;;0x101000;;;WD)"), 1, &mut sd, std::ptr::null_mut()) } != 0);
        assert!(unsafe { SetKernelObjectSecurity(k.as_raw_handle(), 4, sd) } != 0);
        let r = aktion(&l, "app", "stop");
        let lebt = k.try_wait().unwrap().is_none(); // als Admin beendet taskkill auch ihn
        let _ = (k.kill(), k.wait());
        assert_eq!(r.is_err(), lebt, "{r:?}");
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
        // ANSI aus einem alten Editor: die Seite zeigt statt der Umlaute nur Ersatzzeichen und schickte die zurück
        std::fs::write(&i, b"ort=K\xf6ln").unwrap();
        assert!(s(&i, "ort=K\u{fffd}ln\nb=2", true).is_err());
        assert_eq!(std::fs::read(&i).unwrap(), b"ort=K\xf6ln");
        let eigene = l.ordner.join("einstellungen.json");
        std::fs::write(&eigene, "{}").unwrap();
        let s = |t: &str| speichern(&l, "stellwerk", eigene.to_str().unwrap(), t, true);
        assert!(s("[]").unwrap_err().contains("{ }") && s("{\"port\": 8090}").is_ok());
        let _ = std::fs::remove_dir_all(&basis);
    }

    #[test]
    fn projekte_entfernen() {
        let (basis, l) = stellwerk("weg");
        let einst = l.ordner.join("einstellungen.json");
        let (a, b, c) = (basis.join(r"w\a, [1]"), basis.join(r"w\b"), basis.join(r"w\b\c"));
        for p in [&a, &b, &c] {
            std::fs::create_dir_all(p).unwrap();
            std::fs::write(p.join("x.txt"), "x").unwrap();
        }
        std::fs::write(&einst, json!({"port": 1, "projekte": [format!("{}\\", a.display()), b, c]}).to_string()).unwrap();
        let weg = |o: &[&Path], papierkorb: bool, lokal| projekt_weg(&l, &json!({"ordner": o, "papierkorb": papierkorb}), lokal);
        let lesen = || serde_json::from_slice::<Value>(&std::fs::read(&einst).unwrap()).unwrap();
        // selbst gefundene, das Stellwerk und Fremdes bleiben, auch wenn der Rest geht
        let (app, fremd) = (basis.join(r"local\app"), basis.join("roaming"));
        let r = weg(&[&app, &l.ordner, &fremd, &a], false, false).unwrap();
        assert_eq!((&r["weg"], r["fehler"].as_array().unwrap().len()), (&json!([a]), 3), "{r}");
        assert!(a.join("x.txt").exists() && app.exists() && l.ordner.exists() && fremd.exists());
        assert_eq!(lesen(), json!({"port": 1, "projekte": [b, c]}));
        // Papierkorb: nicht übers Netz, nicht mit einem anderen Projekt darin
        assert!(weg(&[&c], true, false).is_err() && c.exists());
        assert!(weg(&[&b], true, true).unwrap()["fehler"][0]["fehler"].as_str().unwrap().contains("Projekt c") && c.exists());
        assert_eq!(weg(&[&c], true, true).unwrap()["weg"], json!([c]));
        assert!(!c.exists() && b.join("x.txt").exists());
        assert_eq!(lesen(), json!({"port": 1, "projekte": [b]}));
        std::fs::write(&einst, "{kaputt").unwrap();
        assert!(weg(&[&b], true, true).is_err() && b.exists());
        assert_eq!(std::fs::read_to_string(&einst).unwrap(), "{kaputt");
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
