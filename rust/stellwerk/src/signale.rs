//! Seite „Signale“: ausgefallene Projekte, Ablauf der iPhone-App, angefangene Arbeit in den Repos und der GitHub-Posteingang.
//! Den Posteingang liest die gh-Anmeldung dieses PCs; wer ihn sehen darf, entscheidet http.rs (`posteingang_frei`).

use crate::github::{antwort, api_anfrage, gh_token};
use crate::http::Stellwerk;
use crate::projekte::{liste, text};
use crate::verlauf::{letzte_zeilen, log_ende};
use regex::Regex;
use serde_json::{Value, json};
use std::path::Path;
use std::process::Command;
use std::sync::LazyLock;
use std::time::{Duration, Instant, SystemTime};

/// für `/api/signale`
pub fn bericht(l: &Stellwerk, projekte: &[Value]) -> Value {
    let ereignisse = log_ende(&l.projekte.hier.join("verlauf.jsonl")).unwrap_or_default();
    let ereignisse: Vec<Value> = ereignisse.lines().filter_map(|z| serde_json::from_str(z).ok()).collect();
    let seit = crate::ortszeit(SystemTime::now() - Duration::from_secs(3 * 86400));
    let ablauf = std::fs::read_to_string(l.projekte.git.join(r"ios\ablauf.txt")).ok().map(|t| t.trim().to_owned());
    json!({"ausfaelle": ausfaelle(projekte, &ereignisse, &seit), "ablauf": ablauf})
}

/// Projekte mit Autostart, die nicht laufen und deren letzter Eintrag im Verlauf ein Ende ohne Zutun des Stellwerks ist
fn ausfaelle(projekte: &[Value], ereignisse: &[Value], seit: &str) -> Vec<Value> {
    let aus = |p: &&Value| p["selbst"] != true && p["autostart"] == true && liste(p, "prozesse").is_empty();
    projekte
        .iter()
        .filter(aus)
        .filter_map(|p| {
            let e = ereignisse.iter().rev().find(|e| e["p"] == p["name"] && ["an", "aus"].contains(&text(e, "art")))?;
            if text(e, "text") != "beendet" || text(e, "zeit") < seit {
                return None;
            }
            let t = p["log"].as_str().and_then(|f| log_ende(Path::new(f)).ok()).unwrap_or_default();
            let z: Vec<String> = letzte_zeilen(&t, 40).into_iter().filter(|z| !z.trim().is_empty()).map(|z| kuerzen(z, 240)).collect();
            Some(json!({"p": p["name"], "zeit": e["zeit"], "zeilen": z[z.len().saturating_sub(4)..]}))
        })
        .collect()
}

/// für `/api/angefangen`: Repos unter ~/git mit geänderten Dateien oder nicht hochgeladenen Commits, zuletzt bearbeitete zuerst.
/// Höchstens alle zwei Minuten neu, ein Durchgang startet zwei git je Repo
pub fn angefangen(l: &Stellwerk) -> Vec<Value> {
    if let Some((zeit, d)) = &l.projekte.z().angefangen
        && zeit.elapsed() < Duration::from_secs(120)
    {
        return d.clone();
    }
    let repos = l.projekte.git_repos();
    let mut d: Vec<Value> = vec![];
    for teil in repos.chunks(6) {
        d.extend(std::thread::scope(|s| {
            let f: Vec<_> = teil.iter().map(|(o, _)| s.spawn(move || repo_stand(o))).collect();
            f.into_iter().filter_map(|f| f.join().ok().flatten()).collect::<Vec<_>>()
        }));
    }
    d.sort_by_key(|r| std::cmp::Reverse(r["zeit"].as_u64()));
    l.projekte.z().angefangen = Some((Instant::now(), d.clone()));
    d
}

