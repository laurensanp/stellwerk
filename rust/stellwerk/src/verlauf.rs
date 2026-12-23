//! Logs und Verlauf: Log-Ende lesen, verlauf.jsonl lesen und fortschreiben.

use crate::projekte::{Projekte, text};
use serde_json::{Value, json};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::time::{Duration, Instant, SystemTime};

/// die letzten 64 KB einer Datei als Text
pub fn log_ende(pfad: &Path) -> std::io::Result<String> {
    let mut f = std::fs::File::open(pfad)?;
    let laenge = f.metadata()?.len();
    f.seek(SeekFrom::Start(laenge.saturating_sub(65536)))?;
    let mut b = Vec::new();
    f.take(65536).read_to_end(&mut b)?;
    Ok(String::from_utf8_lossy(&b).into_owned())
}

/// letzte `n` Zeilen; auch ein einzelnes \r trennt (Fortschrittsanzeigen)
pub fn letzte_zeilen(t: &str, n: usize) -> Vec<&str> {
    let mut z: Vec<&str> = t.split('\n').flat_map(|z| z.strip_suffix('\r').unwrap_or(z).split('\r')).collect();
    if z.last() == Some(&"") {
        z.pop();
    }
    z.split_off(z.len().saturating_sub(n))
}

/// für `/api/log`: n = 0 heißt alles aus den letzten 64 KB
pub fn log(projekt: &Value, n: usize) -> std::io::Result<String> {
    let Some(pfad) = projekt["log"].as_str() else { return Ok(String::new()) };
    let t = log_ende(Path::new(pfad))?;
    Ok(if n == 0 { t } else { letzte_zeilen(&t, n).join("\n") })
}

fn alle_logs(projekte: &[Value]) -> Vec<Value> {
    let mut aus = vec![];
    for p in projekte {
        let Some(pfad) = p["log"].as_str() else { continue };
        // ein gesperrtes oder gerade gelöschtes Log fehlt, die anderen bleiben
        let (Ok(t), Ok(zeit)) = (log_ende(Path::new(pfad)), std::fs::metadata(pfad).and_then(|m| m.modified())) else { continue };
        let z: Vec<&str> = letzte_zeilen(&t, 40).into_iter().filter(|z| !z.trim().is_empty()).collect();
        aus.push(json!({"p": p["name"], "log": pfad, "zeit": crate::ortszeit(zeit), "zeilen": z[z.len().saturating_sub(6)..]}));
    }
    aus.sort_by(|a, b| text(b, "zeit").cmp(text(a, "zeit")));
    aus
}

