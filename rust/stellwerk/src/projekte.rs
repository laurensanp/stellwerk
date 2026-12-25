//! `/api/projekte`: Projektsuche, Prozess-Zuordnung, Hintergrund-Messung.
//! Schnell und langsam getrennt: der Schnappschuss (Befehlszeilen, Autostart, Ports, Aufgaben) und
//! die Live-Werte (CPU, RAM, „lebt noch“) laufen je in einer eigenen Schleife, solange jemand zuschaut.

use regex::Regex;
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};
use windows::Win32::Foundation::{CloseHandle, ERROR_INVALID_PARAMETER, FILETIME, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::{
    GetProcessTimes, GetSystemTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, WaitForSingleObject,
};

/// Vorsilbe für einen Start über die Aufgabenplanung
pub const AUFGABE: &str = "aufgabe:";
const KONFIG: [&str; 6] = ["json", "toml", "ini", "cfg", "yaml", "yml"];
const CODE: [&str; 5] = ["py", "ps1", "js", "vbs", "cs"];

macro_rules! muster {
    ($name:ident, $re:expr) => {
        pub static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($re).unwrap());
    };
}
muster!(EINST, r"(?i)^(einstellungen|settings|config)[^\\/]*\.(json|toml|ini|cfg|ya?ml)$");
muster!(TUNNEL, r"https://[\w.-]+\.trycloudflare\.com");
muster!(INSTALLER, r"(?i)raw\.githubusercontent\.com/([\w.-]+/[\w.-]+)/main/install\.ps1");
muster!(ORIGIN, r#"(?m)\[remote "origin"\][^\[]*?url\s*=\s*\S*github\.com[/:]([\w.-]+/[\w.-]+?)(?:\.git)?\s*$"#);
muster!(STARTER, r"(?i)^start[\w -]*\.(vbs|cmd|bat|lnk)$");
muster!(VARIABLE, r"%([^%]+)%|\$\{([^}]+)\}|\$(\w+)");

type Repos = Vec<(PathBuf, Option<String>)>;

#[derive(Default)]
pub struct Zustand {
    schnappschuss: Option<(Arc<Value>, Instant)>,
    /// PID -> (CPU in %, RAM in Byte) aus der letzten Live-Messung
    live: HashMap<u32, (f64, u64)>,
    /// PIDs, die seit dem letzten Schnappschuss beendet wurden
    tot: HashSet<u32>,
    /// Gesamtlast des PCs, leer bis zur ersten Messung
    pc: serde_json::Map<String, Value>,
    /// wann die Seite zuletzt gefragt hat; ohne Zuschauer ruhen die Schleifen
    beobachtet: Option<Instant>,
    projekt_pids: HashSet<u32>,
    /// Port -> Antwort von /api/status; selten fragen, sonst füllt jede Abfrage das Log des Projekts
    status: HashMap<u16, (Instant, Value)>,
    /// Projekt -> (PID von cloudflared, Adresse); das ganze Log nur lesen, bis cloudflared eine Minute läuft
    tunnel: HashMap<String, (u32, Option<String>)>,
    texte: HashMap<PathBuf, (SystemTime, Arc<str>)>,
    /// Projekt -> läuft, aus der letzten Abfrage
    pub laeuft: HashMap<String, bool>,
    /// Projekt -> letzte Aktion; danach erkannte Wechsel stammen von ihr und stehen schon im Verlauf
    pub letzte_aktion: HashMap<String, Instant>,
    pub updates: Option<(SystemTime, Vec<Value>)>,
    /// Repo -> offene Issues
    pub issues: HashMap<String, (SystemTime, Vec<Value>)>,
    /// Konto der gh-Anmeldung und ihre ungelesenen GitHub-Nachrichten
    pub gh_konto: Option<u64>,
    pub post: Option<(Instant, Vec<Value>)>,
    /// Termine je Kalender, mit dem Tag, für den sie gelten
    pub kalender: HashMap<String, (Instant, String, Value)>,
    /// Aufgaben und Dienste für den Autostart
    pub weitere: Option<(Instant, Vec<Value>)>,
}

pub struct Projekte {
    /// Installationsordner des Stellwerks
    pub hier: PathBuf,
    pub local: PathBuf,
    pub appdata: PathBuf,
    pub programme: PathBuf,
    pub startup: PathBuf,
    pub git: PathBuf,
    z: Mutex<Zustand>,
    pub verlauf_sperre: Mutex<()>,
}

fn umgebung(name: &str) -> PathBuf {
    std::env::var_os(name).map(Into::into).unwrap_or_default()
}

pub fn name(p: &Path) -> String {
    p.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// Vergleichsschlüssel: Windows unterscheidet bei Pfaden keine Groß-/Kleinschreibung
pub fn klein(p: &Path) -> String {
    p.to_string_lossy().to_lowercase()
}

/// Ordner als Präfix mit abschließendem Backslash, damit „app“ nicht auch „app2“ trifft
fn praefix(p: &Path) -> String {
    klein(p) + "\\"
}

pub fn hat_endung(p: &Path, liste: &[&str]) -> bool {
    p.extension().is_some_and(|e| liste.contains(&e.to_string_lossy().to_lowercase().as_str()))
}

fn inhalt(p: &Path) -> std::io::Result<Vec<PathBuf>> {
    Ok(std::fs::read_dir(p)?.flatten().map(|e| e.path()).collect())
}

fn unterordner(p: &Path) -> std::io::Result<Vec<PathBuf>> {
    Ok(inhalt(p)?.into_iter().filter(|d| d.is_dir()).collect())
}

pub fn dateien_in(p: &Path) -> Vec<PathBuf> {
    inhalt(p).unwrap_or_default().into_iter().filter(|f| f.is_file()).collect()
}

pub fn text<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or("")
}

pub fn liste<'a>(v: &'a Value, k: &str) -> &'a [Value] {
    v[k].as_array().map_or(&[], Vec::as_slice)
}