fn repo_stand(ordner: &Path) -> Option<Value> {
    let git = |a: &[&str]| {
        let mut k = Command::new("git");
        k.args(["--no-optional-locks", "-c", "core.fsmonitor=false", "-c", "core.quotepath=false", "-C"]).arg(ordner).args(a);
        crate::aktionen::lauf(&mut k, 10)
    };
    let (voraus, dateien) = git_lesen(&git(&["status", "--porcelain=v2", "--branch"])?);
    if voraus == 0 && dateien.is_empty() {
        return None;
    }
    let commit = git(&["log", "-1", "--format=%ct %s"]).unwrap_or_default(); // leer bei einem Repo ohne Commit
    let (zeit, betreff) = commit.trim().split_once(' ').unwrap_or(("", ""));
    Some(json!({"name": crate::projekte::name(ordner), "voraus": voraus, "zahl": dateien.len(), "dateien": dateien[..dateien.len().min(12)],
        "zeit": zeit.parse::<u64>().ok(), "commit": kuerzen(betreff, 160)}))
}

/// `git status --porcelain=v2 --branch`: (nicht hochgeladene Commits, geänderte Dateien)
fn git_lesen(t: &str) -> (u64, Vec<String>) {
    let (mut voraus, mut dateien) = (0, vec![]);
    for z in t.lines() {
        if let Some(ab) = z.strip_prefix("# branch.ab +") {
            voraus = ab.split(' ').next().and_then(|n| n.parse().ok()).unwrap_or(0);
        }
        // vor dem Pfad stehen je nach Art verschieden viele Felder; umbenannt: neuer Pfad, Tabulator, alter
        let felder = match z.as_bytes().first() {
            Some(b'1') => 9,
            Some(b'2') => 10,
            Some(b'u') => 11,
            Some(b'?') => 2,
            _ => continue,
        };
        if let Some(p) = z.splitn(felder, ' ').nth(felder - 1) {
            dateien.push(p.split('\t').next().unwrap_or(p).trim_matches('"').to_owned());
        }
    }
    (voraus, dateien)
}

fn kuerzen(t: &str, n: usize) -> String {
    let mut k: String = t.chars().take(n).collect();
    if k.len() < t.len() {
        k.push('…');
    }
    k
}

/// Kommentar ohne Zitate, HTML-Anmerkungen und Bilder
fn klartext(t: &str) -> String {
    static WEG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<!--.*?-->|!\[[^\]]*\]\([^)]*\)|<img[^>]*>").unwrap());
    static LEER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\n{3,}").unwrap());
    let t = WEG.replace_all(t, "").replace('\r', "");
    let t = t.lines().filter(|z| !z.starts_with('>')).collect::<Vec<_>>().join("\n");
    kuerzen(LEER.replace_all(&t, "\n\n").trim(), 500)
}

fn holen(l: &Stellwerk, pfad: &str) -> Result<Value, u16> {
    antwort(&(l.curl)(&api_anfrage(pfad, gh_token())).ok_or(0u16)?)
}

/// Adresse aus einer GitHub-Antwort als Pfad; nichts, was die curl-Konfiguration verlassen könnte
fn api_pfad(v: &Value) -> Option<&str> {
    v.as_str()?.strip_prefix("https://api.github.com/").filter(|p| p.bytes().all(|b| b.is_ascii_alphanumeric() || b"/._-".contains(&b)))
}

/// PATCH oder POST; GitHub antwortet darauf teils ohne Inhalt, deshalb zählt nur der Status
fn senden(l: &Stellwerk, methode: &str, pfad: &str, daten: Option<&Value>) -> Result<(), u16> {
    let mut c = format!("{}request = \"{methode}\"\n", api_anfrage(pfad, gh_token()));
    if let Some(d) = daten {
        c += &format!("data-raw = \"{}\"\n", d.to_string().replace('\\', "\\\\").replace('"', "\\\""));
    }
    let t = (l.curl)(&c).ok_or(0u16)?;
    match t.rsplit_once('\n').and_then(|(_, c)| c.parse().ok()).unwrap_or(0) {
        200..=299 => Ok(()),
        code => Err(code),
    }
}

/// GitHub-Konto der gh-Anmeldung
pub fn konto(l: &Stellwerk) -> Option<u64> {
    if let Some(k) = l.projekte.z().gh_konto {
        return Some(k);
    }
    let k = holen(l, "user").ok()?["id"].as_u64();
    l.projekte.z().gh_konto = k;
    k
}