impl Projekte {
    /// für `/api/verlauf`: die letzten 150 Ereignisse, neueste zuerst, und die Log-Enden aller Projekte
    pub fn verlauf(&self, projekte: &[Value]) -> std::io::Result<Value> {
        let t = match log_ende(&self.hier.join("verlauf.jsonl")) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            r => r?,
        };
        // halbe erste Zeile nach dem Abschneiden fällt beim Parsen weg
        let ereignisse: Vec<Value> = letzte_zeilen(&t, 150).into_iter().rev().filter_map(|z| serde_json::from_str(z).ok()).collect();
        Ok(json!({"ereignisse": ereignisse, "logs": alle_logs(projekte)}))
    }

    /// Eintrag in den Verlauf; klappt das nicht, bleibt die Aktion selbst trotzdem gültig
    pub fn ereignis(&self, projekt: &str, text: &str, art: &str) {
        if self.eintragen(projekt, text, art).is_err() {
            crate::log("verlauf.jsonl nicht schreibbar");
        }
    }

    /// Nach einer Aktion 20 s lang kein eigenes „läuft“/„beendet“ melden
    pub fn still(&self, projekt: &str) {
        self.z().letzte_aktion.insert(projekt.into(), Instant::now());
    }

    fn eintragen(&self, projekt: &str, text: &str, art: &str) -> std::io::Result<()> {
        let zeile = json!({"zeit": crate::ortszeit(SystemTime::now()), "p": projekt, "text": text, "art": art});
        let datei = self.hier.join("verlauf.jsonl");
        let _g = self.verlauf_sperre.lock().unwrap();
        let mut f = std::fs::OpenOptions::new().append(true).create(true).open(&datei)?;
        f.write_all(format!("{zeile}\n").as_bytes())?;
        if f.metadata()?.len() > 256_000 {
            // klein halten: die letzten 500 Einträge bleiben
            drop(f);
            let t = std::fs::read(&datei)?;
            crate::pruefen::ersetzen(&datei, (letzte_zeilen(&String::from_utf8_lossy(&t), 500).join("\n") + "\n").as_bytes())?;
        }
        Ok(())
    }

    /// Start und Ende von Projekten in den Verlauf; der erste Blick nach dem Start des Stellwerks meldet nichts.
    pub fn zustaende_merken(&self, projekte: &[Value]) {
        let mut wechsel = vec![];
        for p in projekte {
            let laeuft = p["prozesse"].as_array().is_some_and(|a| !a.is_empty());
            let mut z = self.z();
            let still = z.letzte_aktion.get(text(p, "name")).is_some_and(|t| t.elapsed() < Duration::from_secs(20));
            if z.laeuft.insert(text(p, "name").into(), laeuft).is_some_and(|alt| alt != laeuft) && !still {
                wechsel.push((text(p, "name"), laeuft));
            }
        }
        for (name, laeuft) in wechsel {
            let (t, art) = if laeuft { ("läuft", "an") } else { ("beendet", "aus") };
            self.ereignis(name, t, art);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zeilen_wie_python() {
        assert_eq!(letzte_zeilen("a\r\nb\n\nc\n", 9), ["a", "b", "", "c"]);
        assert_eq!(letzte_zeilen("10%\r20%\r\nfertig", 2), ["20%", "fertig"]);
        assert!(letzte_zeilen("", 5).is_empty());
    }

    /// Wer beim Kürzen gerade liest oder abstürzt, behält den ganzen alten Verlauf
    #[test]
    fn kuerzen_am_stueck() {
        let o = std::env::temp_dir().join(format!("stellwerk-verlauf-{}", std::process::id()));
        std::fs::create_dir_all(&o).unwrap();
        let datei = o.join("verlauf.jsonl");
        let mut alt = b"halb \xff\n".to_vec(); // ein Absturz mitten in einem Umlaut
        alt.extend("{\"p\": \"x\"}\n".repeat(30_000).bytes());
        std::fs::write(&datei, &alt).unwrap();
        let mut leser = std::fs::File::open(&datei).unwrap();
        Projekte::neu(&o).eintragen("neu", "t", "info").unwrap();
        let mut b = vec![];
        leser.read_to_end(&mut b).unwrap();
        assert!(b.len() >= alt.len(), "{} von {}", b.len(), alt.len());
        let t = std::fs::read_to_string(&datei).unwrap();
        assert!(t.lines().count() == 500 && t.lines().last().unwrap().contains("neu"));
        drop(leser);
        let _ = std::fs::remove_dir_all(&o);
    }

    #[test]
    fn gesperrtes_log_fehlt_allein() {
        use std::os::windows::fs::OpenOptionsExt;
        let o = std::env::temp_dir().join(format!("stellwerk-logs-{}", std::process::id()));
        std::fs::create_dir_all(&o).unwrap();
        let p = ["a", "b"].map(|n| {
            std::fs::write(o.join(n), "zeile\n").unwrap();
            json!({"name": n, "log": o.join(n)})
        });
        let zu = std::fs::OpenOptions::new().read(true).share_mode(0).open(o.join("a")).unwrap();
        let l = alle_logs(&p);
        assert_eq!((l.len(), &l[0]["p"]), (1, &json!("b")));
        drop(zu);
        assert_eq!(alle_logs(&p).len(), 2);
        let _ = std::fs::remove_dir_all(&o);
    }
}
