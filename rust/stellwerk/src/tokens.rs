//! Wie viel Claude Code auf diesem PC verbraucht: Tokens je Stunde aus seinen Gesprächsprotokollen (`~\.claude\projects\**\*.jsonl`).
//! Gezählt werden gesendete und erzeugte Tokens, ohne Cache. Claude Code löscht alte Protokolle, deshalb stehen die Summen in `tokens.json`.

use crate::http::Stellwerk;
use crate::projekte::text;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{BufRead, BufReader, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Default)]
struct Zaehler {
    /// wie weit jede Datei gelesen ist; es wird nur angehängt
    gelesen: HashMap<PathBuf, u64>,
    /// Nachricht -> (Stunde in UTC, Tokens, Tokens samt Cache, Session). Fortgesetzte Gespräche wiederholen Nachrichten, jede zählt einmal
    nachrichten: HashMap<u64, (String, u64, u64, u64)>,
    stand: Option<Instant>,
}

/// für `/api/tokens`: `{"stunden": {"2026-12-14T18": 12345}, "bots": …, "normal": 104643}`, Stunden in UTC, den Tag bildet der Browser.
/// `stunden` enthält alles, auch die Bots; `bots` ist deren Datei von der Brücke: `{"mila": {"name": "Mila", "stunden": {"…": [Tokens, Cache, Dollar, Anfragen]}}}`.
/// `normal` ist, was eine normale Session am PC je Anfrage braucht, samt Cache
pub fn bericht(l: &Stellwerk) -> Value {
    let bots = std::fs::read(l.ordner.with_file_name("Agenten").join(r"bruecke\verbrauch.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let (stunden, normal) = am_pc(l);
    let mut d = mit_bots(stunden, bots);
    d["normal"] = json!(normal);
    d
}

/// Die Bots laufen in der Sandbox, ihre Protokolle liegen nicht hier. Nicht in `tokens.json`: sonst zählten sie beim nächsten Mal doppelt
fn mit_bots(mut stunden: BTreeMap<String, u64>, bots: Value) -> Value {
    for (stunde, z) in bots.as_object().into_iter().flatten().filter_map(|(_, b)| b["stunden"].as_object()).flatten() {
        *stunden.entry(stunde.clone()).or_default() += z[0].as_u64().unwrap_or(0);
    }
    json!({"stunden": stunden, "bots": bots})
}

fn am_pc(l: &Stellwerk) -> (BTreeMap<String, u64>, Option<u64>) {
    static ZAEHLER: Mutex<Option<Zaehler>> = Mutex::new(None);
    let mut z = ZAEHLER.lock().unwrap_or_else(|e| e.into_inner());
    let z = z.get_or_insert_default();
    let datei = l.ordner.join("tokens.json");
    let alt: Option<BTreeMap<String, u64>> = match std::fs::read(&datei) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(BTreeMap::new()),
        b => b.ok().and_then(|b| serde_json::from_slice(&b).ok()),
    };
    let lesbar = alt.is_some(); // sonst nicht überschreiben, darin stehen Stunden, deren Protokolle es nicht mehr gibt
    let alt = alt.unwrap_or_default();
    if z.stand.is_some_and(|s| s.elapsed() < Duration::from_secs(60)) {
        return (alt, normal(z));
    }
    ordner_lesen(z, &l.projekte.git.with_file_name(".claude").join("projects"));
    z.stand = Some(Instant::now());
    let neu = summen(z, alt.clone());
    if !lesbar {
        crate::log("tokens.json ist nicht lesbar.");
    } else if neu != alt && crate::pruefen::ersetzen(&datei, json!(neu).to_string().as_bytes()).is_err() {
        crate::log("tokens.json ist nicht schreibbar.");
    }
    (neu, normal(z))
}

/// Tokens je Anfrage samt Cache, der Median aller Sessions: einzelne sind hundertmal so groß wie die übrigen
fn normal(z: &Zaehler) -> Option<u64> {
    let mut je: HashMap<u64, (u64, u64)> = HashMap::new();
    for (_, _, alles, session) in z.nachrichten.values() {
        let e = je.entry(*session).or_default();
        *e = (e.0 + alles, e.1 + 1);
    }
    let mut je: Vec<u64> = je.into_values().map(|(alles, anfragen)| alles / anfragen).collect();
    je.sort_unstable();
    je.get(je.len() / 2).copied()
}

/// Gemerktes bleibt, auch wenn seine Protokolle inzwischen gelöscht sind
fn summen(z: &Zaehler, mut alt: BTreeMap<String, u64>) -> BTreeMap<String, u64> {
    let mut neu: BTreeMap<&str, u64> = BTreeMap::new();
    for (stunde, n, ..) in z.nachrichten.values() {
        *neu.entry(stunde).or_default() += n;
    }
    for (stunde, n) in neu {
        let a = alt.entry(stunde.into()).or_default();
        *a = n.max(*a);
    }
    alt
}

fn ordner_lesen(z: &mut Zaehler, ordner: &Path) {
    for e in std::fs::read_dir(ordner).into_iter().flatten().flatten() {
        let (p, Ok(art)) = (e.path(), e.file_type()) else { continue };
        if art.is_dir() {
            ordner_lesen(z, &p);
        } else if art.is_file() && p.extension().is_some_and(|x| x == "jsonl") {
            let _ = datei_lesen(z, p); // gesperrt: beim nächsten Mal
        }
    }
}

fn datei_lesen(z: &mut Zaehler, p: PathBuf) -> std::io::Result<()> {
    let mut f = std::fs::File::open(&p)?;
    let (laenge, mut ab) = (f.metadata()?.len(), z.gelesen.get(&p).copied().unwrap_or(0));
    if laenge == ab {
        return Ok(());
    }
    if laenge < ab {
        ab = 0;
    }
    f.seek(SeekFrom::Start(ab))?;
    let (mut f, mut zeile) = (BufReader::with_capacity(1 << 16, f), vec![]);
    while f.read_until(b'\n', &mut zeile)? > 0 && zeile.ends_with(b"\n") {
        ab += zeile.len() as u64;
        zaehlen(z, &zeile);
        zeile.clear();
    }
    z.gelesen.insert(p, ab);
    Ok(())
}

fn zaehlen(z: &mut Zaehler, zeile: &[u8]) {
    // die meisten Zeilen sind Werkzeugausgaben: ungelesen überspringen
    let Some(t) = std::str::from_utf8(zeile).ok().filter(|t| t.contains("\"usage\"") && t.contains("\"assistant\"")) else { return };
    let Ok(d) = serde_json::from_str::<Value>(t) else { return };
    let (m, zeit) = (&d["message"], text(&d, "timestamp"));
    let summe = |k: [&str; 2]| k.iter().filter_map(|k| m["usage"][k].as_u64()).sum::<u64>();
    let n = summe(["input_tokens", "output_tokens"]);
    if d["type"] != "assistant" || n == 0 || !zeit.is_char_boundary(13) || zeit.len() < 13 {
        return;
    }
    let kurz = |x: (&str, &str)| {
        let mut h = DefaultHasher::new();
        x.hash(&mut h);
        h.finish()
    };
    // eine Nachricht steht in mehreren Zeilen, die letzte kennt alle ihre Tokens
    let e = z.nachrichten.entry(kurz((text(m, "id"), text(&d, "requestId")))).or_insert_with(|| (zeit[..13].into(), 0, 0, kurz(("", text(&d, "sessionId")))));
    e.1 = e.1.max(n);
    e.2 = e.2.max(n + summe(["cache_read_input_tokens", "cache_creation_input_tokens"]));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn zaehlt_jede_nachricht_einmal_und_vergisst_nichts() {
        let o = std::env::temp_dir().join(format!("stellwerk-tokens-{}", std::process::id()));
        std::fs::create_dir_all(o.join("p/unter")).unwrap();
        let z = |id: &str, zeit: &str, aus: u64| format!("{}\n", json!({"type": "assistant", "timestamp": zeit, "requestId": "r", "message": {"id": id, "usage": {"input_tokens": 10, "output_tokens": aus, "cache_read_input_tokens": 999}}}));
        let a = o.join("p/a.jsonl");
        std::fs::write(&a, format!("kein json \"usage\" \"assistant\"\n{}{}{}", z("1", "2026-12-14T18:59:59.1Z", 1), z("1", "2026-12-14T19:00:00.1Z", 90), z("2", "2026-12-14T19:10:00Z", 40).trim_end())).unwrap();
        std::fs::write(o.join("p/unter/b.jsonl"), z("1", "2026-12-14T18:59:59.1Z", 90)).unwrap();
        let mut s = Zaehler::default();
        ordner_lesen(&mut s, &o);
        let soll = |l: &[(&str, u64)]| l.iter().map(|(k, n)| (k.to_string(), *n)).collect::<BTreeMap<_, _>>();
        assert_eq!(summen(&s, BTreeMap::new()), soll(&[("2026-12-14T18", 100)]), "die angefangene letzte Zeile zählt noch nicht");
        std::fs::OpenOptions::new().append(true).open(&a).unwrap().write_all(b"\n").unwrap();
        ordner_lesen(&mut s, &o);
        let alt = soll(&[("2026-10-06T09", 7), ("2026-12-14T18", 300)]);
        assert_eq!(summen(&s, alt), soll(&[("2026-10-06T09", 7), ("2026-12-14T18", 300), ("2026-12-14T19", 50)]));
        std::fs::remove_dir_all(o).unwrap();
    }

    /// Ohne das Gemerkte gingen beim Schreiben alle Stunden verloren, deren Protokolle schon gelöscht sind
    #[test]
    fn unlesbares_bleibt_liegen() {
        let mut l = crate::http::tests::stellwerk("tokens", "{}");
        l.projekte.git = l.ordner.join("git");
        let p = l.ordner.join(r".claude\projects");
        std::fs::create_dir_all(&p).unwrap();
        std::fs::write(p.join("a.jsonl"), format!("{}\n", json!({"type": "assistant", "timestamp": "2026-12-14T18:00:00Z", "message": {"id": "1", "usage": {"output_tokens": 5}}}))).unwrap();
        std::fs::write(l.ordner.join("tokens.json"), "{halb").unwrap();
        assert_eq!(bericht(&l)["stunden"], json!({"2026-12-14T18": 5}));
        assert_eq!(std::fs::read_to_string(l.ordner.join("tokens.json")).unwrap(), "{halb");
        let _ = std::fs::remove_dir_all(&l.ordner);
    }

    #[test]
    fn normal_ist_der_median_der_sessions() {
        let mut z = Zaehler::default();
        assert_eq!(normal(&z), None);
        for (i, (session, cache)) in [("a", 90), ("a", 190), ("b", 9_990), ("c", 40)].into_iter().enumerate() {
            let usage = json!({"input_tokens": 4, "output_tokens": 6, "cache_read_input_tokens": cache - 1, "cache_creation_input_tokens": 1});
            zaehlen(&mut z, json!({"type": "assistant", "timestamp": "2026-12-14T18:00:00Z", "sessionId": session, "message": {"id": i.to_string(), "usage": usage}}).to_string().as_bytes());
        }
        assert_eq!(normal(&z), Some(150), "a: (100 + 200) / 2, b: 10000, c: 50");
    }

    #[test]
    fn gesamt_enthaelt_die_bots() {
        let pc = BTreeMap::from([("2026-12-21T10".to_string(), 100)]);
        let bots = json!({"mila": {"name": "Mila", "stunden": {"2026-12-21T10": [5, 900, 0.1], "2026-12-21T11": [7, 0, 0.1]}}, "kai": {"stunden": {"2026-12-21T10": [1, 0, 0]}}, "kaputt": 3});
        let b = mit_bots(pc.clone(), bots.clone());
        assert_eq!(b, json!({"stunden": {"2026-12-21T10": 106, "2026-12-21T11": 7}, "bots": bots}));
        assert_eq!(mit_bots(pc, Value::Null)["stunden"], json!({"2026-12-21T10": 100}), "ohne Agenten bleibt alles wie zuvor");
    }
}
