//! `/api/programme` und `/api/programm`: die Programme, die gerade auf dem PC offen sind, mit ihren Fenstern, und was man
//! mit ihnen tun kann: nach vorn holen, schließen, Beenden erzwingen.
//!
//! Prozesse kommen aus dem Schnappschuss, den auch die Projekte nutzen, Fenster und Symbole aus fenster.rs. `gruppieren`
//! macht daraus Programme und kommt ohne Windows aus. Gezeichnet wird in web/seite.html.
//! Befehle gelten nur für Programme aus einer frischen Liste: Pfade und Fenster von außen werden nie direkt benutzt.

use crate::fenster::{self, Fenster};
use crate::http::Stellwerk;
use crate::projekte::{liste, text, zu_breit};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

#[derive(Debug, Default)]
struct Programm {
    /// Pfad der exe in Kleinbuchstaben
    id: String,
    exe: PathBuf,
    pids: Vec<u32>,
    fenster: Vec<Fenster>,
    sek: u64,
    ram: u64,
    /// % des ganzen PCs
    cpu: f64,
    /// gehört zu Windows: schließen ja, abschießen nein
    windows: bool,
}

/// Was `gruppieren` neben Prozessen und Fenstern wissen muss
struct Umfeld<'a> {
    ich: u32,
    /// in Kleinbuchstaben, mit \ am Ende
    windir: String,
    /// Prozesse der Projekte; die haben ihre eigene Seite mit Start und Stop
    projekt_pids: HashSet<u32>,
    cpu: &'a HashMap<u32, f64>,
    /// Ordner mit vielen fremden Programmen, etwa C:\Program Files
    zu_breit: &'a dyn Fn(&Path) -> bool,
}

/// Ein Programm ist eine exe mit allen ihren Prozessen. Helfer ohne Fenster, die es selbst aus seinem eigenen Ordner
/// gestartet hat (Steam: steamwebhelper.exe), zählen mit. Ohne Fenster bleibt übrig, was weder Windows noch Projekt ist.
fn gruppieren(prozesse: &[Value], mut alle: Vec<Fenster>, u: &Umfeld) -> Vec<Programm> {
    let pid = |p: &Value| p["pid"].as_u64().unwrap_or(0) as u32;
    let sitzung = prozesse.iter().find(|p| pid(p) == u.ich).map(|p| &p["sitzung"]);
    let meine: HashMap<u32, (&Value, String)> = prozesse
        .iter()
        .filter(|p| Some(&p["sitzung"]) == sitzung && !text(p, "exe").is_empty())
        .map(|p| (pid(p), (p, text(p, "exe").to_lowercase())))
        .collect();
    let mit_fenster: HashSet<&str> = alle.iter().filter_map(|f| Some(meine.get(&f.pid)?.1.as_str())).collect();
    let haupt = |pid: u32| -> &str {
        let mut id = meine[&pid].1.as_str();
        let mut p = pid;
        // höchstens so viele Schritte wie Prozesse: vergebene PIDs können im Kreis zeigen
        for _ in 0..meine.len() {
            if mit_fenster.contains(id) {
                break;
            }
            let Some((_, e)) = meine.get(&(meine[&p].0["eltern"].as_u64().unwrap_or(0) as u32)) else { break };
            let ordner = Path::new(e).parent().unwrap_or(Path::new(""));
            if e != id && (!Path::new(id).starts_with(ordner) || (u.zu_breit)(ordner)) {
                break;
            }
            (id, p) = (e, meine[&p].0["eltern"].as_u64().unwrap_or(0) as u32);
        }
        id
    };
    let mut aus: BTreeMap<&str, Programm> = BTreeMap::new();
    for (&pid, (p, exe)) in &meine {
        let id = haupt(pid);
        if !mit_fenster.contains(id) && (u.projekt_pids.contains(&pid) || id.starts_with(&u.windir)) {
            continue;
        }
        let g = aus.entry(id).or_default();
        if exe == id {
            g.exe = text(p, "exe").into();
        }
        g.pids.push(pid);
        g.sek = g.sek.max(p["sek"].as_u64().unwrap_or(0));
        g.ram += p["eigen"].as_u64().unwrap_or(0);
        g.cpu += u.cpu.get(&pid).unwrap_or(&0.0);
    }
    for f in alle.drain(..) {
        // gerade erst gestartet und noch nicht im Schnappschuss: kommt mit der nächsten Abfrage
        if let Some(g) = meine.get(&f.pid).and_then(|(_, id)| aus.get_mut(id.as_str())) {
            g.fenster.push(f);
        }
    }
    aus.into_iter().map(|(id, g)| Programm { windows: id.starts_with(&u.windir), id: id.into(), ..g }).collect()
}