fn pid(v: &Value) -> u32 {
    v["pid"].as_u64().unwrap_or(0) as u32
}

fn runden(x: f64) -> f64 {
    (x * 100.0).round() / 100.0 + 0.0 // + 0.0: die leere Summe ist -0.0
}

/// wie os.path.expandvars: Unbekanntes bleibt stehen
pub fn variablen(s: &str) -> String {
    VARIABLE
        .replace_all(s, |c: &regex::Captures| {
            let n = c.iter().skip(1).flatten().next().map_or("", |m| m.as_str());
            std::env::var(n).unwrap_or_else(|_| c[0].to_owned())
        })
        .into_owned()
}

/// Ordner, auf den ein Autostart-Eintrag zeigt: der, der zuletzt vorkommt (erst Interpreter, dann Skript).
pub fn zuordnen<'a>(text: &str, ordner: impl IntoIterator<Item = &'a PathBuf>) -> Option<&'a PathBuf> {
    let t = text.to_lowercase();
    let mut beste: Option<(usize, &PathBuf)> = None;
    for o in ordner {
        if let Some(i) = t.rfind(&praefix(o))
            && beste.is_none_or(|(pos, _)| i > pos)
        {
            beste = Some((i, o));
        }
    }
    beste.map(|(_, o)| o)
}

/// Repo-Ordner gleichen Namens, sonst eins, dessen GitHub-Name zum Projekt oder zu seinem Installer passt.
fn passendes_repo<'a>(n: &str, installer: Option<&str>, repos: &'a Repos) -> Option<&'a PathBuf> {
    let n = n.to_lowercase();
    let kurz = |r: &str| r.rsplit('/').next().unwrap_or("").to_lowercase();
    let inst = installer.map(kurz);
    let treffer = repos.iter().find(|(d, _)| name(d).to_lowercase() == n).or_else(|| {
        repos.iter().find(|(_, r)| r.as_deref().is_some_and(|r| kurz(r) == n || Some(kurz(r)) == inst))
    });
    treffer.map(|(d, _)| d)
}

/// Ordner unter %APPDATA%, die der Code des Projekts beim Namen nennt und die nach dem Projekt heißen
/// (varmilo-rgb -> "VarmiloOverlay"). Ohne den Namensabgleich kämen fremde Ordner wie discord mit.
fn datenordner(projekt: &str, code: &[Arc<str>], roaming: &[PathBuf]) -> Vec<PathBuf> {
    let projekt = projekt.to_lowercase();
    let woerter: Vec<&str> =
        projekt.split(|c: char| !c.is_ascii_lowercase() && !c.is_ascii_digit()).filter(|w| w.len() >= 4).collect();
    let quote = |c: Option<char>| matches!(c, Some('"' | '\''));
    roaming
        .iter()
        .filter(|d| {
            let n = name(d);
            let blank: String = n.to_lowercase().chars().filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit()).collect();
            woerter.iter().any(|w| blank.contains(w))
                && code.iter().any(|t| {
                    t.match_indices(&n).any(|(i, _)| quote(t[..i].chars().next_back()) && quote(t[i + n.len()..].chars().next()))
                })
        })
        .cloned()
        .collect()
}

/// Ordner, die zu viel umfassen: Prozesse zählen zum Projekt, wenn ihr Pfad im Ordner liegt, „Stop“ beendet sie alle.
/// Laufwerk, Windows, Programme, Benutzerordner, AppData und alles darüber gehen deshalb nicht.
pub fn zu_breit(p: &Path, sperre: &[PathBuf]) -> bool {
    let Ok(p) = p.canonicalize() else { return true };
    p.parent().is_none() || sperre.iter().filter_map(|s| s.canonicalize().ok()).any(|s| s.starts_with(&p))
}

/// GET /api/status auf 127.0.0.1, Null bei allem außer 2xx mit JSON.
fn status_holen(port: u16) -> Value {
    let holen = || -> Option<Value> {
        let sek = Duration::from_secs(1);
        let mut c = std::net::TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), sek).ok()?;
        c.set_read_timeout(Some(sek)).ok()?;
        c.set_write_timeout(Some(sek)).ok()?;
        // HTTP/1.0: keine Antwort in Häppchen (chunked), Ende = Verbindung zu
        write!(c, "GET /api/status HTTP/1.0\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n").ok()?;
        status_lesen(c)
    };
    holen().unwrap_or(Value::Null)
}