fn meldung(l: &Stellwerk, n: &Value, konto: u64) -> Value {
    let (s, r) = (&n["subject"], &n["repository"]);
    let repo = text(r, "full_name");
    // fremde Repos, denen man nur folgt: eine Zeile genügt, der Kommentar wird nicht geholt
    let folge = n["reason"] == "subscribed" && r["owner"]["id"] != konto;
    let alt = n["unread"] == false;
    let mut e = json!({"id": n["id"], "grund": n["reason"], "titel": kuerzen(text(s, "title"), 200), "repo": repo, "folge": folge, "alt": alt,
        "zeit": n["updated_at"], "url": format!("https://github.com/{repo}")});
    let Some(sache) = api_pfad(&s["url"]) else { return e };
    let teile: Vec<&str> = sache.split('/').collect();
    if let ["repos", _, _, art @ ("issues" | "pulls"), nr] = teile[..] {
        e["nr"] = json!(nr);
        e["url"] = json!(format!("https://github.com/{repo}/{}/{nr}", if art == "pulls" { "pull" } else { art }));
    }
    if folge {
        return e;
    }
    if n["reason"] == "state_change" {
        if let Ok(d) = holen(l, sache) {
            e["lage"] = json!(if d["merged"] == true { "Zusammengeführt" } else if d["state"] == "closed" { "Geschlossen" } else { "Wieder geöffnet" });
        }
    } else if let Ok(d) = holen(l, api_pfad(&s["latest_comment_url"]).unwrap_or(sache)) {
        let wer = if d["user"].is_object() { &d["user"] } else { &d["author"] };
        (e["wer"], e["bild"], e["text"]) = (wer["login"].clone(), wer["avatar_url"].clone(), json!(klartext(text(&d, "body"))));
        if text(&d, "html_url").starts_with("https://github.com/") {
            e["url"] = d["html_url"].clone();
        }
    }
    e
}

/// für `/api/github`: ungelesene Nachrichten, dazu die drei letzten gelesenen Gespräche (`alt`); höchstens jede Minute neu (so oft erlaubt GitHub die Abfrage)
pub fn posteingang(l: &Stellwerk) -> Result<Value, String> {
    let alt = l.projekte.z().post.clone();
    if let Some((zeit, d)) = &alt
        && zeit.elapsed() < Duration::from_secs(60)
    {
        return Ok(json!({"nachrichten": d}));
    }
    let konto = konto(l).ok_or("GitHub nicht erreichbar.")?;
    let mut neu = match holen(l, "notifications?per_page=50") {
        Ok(Value::Array(a)) => a,
        // kurz gestört: letzter Stand bleibt
        r => return alt.map(|(_, d)| json!({"nachrichten": d})).ok_or_else(|| match r {
            Err(c @ 401..=404) => format!("Die GitHub-Anmeldung am PC darf den Posteingang nicht lesen ({c})."),
            _ => "GitHub nicht erreichbar.".into(),
        }),
    };
    if let Ok(Value::Array(a)) = holen(l, "notifications?all=true&per_page=50") {
        // gelesen, und jemand hat etwas geschrieben: nicht nur gefolgt, nicht nur geschlossen
        let gespraech = |n: &&Value| n["unread"] == false && n["reason"] != "state_change" && n["reason"] != "ci_activity"
            && (n["reason"] != "subscribed" || n["repository"]["owner"]["id"] == konto);
        neu.extend(a.iter().filter(gespraech).take(3).cloned());
    }
    let mut d: Vec<Value> = vec![];
    for teil in neu.chunks(8) {
        d.extend(std::thread::scope(|s| {
            let f: Vec<_> = teil.iter().map(|n| s.spawn(move || meldung(l, n, konto))).collect();
            f.into_iter().filter_map(|f| f.join().ok()).collect::<Vec<_>>()
        }));
    }
    l.projekte.z().post = Some((Instant::now(), d.clone()));
    Ok(json!({"nachrichten": d}))
}