/// CPU in % seit dem vorigen Schnappschuss; leer beim ersten
#[derive(Default)]
struct Last {
    zeit: f64,
    sekunden: HashMap<u32, f64>,
    prozent: HashMap<u32, f64>,
}

impl Last {
    fn messen(&mut self, s: &Value, kerne: f64) {
        let zeit = s["zeit"].as_f64().unwrap_or(0.0);
        if zeit <= self.zeit {
            return; // schon gemessen; mehrere offene Seiten teilen sich das Ergebnis
        }
        let neu: HashMap<u32, f64> =
            liste(s, "prozesse").iter().map(|p| (p["pid"].as_u64().unwrap_or(0) as u32, p["cpu"].as_f64().unwrap_or(0.0))).collect();
        let vergangen = zeit - self.zeit;
        // unter 0: die PID gehört inzwischen einem anderen Prozess
        self.prozent = neu.iter().filter_map(|(k, v)| Some((*k, ((v - self.sekunden.get(k)?) / vergangen / kerne * 100.0).max(0.0)))).collect();
        (self.zeit, self.sekunden) = (zeit, neu);
    }
}

fn programme(l: &Stellwerk, projekte: &[Value]) -> Vec<Programm> {
    static LAST: LazyLock<Mutex<Last>> = LazyLock::new(Mutex::default);
    let s = l.projekte.letzter();
    let mut last = LAST.lock().unwrap();
    last.messen(&s, std::thread::available_parallelism().map_or(1.0, |n| n.get() as f64));
    let sperre = l.projekte.sperre();
    let u = Umfeld {
        ich: std::process::id(),
        windir: std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into()).to_lowercase() + "\\",
        projekt_pids: projekte.iter().flat_map(|p| liste(p, "prozesse")).filter_map(|p| Some(p["pid"].as_u64()? as u32)).collect(),
        cpu: &last.prozent,
        zu_breit: &|p| zu_breit(p, &sperre),
    };
    gruppieren(liste(&s, "prozesse"), fenster::alle(), &u)
}

/// Name aus der exe, sonst der Dateiname; einmal je Programm gelesen
fn anzeigename(p: &Programm) -> String {
    static NAMEN: LazyLock<Mutex<HashMap<String, String>>> = LazyLock::new(Mutex::default);
    NAMEN.lock().unwrap().entry(p.id.clone()).or_insert_with(|| {
        fenster::programmname(&p.exe).unwrap_or_else(|| p.exe.file_stem().unwrap_or_default().to_string_lossy().into_owned())
    }).clone()
}

/// `{"programme": [{id, name, sek, cpu, ram, prozesse, beendbar, fenster: [{id, titel, minimiert, haengt}]}]}`, nach Namen
pub fn bericht(l: &Stellwerk, projekte: &[Value]) -> Value {
    let mut aus: Vec<(String, Programm)> = programme(l, projekte).into_iter().map(|p| (anzeigename(&p), p)).collect();
    aus.sort_by_cached_key(|(n, p)| (n.to_lowercase(), p.id.clone()));
    let eins = |(name, p): (String, Programm)| {
        json!({"id": p.id, "name": name, "sek": p.sek, "cpu": (p.cpu * 10.0).round() / 10.0, "ram": p.ram, "prozesse": p.pids.len(), "beendbar": !p.windows,
            "fenster": p.fenster.iter().map(|f| json!({"id": f.id.to_string(), "titel": f.titel, "minimiert": f.minimiert, "haengt": f.haengt})).collect::<Vec<_>>()})
    };
    json!({"programme": aus.into_iter().map(eins).collect::<Vec<_>>()})
}

/// Symbol eines laufenden Programms als .ico
pub fn symbol(l: &Stellwerk, projekte: &[Value], id: &str) -> Option<Vec<u8>> {
    static SYMBOLE: LazyLock<Mutex<HashMap<String, Option<Vec<u8>>>>> = LazyLock::new(Mutex::default);
    if let Some(s) = SYMBOLE.lock().unwrap().get(id) {
        return s.clone();
    }
    let p = programme(l, projekte).into_iter().find(|p| p.id == id)?;
    let s = fenster::symbol(&p.exe);
    SYMBOLE.lock().unwrap().insert(p.id, s.clone());
    s
}