fn status_lesen(c: impl Read) -> Option<Value> {
    let mut b = Vec::new();
    let mut c = c.take(1 << 20);
    let mut teil = [0u8; 8192];
    loop {
        let kopf = b.windows(4).position(|w| w == b"\r\n\r\n");
        if let Some(i) = kopf {
            let k = String::from_utf8_lossy(&b[..i]).to_lowercase();
            if !k.split_whitespace().nth(1).is_some_and(|s| s.starts_with('2')) {
                return None;
            }
            // Content-Length beachten: mancher Server lässt die Verbindung trotz „close“ offen
            let laenge = k.lines().find_map(|z| z.strip_prefix("content-length:")?.trim().parse::<usize>().ok());
            if let Some(body) = laenge.and_then(|n| b[i + 4..].get(..n)) {
                return serde_json::from_slice(body).ok();
            }
        }
        match c.read(&mut teil).ok()? {
            0 => return serde_json::from_slice(&b[kopf? + 4..]).ok(),
            n => b.extend_from_slice(&teil[..n]),
        }
    }
}

/// offen = auch aus dem Netz erreichbar
fn ports(s: &Value, projekte: &[Value]) -> Vec<Value> {
    let projekt: HashMap<u32, &str> =
        projekte.iter().flat_map(|p| liste(p, "prozesse").iter().map(|x| (pid(x), text(p, "name")))).collect();
    let namen: HashMap<u32, &str> = liste(s, "prozesse").iter().map(|p| (pid(p), text(p, "name"))).collect();
    let mut gruppen: Vec<(u64, u32, Vec<&str>)> = vec![];
    for x in liste(s, "ports") {
        let (port, pid, adr) = (x["port"].as_u64().unwrap_or(0), pid(x), text(x, "adr"));
        match gruppen.iter_mut().find(|g| (g.0, g.1) == (port, pid)) {
            Some(g) if g.2.contains(&adr) => {}
            Some(g) => g.2.push(adr),
            None => gruppen.push((port, pid, vec![adr])),
        }
    }
    gruppen.sort_by_key(|g| (!projekt.contains_key(&g.1), g.0));
    let offen = |a: &&str| !a.starts_with("127.") && *a != "::1";
    gruppen
        .iter()
        .map(|(port, pid, adr)| {
            json!({"port": port, "pid": pid, "prozess": namen.get(pid).unwrap_or(&"?"), "projekt": projekt.get(pid),
                   "adressen": adr, "offen": adr.iter().any(offen)})
        })
        .collect()
}

impl Projekte {
    pub fn neu(hier: &Path) -> Self {
        let appdata = umgebung("APPDATA");
        Projekte {
            hier: hier.into(),
            local: umgebung("LOCALAPPDATA"),
            startup: appdata.join(r"Microsoft\Windows\Start Menu\Programs\Startup"),
            appdata,
            programme: umgebung("ProgramFiles"),
            git: umgebung("USERPROFILE").join("git"),
            z: Mutex::default(),
            verlauf_sperre: Mutex::default(),
        }
    }

