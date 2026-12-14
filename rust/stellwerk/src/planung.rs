//! Planung: planung.json und planung-archiv.json lesen und ändern.

use crate::projekte::{liste, text};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

pub const SPALTEN: [&str; 4] = ["Ideen", "Geplant", "Dran", "Fertig"];
const DRAN: u64 = 2;
const FERTIG: u64 = 3;
pub const VERALTET: &str = "Die Planung wurde inzwischen woanders geändert.";
/// gilt für planung.json und planung-archiv.json, vom Lesen bis zum Schreiben
static SPERRE: Mutex<()> = Mutex::new(());

/// Mikrosekunden: Nanosekunden passen nicht genau in eine JavaScript-Zahl
fn stand(datei: &Path) -> u64 {
    datei.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_micros() as u64)
}

/// planung.json; keine Datei heißt leere Tafel, falsche Form heißt nicht lesbar: sonst überschriebe sie das nächste Speichern
fn lesen(datei: &Path) -> Result<Value, String> {
    match std::fs::read_to_string(datei) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(json!({})),
        r => r.ok().and_then(|t| serde_json::from_str(t.trim_start_matches('\u{feff}')).ok())
            .filter(|d: &Value| d.is_object() && (d["karten"].is_null() || d["karten"].is_array())).ok_or("planung.json ist nicht lesbar.".into()),
    }
}

pub fn laden(ordner: &Path) -> Result<Value, String> {
    let _g = SPERRE.lock().unwrap(); // alte Karten mit neuem Stand löschten beim Speichern, was dazwischen kam
    let datei = ordner.join("planung.json");
    let d = lesen(&datei)?;
    let oder = |k: &str, leer: Value| d.get(k).filter(|v| !v.is_null() && *v != &json!([]) && *v != &json!({})).cloned().unwrap_or(leer);
    Ok(json!({"spalten": SPALTEN, "karten": oder("karten", json!([])), "baeume": oder("baeume", json!({})), "stand": stand(&datei)}))
}

/// Karten aus planung-archiv.json, zuletzt fertig gewordene zuerst; keine Datei heißt leeres Archiv.
pub fn archiv(ordner: &Path) -> Result<Value, String> {
    let mut karten = match std::fs::read_to_string(ordner.join("planung-archiv.json")) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => vec![],
        Err(_) => return Err("Archiv nicht lesbar.".into()),
        Ok(t) => match serde_json::from_str::<Value>(&t).ok().and_then(|d| d.get("karten").and_then(Value::as_array).cloned()) {
            Some(k) => k,
            None => return Err("Archiv kaputt.".into()),
        },
    };
    let fertig = |k: &Value| k.get("fertig").and_then(Value::as_f64).unwrap_or(0.0);
    karten.sort_by(|a, b| fertig(b).total_cmp(&fertig(a)));
    Ok(json!({"karten": karten}))
}

fn micros() -> u128 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_micros())
}

/// wie `wert or None` in Python, für die Felder einer Karte
fn leer_ist_null(v: &Value) -> Value {
    if *v == json!("") || *v == json!(0) || *v == json!(false) { Value::Null } else { v.clone() }
}