const WEG: &str = "Das läuft nicht mehr.";

/// `was`: vorn, schliessen (beide auch für ein einzelnes `fenster`) oder beenden. Bei schliessen sagt `offen`, ob das
/// Programm danach noch ein Fenster zeigt, meist weil es fragt, ob es speichern soll.
pub fn aktion(l: &Stellwerk, id: &str, was: &str, nur: Option<&str>) -> Result<Value, String> {
    let jetzt = || -> Result<Vec<Programm>, String> {
        l.projekte.aufnehmen();
        let projekte = l.projekte.liste(&l.einst().unwrap_or_default()).map_err(|_| "Projekte nicht lesbar.")?;
        Ok(programme(l, &projekte))
    };
    let p = jetzt()?.into_iter().find(|p| p.id == id).ok_or(WEG)?;
    let name = anzeigename(&p);
    let ziele: Vec<isize> = p.fenster.iter().map(|f| f.id).filter(|f| nur.is_none_or(|n| n == f.to_string())).collect();
    if was != "beenden" && ziele.is_empty() {
        return Err("Das Fenster gibt es nicht mehr.".into());
    }
    let mut offen = false;
    match was {
        "vorn" => fenster::nach_vorn(ziele[0])?,
        "schliessen" => {
            for f in &ziele {
                fenster::schliessen(*f)?;
            }
            for _ in 0..15 {
                std::thread::sleep(Duration::from_millis(100));
                offen = fenster::alle().iter().any(|f| ziele.contains(&f.id));
                if !offen {
                    break;
                }
            }
        }
        "beenden" if p.windows || p.pids.contains(&std::process::id()) => return Err("Das gehört zu Windows und lässt sich hier nicht beenden.".into()),
        "beenden" => {
            let pids = p.pids.iter().flat_map(|p| ["/PID".to_owned(), p.to_string()]);
            crate::aktionen::lauf(Command::new("taskkill").arg("/F").args(pids), 30);
            if jetzt()?.iter().any(|n| n.id == id && n.pids.iter().any(|x| p.pids.contains(x))) {
                return Err(format!("{name} ließ sich nicht beenden. Es läuft vermutlich mit Admin-Rechten."));
            }
        }
        _ => return Err(format!("Aktion {} geht hier nicht.", was.escape_debug())),
    }
    if was != "vorn" && !offen {
        let text = if was == "beenden" { "Beenden erzwungen" } else if nur.is_some() { "Fenster geschlossen" } else { "geschlossen" };
        l.projekte.ereignis(&name, text, "aus");
    }
    Ok(json!({"ok": true, "offen": offen}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(id: isize, pid: u32) -> Fenster {
        Fenster { id, pid, titel: format!("f{id}"), minimiert: false, haengt: false }
    }

    #[test]
    fn gruppen() {
        let p = |pid: u32, exe: &str, eltern: u32, sitzung: u32| json!({"pid": pid, "exe": exe, "eltern": eltern, "sitzung": sitzung, "sek": pid, "eigen": 10});
        let prozesse = [
            p(1, r"C:\sw\stellwerk.exe", 0, 1),
            p(2, r"C:\Programme\Brave\Brave.exe", 8, 1), // aus Discord heraus geöffnet, bleibt eigenes Programm
            p(3, r"C:\Programme\Brave\brave.exe", 2, 1),
            p(4, r"C:\Programme\Steam\steam.exe", 9, 1),
            p(5, r"C:\Programme\Steam\bin\helfer.exe", 4, 1), // Helfer im Unterordner
            p(6, r"C:\Programme\Steam\bin\helfer.exe", 5, 1),
            p(7, r"C:\Programme\Anderes\a.exe", 4, 1), // von Steam gestartet, aber anderswo
            p(8, r"C:\Programme\Discord\discord.exe", 9, 1), // ohne Fenster
            p(9, r"C:\Windows\explorer.exe", 0, 1),
            p(10, r"C:\Windows\System32\svchost.exe", 0, 1),
            p(11, r"C:\Programme\Dienst\dienst.exe", 0, 0), // andere Sitzung
            p(12, r"C:\projekt\p.exe", 0, 1),
            p(13, "", 0, 1),
            p(14, r"C:\Programme\lose.exe", 0, 1), // liegt direkt im breiten Ordner
            p(15, r"C:\Programme\Neu\neu.exe", 14, 1),
            p(16, r"C:\Kreis\a.exe", 17, 1), // vergebene PIDs zeigen im Kreis
            p(17, r"C:\Kreis\a.exe", 16, 1),
        ];
        let cpu = HashMap::from([(2, 1.5), (3, 2.0)]);
        let u = Umfeld { ich: 1, windir: r"c:\windows\".into(), projekt_pids: [1, 12].into(), cpu: &cpu, zu_breit: &|p| p == Path::new(r"c:\programme") };
        let g = gruppieren(&prozesse, vec![f(70, 3), f(71, 2), f(72, 4), f(73, 9), f(74, 999), f(75, 11)], &u);
        let kurz: Vec<_> = g.iter().map(|g| {
            let mut pids = g.pids.clone();
            pids.sort();
            (g.id.rsplit('\\').next().unwrap(), pids, g.fenster.iter().map(|f| f.id).collect::<Vec<_>>(), g.windows)
        }).collect();
        assert_eq!(kurz, [
            ("a.exe", vec![16, 17], vec![], false),
            ("a.exe", vec![7], vec![], false),
            ("brave.exe", vec![2, 3], vec![70, 71], false),
            ("discord.exe", vec![8], vec![], false),
            ("lose.exe", vec![14], vec![], false),
            ("neu.exe", vec![15], vec![], false),
            ("steam.exe", vec![4, 5, 6], vec![72], false),
            ("explorer.exe", vec![9], vec![73], true),
        ]);
        assert_eq!((g[2].cpu, g[2].ram, g[2].sek), (3.5, 20, 3));
        assert!(g[6].exe.ends_with("steam.exe"));
        assert!(gruppieren(&[], vec![f(1, 1)], &u).is_empty());
    }

    #[test]
    fn last_zwischen_schnappschuessen() {
        let s = |zeit: f64, a: f64| json!({"zeit": zeit, "prozesse": [{"pid": 1, "cpu": a}, {"pid": 2, "cpu": 50.0 - a}]});
        let mut l = Last::default();
        l.messen(&s(100.0, 10.0), 4.0);
        assert!(l.prozent.is_empty());
        l.messen(&s(102.0, 14.0), 4.0);
        assert_eq!((l.prozent[&1], l.prozent[&2]), (50.0, 0.0));
        l.messen(&s(102.0, 99.0), 4.0); // derselbe Schnappschuss
        assert_eq!(l.prozent[&1], 50.0);
    }

    /// echtes Programm: ein eigenes ohne Fenster erscheint, lässt sich beenden und ist danach weg
    #[test]
    fn beenden() {
        let l = crate::http::tests::stellwerk("programme", "{}");
        let exe = l.ordner.join("probe.exe");
        std::fs::copy(r"C:\Windows\System32\PING.EXE", &exe).unwrap();
        let mut k = Command::new(&exe).args(["-n", "60", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();
        l.projekte.aufnehmen();
        let b = bericht(&l, &[]);
        // der Test selbst kann aus einem kurzen Pfad (LAURE~1) laufen, die exe heißt in der Liste immer lang
        let p = liste(&b, "programme").iter().find(|p| text(p, "id").ends_with("probe.exe")).unwrap();
        assert_eq!((&p["prozesse"], &p["beendbar"], &p["fenster"]), (&json!(1), &json!(true), &json!([])));
        let id = text(p, "id");
        assert!(symbol(&l, &[], r"c:\windows\regedit.exe").is_none(), "nur laufende Programme");
        assert!(aktion(&l, id, "schliessen", None).is_err() && aktion(&l, id, "quatsch", None).is_err());
        assert!(aktion(&l, r"c:\windows\regedit.exe", "beenden", None).is_err());
        assert!(k.try_wait().unwrap().is_none());
        assert_eq!(aktion(&l, id, "beenden", None).unwrap()["ok"], true);
        assert!(!k.wait().unwrap().success());
        assert_eq!(aktion(&l, id, "beenden", None).unwrap_err(), WEG);
        assert!(std::fs::read_to_string(l.ordner.join("verlauf.jsonl")).unwrap().contains("Beenden erzwungen"));
        let _ = std::fs::remove_dir_all(&l.ordner);
    }
}