    pub fn z(&self) -> MutexGuard<'_, Zustand> {
        self.z.lock().unwrap()
    }

    /// letzter Schnappschuss, egal wie alt
    pub fn letzter(&self) -> Arc<Value> {
        let s = self.z().schnappschuss.as_ref().map(|(s, _)| s.clone());
        s.unwrap_or_else(|| self.aufnehmen())
    }

    /// nach einer Änderung: die nächste Abfrage schaut frisch nach
    pub fn verwerfen(&self) {
        self.z().schnappschuss = None;
    }

    pub fn aufnehmen(&self) -> Arc<Value> {
        let ordner = [&self.startup, &self.hier.join("autostart-aus")].map(|p| p.to_string_lossy().into_owned());
        let s = Arc::new(schnappschuss::aufnehmen(&ordner));
        let mut z = self.z();
        z.schnappschuss = Some((s.clone(), Instant::now()));
        z.tot.clear();
        s
    }

    /// Dateitext, neu gelesen nur bei anderer Änderungszeit; leer, wenn nicht lesbar
    pub fn lies(&self, p: &Path) -> Arc<str> {
        let Ok(m) = p.metadata().and_then(|m| m.modified()) else { return "".into() };
        if let Some((alt, t)) = self.z().texte.get(p)
            && *alt == m
        {
            return t.clone();
        }
        let Ok(b) = std::fs::read(p) else { return "".into() };
        let t: Arc<str> = String::from_utf8_lossy(&b).into();
        self.z().texte.insert(p.into(), (m, t.clone()));
        t
    }

    /// Lokale Repos unter ~/git mit ihrem GitHub-Namen aus origin (owner/repo oder None).
    fn git_repos(&self) -> Repos {
        let mut d = inhalt(&self.git).unwrap_or_default();
        d.sort_by_key(|p| klein(p));
        d.into_iter()
            .filter(|d| d.join(r".git\config").is_file())
            .map(|d| {
                let r = ORIGIN.captures(&self.lies(&d.join(r".git\config"))).map(|m| m[1].to_owned());
                (d, r)
            })
            .collect()
    }

    fn installer(&self, ordner: &Path) -> Option<String> {
        INSTALLER.captures(&self.lies(&ordner.join("install.ps1"))).map(|m| m[1].to_owned())
    }

    /// Ordner, die zu viel umfassen, siehe `zu_breit`
    pub fn sperre(&self) -> Vec<PathBuf> {
        let mut sperre: Vec<PathBuf> =
            ["SystemRoot", "ProgramFiles", "ProgramFiles(x86)", "ProgramData", "USERPROFILE"].map(umgebung).into();
        sperre.extend([self.local.clone(), self.appdata.clone(), self.git.clone()]);
        sperre.extend(self.local.parent().map(Into::into));
        sperre
    }

    /// Ordner aus "projekte" in einstellungen.json: für Projekte, die die automatische Suche nicht findet.
    pub fn zusatz_ordner(&self, einst: &serde_json::Map<String, Value>) -> Vec<PathBuf> {
        let sperre = self.sperre();
        let eintraege = einst.get("projekte").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str);
        eintraege
            .map(|e| Path::new(&variablen(e)).components().collect::<PathBuf>()) // vereinheitlicht „/“ und „\“ am Ende
            .filter(|p| p.is_dir() && !zu_breit(p, &sperre))
            .collect()
    }

    fn http_status(&self, port: u16) -> Value {
        if let Some((zeit, v)) = self.z().status.get(&port)
            && zeit.elapsed() < Duration::from_secs(60)
        {
            return v.clone();
        }
        let v = status_holen(port); // ohne Sperre: kann eine Sekunde dauern
        self.z().status.insert(port, (Instant::now(), v.clone()));
        v
    }

    fn tunnel_adresse(&self, projekt: &str, procs: &[&Value], log: Option<&PathBuf>) -> Option<String> {
        let p = procs.iter().find(|p| text(p, "name").eq_ignore_ascii_case("cloudflared.exe"))?;
        let cf = pid(p);
        let log = log?;
        if let Some((p, a)) = self.z().tunnel.get(projekt)
            && *p == cf
        {
            return a.clone();
        }
        let t = std::fs::read(log).ok()?;
        let a = TUNNEL.find_iter(&String::from_utf8_lossy(&t)).last().map(|m| m.as_str().to_owned());
        // in der ersten Minute steht oft noch keine Adresse im Log oder die vom vorigen Lauf
        if p["sek"].as_u64().unwrap_or(0) >= 60 {
            self.z().tunnel.insert(projekt.into(), (cf, a.clone()));
        }
        a
    }

    /// Antwort für die Seite: letzter Hintergrund-Schnappschuss plus Live-Werte.
    pub fn antwort(&self, einst: &serde_json::Map<String, Value>) -> std::io::Result<Value> {
        self.z().beobachtet = Some(Instant::now());
        let projekte = self.liste(einst)?;
        let pc = self.z().pc.clone();
        Ok(json!({"projekte": projekte, "pc": pc}))
    }

    /// für `/api/ports`: alle lauschenden TCP-Ports, die der Projekte zuerst
    pub fn ports(&self, projekte: &[Value]) -> Vec<Value> {
        ports(&self.letzter(), projekte)
    }

    pub fn liste(&self, einst: &serde_json::Map<String, Value>) -> std::io::Result<Vec<Value>> {
        let (letzter, mut tot, live) = {
            let z = self.z();
            (z.schnappschuss.clone(), z.tot.clone(), z.live.clone())
        };
        let s = match letzter {
            Some((s, zeit)) if zeit.elapsed() <= Duration::from_secs(10) => s,
            _ => {
                tot.clear();
                self.aufnehmen()
            }
        };
        let repos = self.git_repos();
        let roaming: Vec<PathBuf> = unterordner(&self.appdata)?.into_iter().filter(|d| name(d).chars().count() >= 5).collect();
        let zusatz = self.zusatz_ordner(einst);
        let mut lokal = unterordner(&self.local)?;
        lokal.extend(zusatz.iter().cloned());

        let mut eintraege: HashMap<String, &str> = HashMap::new();
        let mut gefunden: HashMap<String, PathBuf> = HashMap::new();
        for e in liste(&s, "eintraege") {
            if let Some(o) = zuordnen(text(e, "text"), &lokal) {
                eintraege.entry(klein(o)).or_insert(text(e, "pfad"));
                gefunden.entry(klein(o)).or_insert(o.clone());
            }
        }
        // Geplante Aufgaben (wie PhoneLock in %ProgramFiles%) zählen nur, wenn es dazu ein eigenes Repo gibt,
        // sonst kämen fremde Programme mit, die sich so starten.
        let pf = unterordner(&self.programme)?;
        let mut aufgaben: HashMap<String, Vec<&Value>> = HashMap::new();
        for a in liste(&s, "aufgaben") {
            if let Some(o) = zuordnen(text(a, "text"), lokal.iter().chain(&pf))
                && passendes_repo(&name(o), None, &repos).is_some()
            {
                aufgaben.entry(klein(o)).or_default().push(a);
                gefunden.entry(klein(o)).or_insert(o.clone());
            }
        }
        let selbst = self.local.join(name(&self.hier));
        for o in lokal.iter().filter(|o| o.join("install.ps1").is_file()).chain([&selbst]).chain(&zusatz) {
            gefunden.entry(klein(o)).or_insert(o.clone());
        }
        let mut gefunden: Vec<(String, PathBuf)> = gefunden.into_iter().filter(|(_, o)| o.is_dir()).collect();
        gefunden.sort_by_cached_key(|(k, o)| (name(o).to_lowercase(), k.clone()));

        let prozesse: Vec<(&Value, String, String)> = liste(&s, "prozesse")
            .iter()
            .filter(|p| !tot.contains(&pid(p)))
            .map(|p| (p, text(p, "cmd").to_lowercase(), text(p, "exe").to_lowercase()))
            .collect();
        let konto = std::env::var("USERNAME").unwrap_or_default().to_lowercase();
        let mut alle_pids = HashSet::new();
        let mut aus = vec![];
        for (schluessel, ordner) in &gefunden {
            let n = name(ordner);
            let vorn = praefix(ordner);
            let procs: Vec<&Value> =
                prozesse.iter().filter(|(_, cmd, exe)| cmd.contains(&vorn) || exe.starts_with(&vorn)).map(|(p, ..)| *p).collect();
            let pids: HashSet<u32> = procs.iter().map(|p| pid(p)).collect();
            alle_pids.extend(&pids);
            let werte: Vec<(f64, u64)> = procs
                .iter()
                .map(|p| live.get(&pid(p)).copied().unwrap_or_else(|| (0.0, p["ram"].as_u64().unwrap_or(0))))
                .collect();
            let meine = aufgaben.get(schluessel).map_or(&[][..], Vec::as_slice);
            let pp: BTreeSet<(u16, &str)> = liste(&s, "ports")
                .iter()
                .filter(|x| pids.contains(&pid(x)))
                .map(|x| (x["port"].as_u64().unwrap_or(0) as u16, text(x, "adr")))
                .collect();
            let eigene = dateien_in(ordner);
            let code: Vec<Arc<str>> = eigene.iter().filter(|f| hat_endung(f, &CODE)).map(|f| self.lies(f)).collect();
            let mut daten = datenordner(&n, &code, &roaming);
            // PhoneLock: Programm in %ProgramFiles%, Log unter %LOCALAPPDATA%
            if ordner.parent().map(klein) != Some(klein(&self.local)) && self.local.join(&n).is_dir() {
                daten.push(self.local.join(&n));
            }
            let dateien: Vec<PathBuf> = eigene.iter().cloned().chain(daten.iter().flat_map(|d| dateien_in(d))).collect();
            let mut logs: Vec<&PathBuf> = dateien.iter().filter(|f| hat_endung(f, &["log"])).collect();
            logs.sort_by_cached_key(|f| std::cmp::Reverse(f.metadata().and_then(|m| m.modified()).ok()));
            let mut einst: Vec<(bool, String, &PathBuf)> = dateien
                .iter()
                .filter(|f| hat_endung(f, &KONFIG))
                .map(|f| (!EINST.is_match(&name(f)), name(f).to_lowercase(), f))
                .filter(|(_, n, _)| !n.contains(".default.") && !n.starts_with("package"))
                .collect();
            einst.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
            let mut installer = self.installer(ordner);
            let git = passendes_repo(&n, installer.as_deref(), &repos);
            if installer.is_none() {
                installer = git.and_then(|g| self.installer(g)); // z. B. better-presence: Installer nur im Repo
            }
            let eintrag = eintraege.get(schluessel).copied();
            // Start über eine Aufgabe nur, wenn sie unter dem eigenen Konto läuft; SYSTEM-Aufgaben bräuchten Admin.
            let starter = eintrag
                .map(str::to_owned)
                .or_else(|| eigene.iter().find(|f| STARTER.is_match(&name(f))).map(|f| f.to_string_lossy().into_owned()))
                .or_else(|| {
                    let a = meine.iter().find(|a| text(a, "benutzer").to_lowercase().rsplit('\\').next() == Some(&konto))?;
                    Some(format!("{AUFGABE}{}", text(a, "name")))
                });
            aus.push(json!({
                "name": n,
                "ordner": ordner.to_string_lossy(),
                "selbst": *schluessel == klein(&selbst),
                "zusatz": zusatz.iter().any(|z| klein(z) == *schluessel), // nur die lassen sich hier entfernen
                "daten": daten.iter().map(|d| d.to_string_lossy()).collect::<Vec<_>>(),
                "aufgaben": meine.iter().map(|a| json!({"name": a["name"], "zustand": a["zustand"], "zuletzt": a["zuletzt"],
                                                        "ergebnis": a["ergebnis"]})).collect::<Vec<_>>(),
                "eintrag": eintrag,
                "starter": starter,
                "autostart": eintrag.is_some_and(|e| Path::new(e).parent().map(klein) == Some(klein(&self.startup))),
                "prozesse": procs.iter().zip(&werte).map(|(p, (cpu, ram))| json!({"pid": p["pid"], "name": p["name"], "sek": p["sek"],
                                                                                 "cpu": runden(*cpu), "ram": ram})).collect::<Vec<_>>(),
                "cpu": runden(werte.iter().map(|w| w.0).sum()),
                "ram": werte.iter().map(|w| w.1).sum::<u64>(),
                "ports": pp.iter().map(|(a, b)| json!({"port": a, "adr": b})).collect::<Vec<_>>(),
                "status": pp.iter().map(|(a, _)| self.http_status(*a)).find(|v| !v.is_null()),
                "tunnel": self.tunnel_adresse(&n, &procs, logs.first().copied()),
                "log": logs.first().map(|f| f.to_string_lossy()),
                "einstellungen": einst.iter().map(|(_, _, f)| f.to_string_lossy()).collect::<Vec<_>>(),
                "repo": installer,
                "git": git.map(|g| g.to_string_lossy()),
            }));
        }
        self.z().projekt_pids = alle_pids;
        self.zustaende_merken(&aus);
        Ok(aus)
    }

    fn zuschauer(&self) -> bool {
        self.z().beobachtet.is_some_and(|t| t.elapsed() < Duration::from_secs(30))
    }

    /// Startet die beiden Hintergrund-Schleifen.
    pub fn schleifen(l: &Arc<crate::http::Stellwerk>) {
        let a = Arc::clone(l);
        std::thread::spawn(move || {
            loop {
                if a.projekte.zuschauer() {
                    a.projekte.aufnehmen();
                }
                std::thread::sleep(Duration::from_millis(500));
            }
        });
        let b = Arc::clone(l);
        std::thread::spawn(move || {
            let mut m = Messung::default();
            loop {
                if b.projekte.zuschauer() {
                    m.messen(&b.projekte);
                }
                std::thread::sleep(Duration::from_secs(1));
            }
        });
    }
}