/// für `POST /api/github`: `{"ids": [...]}` als gelesen markieren, mit `"antwort"` vorher auf die eine Nachricht antworten.
/// Wohin die Antwort geht, steht in der gemerkten Nachricht, nicht in der Anfrage.
pub fn erledigen(l: &Stellwerk, d: &Value) -> Result<Value, String> {
    let da = l.projekte.z().post.clone().map_or(vec![], |p| p.1);
    let ids: Vec<&Value> = liste(d, "ids").iter().filter_map(|i| da.iter().find(|n| n["id"] == *i)).collect();
    if ids.is_empty() {
        return Err("Die Nachricht gibt es nicht mehr.".into());
    }
    if let Some(a) = d["antwort"].as_str() {
        let a = a.trim();
        let ([n], Some(nr)) = (&ids[..], ids[0]["nr"].as_str()) else { return Err("Darauf kann man hier nicht antworten.".into()) };
        if a.is_empty() || a.chars().count() > 10_000 {
            return Err("Die Antwort ist leer oder zu lang.".into());
        }
        senden(l, "POST", &format!("repos/{}/issues/{nr}/comments", text(n, "repo")), Some(&json!({"body": a}))).map_err(|c| match c {
            0 => "GitHub hat nicht geantwortet. Sieh dort nach, bevor du noch einmal sendest.".to_owned(),
            c => format!("GitHub nimmt die Antwort nicht an ({c})."),
        })?;
    }
    let mut weg = vec![];
    for n in &ids {
        if text(n, "id").bytes().all(|b| b.is_ascii_digit()) && senden(l, "PATCH", &format!("notifications/threads/{}", text(n, "id")), None).is_ok() {
            weg.push(n["id"].clone());
        }
    }
    if let Some(p) = &mut l.projekte.z().post {
        p.1.retain(|n| n["alt"] == true || !weg.contains(&n["id"]));
    }
    if weg.len() < ids.len() && d["antwort"].is_null() {
        return Err("GitHub hat nicht alles als gelesen markiert.".into());
    }
    Ok(json!({"ok": true, "gelesen": weg}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn ausgefallen() {
        let p = |n: &str, auto: bool, proz: Value| json!({"name": n, "autostart": auto, "prozesse": proz, "log": null});
        let e = |n: &str, t: &str, art: &str, zeit: &str| json!({"p": n, "text": t, "art": art, "zeit": zeit});
        let projekte = [p("weg", true, json!([])), p("da", true, json!([1])), p("hand", false, json!([])), p("alt", true, json!([])), p("stopp", true, json!([]))];
        let ereignisse = ["weg", "da", "hand", "stopp"].map(|n| e(n, "beendet", "aus", "2026-12-13T10:00:00")).into_iter()
            .chain([e("alt", "beendet", "aus", "2026-12-01T10:00:00"), e("stopp", "gestoppt", "aus", "2026-12-13T11:00:00"), e("weg", "Update", "info", "2026-12-13T12:00:00")])
            .collect::<Vec<_>>();
        let a = ausfaelle(&projekte, &ereignisse, "2026-12-10T00:00:00");
        assert_eq!(a, [json!({"p": "weg", "zeit": "2026-12-13T10:00:00", "zeilen": []})]);
    }

    #[test]
    fn texte() {
        assert_eq!(klartext("<!-- x\ny -->> alt\r\n> zitat\nHallo ![b](u)\n\n\n\nWelt"), "Hallo \n\nWelt");
        assert_eq!(kuerzen("äöü", 2), "äö…");
        assert_eq!(api_pfad(&json!("https://api.github.com/repos/a/b.c/issues/1")), Some("repos/a/b.c/issues/1"));
        assert!(api_pfad(&json!("https://api.github.com/x\"\nurl = \"y")).is_none() && api_pfad(&json!("https://boese.de/x")).is_none() && api_pfad(&Value::Null).is_none());
    }

    #[test]
    fn git_status() {
        let t = "# branch.oid abc\n# branch.head main\n# branch.ab +19 -2\n1 .M N... 100644 100644 100644 a b src/mit leer.rs\n\
            2 R. N... 100644 100644 100644 a b R100 neu.txt\talt.txt\nu UU N... 1 2 3 4 a b c streit.rs\n? ordner/\n";
        assert_eq!(git_lesen(t), (19, ["src/mit leer.rs", "neu.txt", "streit.rs", "ordner/"].map(String::from).into()));
        assert_eq!(git_lesen("# branch.head main\n"), (0, vec![]), "ohne Gegenstück auf GitHub");
    }

    static GESENDET: Mutex<Vec<String>> = Mutex::new(vec![]);
    fn attrappe(c: &str) -> Option<String> {
        if c.contains("request = ") {
            GESENDET.lock().unwrap().push(c.into());
            return Some(if c.contains("PATCH") { "\n205" } else { "{}\n201" }.into());
        }
        let n = |id: &str, grund: &str, wem: u64| json!({"id": id, "reason": grund, "updated_at": "2026-12-13T10:00:00Z",
            "repository": {"full_name": "o/r", "owner": {"id": wem}},
            "subject": {"title": "T", "url": "https://api.github.com/repos/o/r/pulls/5", "latest_comment_url": "https://api.github.com/repos/o/r/issues/comments/9"}});
        let d = if c.contains("com/user\"") { json!({"id": 7}) }
            else if c.contains("?all=true") { let mut g = n("5", "mention", 8); g["unread"] = json!(false); let mut f = n("6", "subscribed", 8); f["unread"] = json!(false); json!([n("1", "mention", 8), g, f]) }
            else if c.contains("/notifications?") { json!([n("1", "mention", 8), n("2", "subscribed", 8), n("3", "subscribed", 7), n("4", "state_change", 8)]) }
            else if c.contains("/comments/9") { json!({"user": {"login": "wer", "avatar_url": "b"}, "body": "Hallo", "html_url": "https://github.com/o/r/pull/5#c9"}) }
            else { json!({"merged": true, "state": "closed"}) };
        Some(format!("{d}\n200"))
    }

    #[test]
    fn post() {
        let mut l = crate::http::tests::stellwerk("signale", "{}");
        l.curl = attrappe;
        let d = posteingang(&l).unwrap();
        let n = &d["nachrichten"];
        assert_eq!((&n[0]["wer"], &n[0]["text"], &n[0]["url"], &n[0]["folge"]), (&json!("wer"), &json!("Hallo"), &json!("https://github.com/o/r/pull/5#c9"), &json!(false)));
        assert_eq!((&n[1]["folge"], &n[1]["text"], &n[1]["url"]), (&json!(true), &Value::Null, &json!("https://github.com/o/r/pull/5")));
        assert_eq!((&n[2]["folge"], &n[3]["lage"]), (&json!(false), &json!("Zusammengeführt")), "eigenes Repo zählt immer");
        assert_eq!((n.as_array().unwrap().len(), &n[4]["id"], &n[4]["alt"], &n[0]["alt"]), (5, &json!("5"), &json!(true), &json!(false)));
        // unbekannte Nachricht, leere Antwort, zwei Ziele: nichts geht raus
        for falsch in [json!({"ids": ["99"], "antwort": "x"}), json!({"ids": ["1"], "antwort": " "}), json!({"ids": ["1", "3"], "antwort": "x"}), json!({})] {
            assert!(erledigen(&l, &falsch).is_err());
        }
        assert!(GESENDET.lock().unwrap().is_empty());
        erledigen(&l, &json!({"ids": ["1"], "antwort": "Zeile \"a\"\n@b \\"})).unwrap();
        let g = GESENDET.lock().unwrap().clone();
        assert!(g[0].contains("/repos/o/r/issues/5/comments\"") && g[0].contains(r#"data-raw = "{\"body\":\"Zeile \\\"a\\\"\\n@b \\\\\"}""#), "{}", g[0]);
        assert!(g[1].contains("/notifications/threads/1\"") && g.len() == 2);
        assert_eq!(posteingang(&l).unwrap()["nachrichten"].as_array().unwrap().len(), 4);
        let _ = std::fs::remove_dir_all(&l.ordner);
    }
}