pub fn monatstage(j: u32, m: u32) -> u32 {
    match m {
        2 if j.is_multiple_of(4) && !j.is_multiple_of(100) || j.is_multiple_of(400) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// 'YYYY-MM-DD', nur echte Tage
fn datum(s: &str) -> Option<(u32, u32, u32)> {
    let b = s.as_bytes();
    if b.len() != 10 || !b.iter().enumerate().all(|(i, c)| if i == 4 || i == 7 { *c == b'-' } else { c.is_ascii_digit() }) {
        return None;
    }
    let (j, m, t) = (s[..4].parse().ok()?, s[5..7].parse().ok()?, s[8..].parse().ok()?);
    (j > 0 && (1..=12).contains(&m) && (1..=monatstage(j, m)).contains(&t)).then_some((j, m, t))
}

/// 'HH:MM', 24 Stunden
fn uhrzeit(s: &str) -> bool {
    let z = |t: &str, bis: u8| t.len() == 2 && t.bytes().all(|b| b.is_ascii_digit()) && t.parse::<u8>().is_ok_and(|n| n < bis);
    s.split_once(':').is_some_and(|(h, m)| z(h, 24) && z(m, 60))
}

/// Fälligkeit der Wiederholung: +1 Tag, +7 Tage oder +1 Kalendermonat (31.01. → Monatsende Februar)
fn naechstes_bis(bis: &str, wieder: &str) -> Option<String> {
    let (mut j, mut m, mut t) = datum(bis)?;
    let ende = monatstage(j, m);
    t += match wieder {
        "monat" => ende,
        "tag" => 1,
        _ => 7,
    };
    if t > ende {
        t -= ende;
        (j, m) = if m == 12 { (j + 1, 1) } else { (j, m + 1) };
        t = t.min(monatstage(j, m));
    }
    (j < 10000).then(|| format!("{j:04}-{m:02}-{t:02}"))
}

/// Prüft die ganze Tafel, bevor sie die alte ersetzt. Der Aufrufer hält `SPERRE`.
fn schreiben(ordner: &Path, d: &Value) -> Result<u64, String> {
    let datei = ordner.join("planung.json");
    if !d["stand"].is_null() && d["stand"] != json!(stand(&datei)) {
        return Err(VERALTET.into());
    }
    let karten = d["karten"].as_array().filter(|k| k.len() <= 500).ok_or("Ungültige Tafel.")?;
    // vorheriger Stand von der Platte: nur der Wechsel nach „Fertig“ erzeugt eine Wiederholung, auch bei erneutem Speichern
    let vorher = lesen(&datei)?;
    let vorher: HashMap<&str, &Value> = liste(&vorher, "karten").iter().map(|k| (text(k, "id"), &k["spalte"])).collect();
    let laenge = |s: &str| s.chars().count();
    let ganz = |v: &Value| v.is_null() || v.is_i64() || v.is_u64();
    let (mut sauber, mut kopien) = (vec![], vec![]);
    for k in karten {
        let (id, titel, spalte) = (text(k, "id"), text(k, "titel").trim(), k["spalte"].as_u64().unwrap_or(9));
        let notiz = leer_ist_null(&k["notiz"]);
        let notiz = if notiz.is_null() { Some("") } else { notiz.as_str() }.filter(|n| laenge(n) <= 4000);
        let mut wieder = k["wieder"].clone();
        let bis = leer_ist_null(&k["bis"]);
        let uhr = if bis.is_null() { Value::Null } else { leer_ist_null(&k["uhr"]) };   // ohne Tag keine Uhrzeit
        let (Some(notiz), true) = (notiz, (1..=40).contains(&laenge(id)) && (1..=200).contains(&laenge(titel)) && spalte <= FERTIG
            && (k["projekt"].is_null() || k["projekt"].as_str().is_some_and(|p| laenge(p) <= 80))
            && ganz(&k["fertig"]) && ganz(&k["dran_seit"])
            && (wieder.is_null() || ["tag", "woche", "monat"].iter().any(|w| wieder == *w))
            && (bis.is_null() || bis.as_str().and_then(datum).is_some())
            && (uhr.is_null() || uhr.as_str().is_some_and(uhrzeit)))
        else {
            return Err("Ungültige Karte.".into());
        };
        let projekt = leer_ist_null(&k["projekt"]);
        // fertig/dran_seit: seit wann die Karte in „Fertig“ oder „Dran“ liegt (Unix-Sekunden)
        let seit = |feld: &str, s: u64| match leer_ist_null(&k[feld]) {
            _ if spalte != s => Value::Null,
            Value::Null => json!((micros() / 1_000_000) as u64),
            v => v,
        };
        if spalte == FERTIG && let Some(w) = wieder.as_str() {
            if vorher.get(id).is_some_and(|s| **s != FERTIG) {
                let bis = match bis.as_str() {
                    Some(b) => json!(naechstes_bis(b, w).ok_or("Ungültige Karte.")?),
                    None => Value::Null,
                };
                kopien.push(json!({"id": format!("k{:x}", micros() + kopien.len() as u128), "spalte": 1, "titel": titel, "projekt": projekt,
                                   "notiz": notiz.replace("- [x]", "- [ ]").replace("- [X]", "- [ ]"), "fertig": null, "dran_seit": null,
                                   "bis": bis, "uhr": uhr, "wieder": w}));
            }
            wieder = Value::Null; // die erledigte Karte wird nicht noch einmal kopiert
        }
        sauber.push(json!({"id": id, "spalte": spalte, "titel": titel, "projekt": projekt, "notiz": notiz, "fertig": seit("fertig", FERTIG),
                           "dran_seit": seit("dran_seit", DRAN), "bis": bis, "uhr": uhr, "wieder": wieder}));
    }
    sauber.append(&mut kopien);
    if sauber.len() > 500 {
        return Err("Die Tafel ist voll (500 Karten). Bitte erst Fertiges archivieren.".into()); // mit 501 ginge danach gar kein Speichern mehr
    }
    let mut lagen = serde_json::Map::new();
    match &d["baeume"] {
        Value::Null => {}
        Value::Array(a) if a.is_empty() => {}
        Value::Object(m) if m.len() <= 200 => {
            for (name, lage) in m {
                if lage.is_null() && laenge(name) <= 80 {
                    lagen.insert(name.clone(), Value::Null); // noch ohne Platz: den vergibt die Karte, sobald sie sichtbar ist
                    continue;
                }
                let zahl = |k: &str| lage[k].as_f64().filter(|v| v.abs() < 1e6).map(|v| v.round_ties_even() as i64);
                let (Some(x), Some(y), true) = (zahl("x"), zahl("y"), laenge(name) <= 80) else { return Err("Ungültiger Baum.".into()) };
                lagen.insert(name.clone(), json!({"x": x, "y": y}));
            }
        }
        _ => return Err("Ungültige Karte.".into()),
    }
    crate::pruefen::json_ersetzen(&datei, &json!({"karten": sauber, "baeume": lagen})).map_err(|_| "planung.json ist nicht schreibbar.")?;
    Ok(stand(&datei))
}

/// für `/api/planung`: die Seite schickt bei jeder Änderung die ganze Tafel
pub fn speichern(ordner: &Path, d: &Value) -> Result<Value, String> {
    let _g = SPERRE.lock().unwrap();
    schreiben(ordner, d).map(|s| json!({"ok": true, "stand": s}))
}

fn archiv_schreiben(ordner: &Path, karten: Vec<&Value>) -> Result<(), String> {
    crate::pruefen::json_ersetzen(&ordner.join("planung-archiv.json"), &json!({"karten": karten})).map_err(|_| "Archiv nicht schreibbar.".into())
}

/// Fertige Karten, die vor mehr als `tage` Tagen fertig wurden, wandern ins Archiv; mit `id` genau diese eine Karte, auch eine offene.
/// Erst das Archiv schreiben, dann die Tafel: bricht es dazwischen ab, stehen die Karten doppelt, nie nirgends.
pub fn archivieren(ordner: &Path, d: &Value) -> Result<Value, String> {
    let tage = d.get("tage").map_or(Some(30), Value::as_i64).filter(|t| (1..=3650).contains(t)).ok_or("tage muss eine Zahl von 1 bis 3650 sein.")?;
    let grenze = (micros() / 1_000_000) as i64 - tage * 86400;
    let _g = SPERRE.lock().unwrap();
    let pl = lesen(&ordner.join("planung.json"))?;
    let id = d.get("id");
    let (alt, bleibt): (Vec<&Value>, Vec<&Value>) = liste(&pl, "karten").iter().partition(|k| match id {
        Some(id) => k["id"] == *id,
        None => k["spalte"] == FERTIG && k["fertig"].as_i64().is_some_and(|f| f != 0 && f < grenze),
    });
    if id.is_some() && alt.is_empty() {
        return Err("Die Karte gibt es nicht mehr.".into());
    }
    if !alt.is_empty() {
        let bisher = archiv(ordner)?;
        let bisher = liste(&bisher, "karten");
        // dieselbe Karte liegt schon dort: es gilt, was auf der Tafel stand
        let bisher = bisher.iter().filter(|b| !alt.iter().any(|k| b["id"] == k["id"]));
        archiv_schreiben(ordner, bisher.chain(alt.iter().copied()).collect())?;
        schreiben(ordner, &json!({"karten": bleibt, "baeume": pl["baeume"]}))?;
    }
    Ok(json!({"ok": true, "zahl": alt.len(), "stand": stand(&ordner.join("planung.json"))}))
}

/// Holt eine Karte aus dem Archiv zurück in ihre Spalte, mit ihrer alten Fertig-Zeit; gibt sie und den neuen Stand zurück.
/// Erst die Tafel, dann das Archiv: bricht es dazwischen ab, steht die Karte doppelt, nie nirgends.
pub fn zurueck(ordner: &Path, id: &str) -> Result<(Value, Value), String> {
    let _g = SPERRE.lock().unwrap();
    let bisher = archiv(ordner)?;
    let bisher = liste(&bisher, "karten");
    let k = bisher.iter().find(|k| k["id"] == id).ok_or_else(|| format!("Karte {id} liegt nicht im Archiv."))?.clone();
    let pl = lesen(&ordner.join("planung.json"))?;
    let mut karten = liste(&pl, "karten").to_vec();
    if !karten.iter().any(|x| x["id"] == id) {
        karten.push(k.clone());
        schreiben(ordner, &json!({"karten": karten, "baeume": pl["baeume"]}))?;
    }
    archiv_schreiben(ordner, bisher.iter().filter(|x| x["id"] != id).collect())?;
    Ok((k, json!({"ok": true, "stand": stand(&ordner.join("planung.json"))})))
}

/// Eine Karte anlegen oder ändern, für Skripte. Ohne id entsteht eine neue Karte (titel nötig).
pub fn karte(ordner: &Path, d: &Value) -> Result<Value, String> {
    let _g = SPERRE.lock().unwrap();
    let pl = lesen(&ordner.join("planung.json"))?;
    let mut karten = liste(&pl, "karten").to_vec();
    let alt = !leer_ist_null(&d["id"]).is_null();
    let i = if alt {
        karten.iter().position(|k| k["id"] == d["id"]).ok_or_else(|| format!("Karte {} gibt es nicht.", text(d, "id")))?
    } else {
        karten.push(json!({"id": format!("k{:x}", micros()), "spalte": 0, "titel": "", "projekt": leer_ist_null(&d["projekt"]), "notiz": ""}));
        karten.len() - 1
    };
    let k = karten[i].as_object_mut().ok_or("Ungültige Karte.")?;
    for feld in ["titel", "notiz", "spalte", "projekt", "bis", "uhr", "wieder"] {
        if let Some(v) = d.get(feld)
            && !(alt && feld == "projekt")
        {
            k.insert(feld.into(), v.clone());
        }
    }
    let dazu = leer_ist_null(&d["notiz_dazu"]);
    if !dazu.is_null() {
        let dazu = dazu.as_str().map_or_else(|| dazu.to_string(), Into::into);
        let notiz = k.get("notiz").and_then(Value::as_str).unwrap_or("").trim_end();
        k.insert("notiz".into(), json!(format!("{notiz}\n{dazu}").trim()));
    }
    for (feld, spalte) in [("fertig", FERTIG), ("dran_seit", DRAN)] {
        if k.get("spalte") != Some(&json!(spalte)) {
            k.remove(feld);
        }
    }
    schreiben(ordner, &json!({"karten": karten, "baeume": pl["baeume"]}))?;
    Ok(lesen(&ordner.join("planung.json"))?["karten"][i].clone()) // so, wie sie jetzt gespeichert ist
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archiv_sortiert_und_leer() {
        let o = std::env::temp_dir().join(format!("stellwerk-planung-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&o);
        std::fs::create_dir_all(&o).unwrap();
        assert_eq!(archiv(&o).unwrap(), json!({"karten": []}));
        assert_eq!(laden(&o).unwrap()["stand"], 0);
        std::fs::write(o.join("planung-archiv.json"), r#"{"karten":[{"id":"a","fertig":1},{"id":"b"},{"id":"c","fertig":5}]}"#).unwrap();
        let ids: Vec<_> = archiv(&o).unwrap()["karten"].as_array().unwrap().iter().map(|k| k["id"].clone()).collect();
        assert_eq!(ids, [json!("c"), json!("a"), json!("b")]);
        std::fs::write(o.join("planung.json"), "\u{feff}{\"karten\":[{\"id\":\"x\"}]}").unwrap();
        let p = laden(&o).unwrap();
        assert_eq!(p["karten"][0]["id"], "x");
        assert_eq!(p["baeume"], json!({}));
        assert!(p["stand"].as_u64().unwrap() > 0);
    }

    #[test]
    fn faelligkeit() {
        for (bis, w, neu) in [("2027-01-31", "monat", "2027-02-28"), ("2028-01-31", "monat", "2028-02-29"), ("2026-12-15", "monat", "2027-01-15"),
                              ("2026-12-31", "tag", "2027-01-01"), ("2026-02-25", "woche", "2026-03-04"), ("2026-12-11", "woche", "2026-12-18"),
                              ("2026-04-30", "monat", "2026-05-30")] {
            assert_eq!(naechstes_bis(bis, w).as_deref(), Some(neu));
        }
        assert!(naechstes_bis("9999-12-31", "tag").is_none());
        for falsch in ["2026-02-29", "0000-01-01", "2026-13-01", "2026-1-01", "2026-01-00", "ä026-01-1"] {
            assert!(datum(falsch).is_none(), "{falsch}");
        }
    }

    #[test]
    fn aendern() {
        let o = std::env::temp_dir().join(format!("stellwerk-planung-aendern-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&o);
        std::fs::create_dir_all(&o).unwrap();
        let k = karte(&o, &json!({"titel": " A ", "projekt": "p", "wieder": "woche", "bis": "2026-12-11", "uhr": "09:30", "notiz": "- [x] eins"})).unwrap();
        let id = k["id"].as_str().unwrap();
        assert!(karte(&o, &json!({"titel": " "})).is_err() && karte(&o, &json!({"id": "fehlt"})).is_err());
        // nach „Fertig“: genau eine Wiederholung, auch beim zweiten Speichern
        karte(&o, &json!({"id": id, "spalte": 3, "projekt": "anderes", "notiz_dazu": "fertig"})).unwrap();
        karte(&o, &json!({"id": id, "spalte": 3})).unwrap();
        let p = laden(&o).unwrap();
        let (a, b) = (&p["karten"][0], &p["karten"][1]);
        assert_eq!(p["karten"].as_array().unwrap().len(), 2);
        assert_eq!((&a["titel"], &a["projekt"], &a["notiz"], &a["wieder"]), (&json!("A"), &json!("p"), &json!("- [x] eins\nfertig"), &Value::Null));
        assert!(a["fertig"].as_i64().unwrap() > 0);
        assert_eq!((&b["spalte"], &b["bis"], &b["notiz"], &b["wieder"]), (&json!(1), &json!("2026-12-18"), &json!("- [ ] eins\nfertig"), &json!("woche")));
        // ganze Tafel: veralteter Stand und Ungültiges ändern nichts
        let tafel = |karten: Value, baeume: Value| json!({"stand": laden(&o).unwrap()["stand"], "karten": karten, "baeume": baeume});
        assert_eq!(speichern(&o, &json!({"stand": 1, "karten": []})).unwrap_err(), VERALTET);
        assert_eq!(b["uhr"], "09:30", "die Wiederholung behält ihre Uhrzeit");
        for falsch in [json!([{"id": "x", "titel": "t", "spalte": 4}]), json!([{"id": "x", "titel": "t", "spalte": 0, "bis": "2026-02-30"}]), json!([7]), json!({})] {
            assert!(speichern(&o, &tafel(falsch, json!({}))).is_err());
        }
        assert!(speichern(&o, &tafel(json!([]), json!({"p": {"x": 1e7, "y": 0}}))).is_err());
        assert_eq!(laden(&o).unwrap()["karten"], p["karten"]);
        // ins Archiv und zurück, mit alter Fertig-Zeit
        speichern(&o, &tafel(json!([{"id": "alt", "titel": "t", "spalte": 3, "fertig": 5}, b]), json!({"p": {"x": 1.6, "y": -2}, "neu": null}))).unwrap();
        assert!(archivieren(&o, &json!({"tage": true})).is_err() && archivieren(&o, &json!({"tage": 0})).is_err());
        assert_eq!(archivieren(&o, &json!({})).unwrap()["zahl"], 1);
        assert_eq!(archivieren(&o, &json!({"tage": 1})).unwrap()["zahl"], 0);
        assert_eq!((laden(&o).unwrap()["karten"].as_array().unwrap().len(), &laden(&o).unwrap()["baeume"]), (1, &json!({"p": {"x": 2, "y": -2}, "neu": null})));
        zurueck(&o, "alt").unwrap();
        assert!(zurueck(&o, "alt").is_err());
        assert_eq!((&laden(&o).unwrap()["karten"][1]["fertig"], &archiv(&o).unwrap()["karten"]), (&json!(5), &json!([])));
        // eine einzelne offene Karte geht auch, und kommt in ihre Spalte zurück
        let offen = karte(&o, &json!({"titel": "offen", "spalte": 1})).unwrap();
        let vorher = laden(&o).unwrap()["karten"].as_array().unwrap().len();
        assert_eq!(archivieren(&o, &json!({"id": offen["id"]})).unwrap()["zahl"], 1);
        assert!(archivieren(&o, &json!({"id": offen["id"]})).is_err() && archivieren(&o, &json!({"id": null})).is_err());
        assert_eq!(laden(&o).unwrap()["karten"].as_array().unwrap().len(), vorher - 1);
        assert_eq!(zurueck(&o, offen["id"].as_str().unwrap()).unwrap().0["spalte"], 1);
        // kaputte Datei nie überschreiben, keine .neu-Reste
        for kaputt in ["", "{halb", "null", "[]", r#"{"karten": {"id": "x"}}"#] {
            std::fs::write(o.join("planung.json"), kaputt).unwrap();
            assert_eq!(laden(&o).unwrap_err(), "planung.json ist nicht lesbar.", "{kaputt}");
            assert!(karte(&o, &json!({"titel": "x"})).is_err() && speichern(&o, &json!({"karten": []})).is_err());
            assert_eq!(std::fs::read_to_string(o.join("planung.json")).unwrap(), kaputt);
        }
        assert!(!o.join("planung.json.neu").exists());
        let _ = std::fs::remove_dir_all(&o);
    }

    #[test]
    fn wiederholung_sprengt_die_tafel_nicht() {
        let o = std::env::temp_dir().join(format!("stellwerk-voll-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&o);
        std::fs::create_dir_all(&o).unwrap();
        let karten: Vec<Value> = (0..500).map(|i| json!({"id": format!("a{i}"), "titel": "t", "spalte": 1, "wieder": "tag"})).collect();
        speichern(&o, &json!({"karten": karten})).unwrap();
        assert!(karte(&o, &json!({"id": "a0", "spalte": 3})).unwrap_err().contains("voll"));
        assert_eq!(liste(&laden(&o).unwrap(), "karten").len(), 500);
        karte(&o, &json!({"id": "a0", "titel": "geht noch"})).unwrap();
        let _ = std::fs::remove_dir_all(&o);
    }

    #[test]
    fn inhalt_passt_zum_stand() {
        let o = std::env::temp_dir().join(format!("stellwerk-stand-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&o);
        std::fs::create_dir_all(&o).unwrap();
        std::thread::scope(|s| {
            let skript = s.spawn(|| (0..200).for_each(|i| drop(karte(&o, &json!({"titel": format!("k{i}")})).unwrap())));
            let mut gesehen = HashMap::new();
            while !skript.is_finished() {
                let p = laden(&o).unwrap();
                let n = liste(&p, "karten").len();
                assert_eq!(*gesehen.entry(p["stand"].as_u64()).or_insert(n), n);
            }
        });
        let _ = std::fs::remove_dir_all(&o);
    }

    #[test]
    fn uhrzeit_nur_mit_tag() {
        let o = std::env::temp_dir().join(format!("stellwerk-uhr-{}", std::process::id()));
        std::fs::create_dir_all(&o).unwrap();
        let setzen = |bis: Value, uhr: &str| speichern(&o, &json!({"karten": [{"id": "u", "titel": "t", "spalte": 1, "bis": bis, "uhr": uhr}]}));
        for (bis, uhr, soll) in [(json!("2026-12-11"), "23:59", json!("23:59")), (Value::Null, "10:00", Value::Null), (json!("2026-12-11"), "", Value::Null)] {
            setzen(bis, uhr).unwrap();
            assert_eq!(laden(&o).unwrap()["karten"][0]["uhr"], soll);
        }
        let k = karte(&o, &json!({"titel": " ohne Tag ", "uhr": "10:00"})).unwrap();
        assert_eq!((&k, &k["uhr"]), (&laden(&o).unwrap()["karten"][1], &Value::Null), "die Antwort ist die gespeicherte Karte");
        for uhr in ["24:00", "9:30", "09:60", "+9:30", "0930"] {
            assert!(setzen(json!("2026-12-11"), uhr).is_err(), "{uhr}");
        }
        let _ = std::fs::remove_dir_all(&o);
    }
}