enum Werte {
    /// CPU-Sekunden, Arbeitssatz in Byte
    Lebt(f64, u64),
    Tot,
    KeinZugriff,
}

/// Live-Messung; gehört allein ihrer Schleife.
#[derive(Default)]
struct Messung {
    /// bleiben offen, damit eine neu vergebene PID nicht verwechselt wird
    griffe: HashMap<u32, HANDLE>,
    /// PID -> (CPU-Sekunden, Zeitpunkt)
    cpu_vorher: HashMap<u32, (f64, Instant)>,
    /// (Leerlauf, gesamt) in 100 ns
    sys_vorher: Option<(u64, u64)>,
}

fn dauer(f: FILETIME) -> u64 {
    (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64
}

/// CPU-Last in % seit der letzten Messung (100 = alle Kerne voll); 0 beim ersten Blick und bei neu vergebener PID
fn last(alt: Option<&(f64, Instant)>, cpu: f64, jetzt: Instant, kerne: f64) -> f64 {
    match alt {
        Some((c, t)) if cpu >= *c && jetzt > *t => (cpu - c) / (jetzt - *t).as_secs_f64() / kerne * 100.0,
        _ => 0.0,
    }
}

impl Messung {
    fn schliessen(&mut self, pid: u32) {
        if let Some(h) = self.griffe.remove(&pid) {
            let _ = unsafe { CloseHandle(h) };
        }
    }

    fn prozess(&mut self, pid: u32) -> Werte {
        let h = match self.griffe.get(&pid) {
            Some(h) => *h,
            None => match unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE, false, pid) } {
                Ok(h) => {
                    self.griffe.insert(pid, h);
                    h
                }
                // PID gibt es nicht mehr; sonst z. B. Admin-Prozess
                Err(e) if e.code() == ERROR_INVALID_PARAMETER.to_hresult() => return Werte::Tot,
                Err(_) => return Werte::KeinZugriff,
            },
        };
        if unsafe { WaitForSingleObject(h, 0) } == WAIT_OBJECT_0 {
            self.schliessen(pid);
            return Werte::Tot;
        }
        let [mut a, mut b, mut kernel, mut nutzer] = [FILETIME::default(); 4];
        let mut m = PROCESS_MEMORY_COUNTERS::default();
        let gr = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        let ok = unsafe {
            GetProcessTimes(h, &mut a, &mut b, &mut kernel, &mut nutzer).is_ok() && K32GetProcessMemoryInfo(h, &mut m, gr).as_bool()
        };
        if !ok {
            return Werte::KeinZugriff;
        }
        Werte::Lebt((dauer(kernel) + dauer(nutzer)) as f64 / 1e7, m.WorkingSetSize as u64)
    }

    fn messen(&mut self, p: &Projekte) {
        let pids = p.z().projekt_pids.clone();
        let jetzt = Instant::now();
        let kerne = std::thread::available_parallelism().map_or(1.0, |n| n.get() as f64);
        let (mut live, mut tot, mut cpu_neu) = (HashMap::new(), vec![], HashMap::new());
        for &pid in &pids {
            match self.prozess(pid) {
                Werte::Tot => tot.push(pid),
                Werte::KeinZugriff => {}
                Werte::Lebt(cpu, ram) => {
                    live.insert(pid, (last(self.cpu_vorher.get(&pid), cpu, jetzt, kerne), ram));
                    cpu_neu.insert(pid, (cpu, jetzt));
                }
            }
        }
        self.cpu_vorher = cpu_neu;
        let weg: Vec<u32> = self.griffe.keys().filter(|k| !pids.contains(k)).copied().collect();
        weg.into_iter().for_each(|k| self.schliessen(k));

        let [mut leer, mut kernel, mut nutzer] = [FILETIME::default(); 3];
        let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        unsafe {
            let _ = GetSystemTimes(Some(&mut leer), Some(&mut kernel), Some(&mut nutzer));
            let _ = GlobalMemoryStatusEx(&mut m);
        }
        let neu = (dauer(leer), dauer(kernel) + dauer(nutzer)); // Kernelzeit enthält die Leerlaufzeit
        let alt = self.sys_vorher.replace(neu);

        let mut z = p.z();
        z.live = live;
        z.tot.extend(tot);
        match alt {
            Some(a) if neu.1 > a.1 => {
                let cpu = 100.0 * (1.0 - neu.0.saturating_sub(a.0) as f64 / (neu.1 - a.1) as f64);
                z.pc.insert("cpu".into(), json!(cpu));
            }
            _ => {
                z.pc.entry("cpu").or_insert(json!(0.0));
            }
        }
        z.pc.insert("ram".into(), json!(m.ullTotalPhys - m.ullAvailPhys));
        z.pc.insert("ram_gesamt".into(), json!(m.ullTotalPhys));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pfade(p: &[&str]) -> Vec<PathBuf> {
        p.iter().map(Into::into).collect()
    }

    #[test]
    fn zuordnung() {
        let o = pfade(&[r"C:\L\app", r"C:\L\app2", r"C:\L\Python"]);
        assert_eq!(zuordnen(r#""C:\l\python\pythonw.exe" "c:\l\APP2\x.py""#, &o), Some(&o[1])); // zuletzt genannt
        assert_eq!(zuordnen(r"C:\L\app3\x.py", &o), None);

        let repos: Repos = vec![(r"C:\git\a".into(), Some("ich/PhoneLock".into())), (r"C:\git\B".into(), None)];
        assert_eq!(passendes_repo("b", None, &repos), Some(&repos[1].0));
        assert_eq!(passendes_repo("phonelock", None, &repos), Some(&repos[0].0));
        assert_eq!(passendes_repo("x", Some("ich/phonelock"), &repos), Some(&repos[0].0));
        assert_eq!(passendes_repo("x", None, &repos), None);

        let roaming = pfade(&[r"C:\R\VarmiloOverlay", r"C:\R\discord", r"C:\R\VarmiloAlt"]);
        let code = ["a = 'VarmiloOverlay'; b = \"discord\"; c = VarmiloAlt".into()];
        assert_eq!(datenordner("varmilo-rgb", &code, &roaming), roaming[..1]);
    }

    #[test]
    fn ports_gruppiert() {
        let s = json!({"prozesse": [{"pid": 1, "name": "a.exe"}], "ports": [
            {"pid": 9, "port": 80, "adr": "0.0.0.0"}, {"pid": 1, "port": 90, "adr": "127.0.0.1"}, {"pid": 9, "port": 80, "adr": "::"},
            {"pid": 1, "port": 90, "adr": "::1"}, {"pid": 9, "port": 80, "adr": "::"}]});
        let p = ports(&s, &[json!({"name": "A", "prozesse": [{"pid": 1}]})]);
        assert_eq!(p, [
            json!({"port": 90, "pid": 1, "prozess": "a.exe", "projekt": "A", "adressen": ["127.0.0.1", "::1"], "offen": false}),
            json!({"port": 80, "pid": 9, "prozess": "?", "projekt": null, "adressen": ["0.0.0.0", "::"], "offen": true}),
        ]);
    }

    #[test]
    fn muster_und_variablen() {
        let m = |t: &str| ORIGIN.captures(t).map(|m| m[1].to_owned());
        assert_eq!(m("[remote \"origin\"]\r\n\turl = https://github.com/a/b.git\r\n\tfetch = x\r\n").as_deref(), Some("a/b"));
        assert_eq!(m("[remote \"origin\"]\n\turl = git@github.com:a/b.c\n").as_deref(), Some("a/b.c"));
        assert_eq!(m("[remote \"x\"]\n\turl = https://github.com/a/b\n"), None);
        let w = std::env::var("SystemRoot").unwrap();
        assert_eq!(variablen(r"%SystemRoot%\a ${SystemRoot} $SystemRoot %GIBTESNICHT_X%"), format!(r"{w}\a {w} {w} %GIBTESNICHT_X%"));
    }

    #[test]
    fn zu_breite_ordner() {
        let win = PathBuf::from(std::env::var("SystemRoot").unwrap());
        let sperre = [win.join("System32")];
        assert!(zu_breit(Path::new(r"C:\"), &[]));
        assert!(zu_breit(&win, &sperre) && zu_breit(Path::new(&klein(&win)), &sperre)); // darüber, auch anders geschrieben
        assert!(zu_breit(&win.join("System32"), &sperre));
        assert!(!zu_breit(&win.join(r"System32\drivers"), &sperre));
    }

    #[test]
    fn status_antworten() {
        let l = |t: &'static str| status_lesen(t.as_bytes());
        assert_eq!(l("HTTP/1.1 200 OK\r\nContent-Length: 7\r\n\r\n{\"a\":1}rest"), Some(json!({"a": 1})));
        assert_eq!(l("HTTP/1.0 200 OK\r\n\r\n{\"a\":1}"), Some(json!({"a": 1})));
        assert_eq!(l("HTTP/1.0 404 Not Found\r\n\r\n{\"a\":1}"), None);
        assert_eq!(l("HTTP/1.0 200 OK\r\n\r\n<html>"), None);
        assert_eq!(l("HTTP/1.0 200 OK\r\nContent-Le"), None);
        assert_eq!(l("HTTP/1.0 200 OK\r\nContent-Length: 18446744073709551615\r\n\r\n{"), None);

        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        let t = std::thread::spawn(move || {
            let (mut c, _) = server.accept().unwrap();
            let _ = c.read(&mut [0; 1024]).unwrap();
            c.write_all(b"HTTP/1.0 200 OK\r\nContent-Length: 8\r\n\r\n{\"ok\":1}").unwrap();
            c // Verbindung bleibt offen: Content-Length muss reichen
        });
        assert_eq!(status_holen(port), json!({"ok": 1}));
        drop(t.join());
        assert_eq!(status_holen(port), Value::Null); // niemand lauscht mehr
    }

    #[test]
    fn tunnel_erst_nach_dem_start_gemerkt() {
        let log = std::env::temp_dir().join(format!("stellwerk-tunnel-{}.log", std::process::id()));
        let p = Projekte::neu(Path::new("."));
        let a = |sek: u32| p.tunnel_adresse("x", &[&json!({"name": "cloudflared.exe", "pid": 5, "sek": sek})], Some(&log));
        std::fs::write(&log, "gestern https://alt.trycloudflare.com\n").unwrap();
        a(1); // die neue Adresse steht noch nicht da
        std::fs::write(&log, "gestern https://alt.trycloudflare.com\nheute https://neu.trycloudflare.com\n").unwrap();
        assert_eq!(a(4).as_deref(), Some("https://neu.trycloudflare.com"));
        a(60);
        std::fs::write(&log, "").unwrap();
        assert_eq!(a(90).as_deref(), Some("https://neu.trycloudflare.com"), "danach nicht mehr das ganze Log lesen");
        let _ = std::fs::remove_file(&log);
    }

    #[test]
    fn cpu_last() {
        let t = Instant::now();
        let spaeter = t + Duration::from_secs(2);
        assert!(runden([0.0; 0].iter().sum()).is_sign_positive());
        assert_eq!(last(None, 5.0, t, 4.0), 0.0);
        assert_eq!(last(Some(&(1.0, t)), 5.0, spaeter, 4.0), 50.0);
        assert_eq!(last(Some(&(9.0, t)), 5.0, spaeter, 4.0), 0.0); // PID neu vergeben
    }

    #[test]
    fn projekt_mit_prozess() {
        let basis = std::env::temp_dir().join(format!("stellwerk-projekte-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&basis);
        let app = basis.join(r"local\app");
        for d in [r"local\app", "roaming", "pf", r"git\app\.git", "startup"] {
            std::fs::create_dir_all(basis.join(d)).unwrap();
        }
        std::fs::write(basis.join(r"git\app\.git\config"), "[remote \"origin\"]\n\turl = https://github.com/ich/app.git\n").unwrap();
        for (f, t) in [
            ("install.ps1", "irm https://raw.githubusercontent.com/ich/app/main/install.ps1"),
            ("a.log", ""),
            ("andere.json", "{}"),
            ("package.json", "{}"),
            ("settings.json", "{}"),
        ] {
            std::fs::write(app.join(f), t).unwrap();
        }
        let mut p = Projekte::neu(&basis);
        (p.local, p.appdata, p.programme) = (basis.join("local"), basis.join("roaming"), basis.join("pf"));
        (p.startup, p.git) = (basis.join("startup"), basis.join("git"));
        let ich = std::process::id();
        let exe = app.join("app.exe");
        let s = json!({
            "eintraege": [{"pfad": basis.join(r"startup\app.lnk"), "text": exe}],
            "prozesse": [{"pid": ich, "name": "app.exe", "exe": exe, "cmd": "", "sek": 1, "ram": 5}],
            "ports": [], "aufgaben": [],
        });
        p.z().schnappschuss = Some((Arc::new(s), Instant::now()));
        let l = p.liste(&Default::default()).unwrap();
        assert_eq!(l.len(), 1); // den stellwerk-Ordner gibt es hier nicht
        let a = &l[0];
        assert_eq!((&a["name"], &a["repo"], &a["autostart"]), (&json!("app"), &json!("ich/app"), &json!(true)));
        assert_eq!(a["git"], json!(basis.join(r"git\app")));
        assert_eq!(a["prozesse"].as_array().unwrap().len(), 1);
        assert_eq!(a["einstellungen"], json!([app.join("settings.json"), app.join("andere.json")]));
        assert_eq!(a["log"], json!(app.join("a.log")));
        // Live-Messung: der eigene Prozess lebt, sein RAM kommt jetzt von Windows
        Messung::default().messen(&p);
        assert!(p.liste(&Default::default()).unwrap()[0]["ram"].as_u64().unwrap() > 100_000);
        assert!(p.z().pc["ram_gesamt"].as_u64().unwrap() > 1 << 30);
        // beendet: verschwindet sofort, nicht erst mit dem nächsten Schnappschuss
        p.z().tot.insert(ich);
        assert_eq!(p.liste(&Default::default()).unwrap()[0]["prozesse"], json!([]));
        // und steht genau einmal im Verlauf; der erste Blick hat nichts gemeldet
        let v = p.verlauf(&p.liste(&Default::default()).unwrap()).unwrap();
        assert_eq!(v["ereignisse"].as_array().unwrap().len(), 1);
        assert_eq!((&v["ereignisse"][0]["p"], &v["ereignisse"][0]["text"]), (&json!("app"), &json!("beendet")));
        assert_eq!(v["logs"][0]["zeilen"], json!([]));
        let _ = std::fs::remove_dir_all(&basis);
    }
}
