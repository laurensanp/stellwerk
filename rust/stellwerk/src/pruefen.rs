//! Bausteine: Pfade, Geheimnisse, sicheres Schreiben.

use regex::Regex;
use serde_json::Value;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::sync::{LazyLock, Mutex};

/// Obergrenze für jeden POST-Body (Planung mit vielen Karten passt weit darunter). Größere weist schon tiny_http ab.
pub const BODY_MAX: usize = tiny_http::grenzen::BODY_MAX;

/// Pfad nur, wenn er relativ ist, kein `..` enthält und so innerhalb von `basis` bleibt.
pub fn im_ordner(basis: &Path, rel: &str) -> Option<PathBuf> {
    let p = Path::new(rel);
    p.components().all(|c| matches!(c, Component::Normal(_))).then(|| basis.join(p)).filter(|_| !rel.is_empty())
}

const GEHEIM: [&str; 11] =
    ["token", "secret", "passwort", "password", "code", "key", "pw", "schluessel", "schlüssel", "credential", "webhook"];

/// Geheimnisse in freiem Text (Logs, Befehlszeilen) durch *** ersetzen, für Zugriffe über das Netz. Lässt JSON gültig.
/// shortcut: kennt nur die üblichen Schreibweisen, ein Programm kann Geheimnisse auch anders loggen
pub fn schwaerzen(t: &str) -> String {
    static MUSTER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(r#"(?i)([?&](?:k|[\w-]*(?:key|token|code|secret|passwor[dt]))=|ntfy\.sh/|\bbearer\s+"#,
            r#"|--?[\w-]*(?:key|token|secret|passwor[dt])(?:=|\s+))[^\s"'&\\]+|\b(?:gh[a-z]_|github_pat_)\w+"#)).unwrap()
    });
    MUSTER.replace_all(t, "$1***").into_owned()
}

/// Werte geheimer Schlüssel in JSON durch "***" ersetzen (für Zugriffe über das Netz).
pub fn maskieren(v: &mut Value) {
    match v {
        Value::Object(m) => {
            for (k, w) in m.iter_mut() {
                let k = k.to_lowercase();
                if GEHEIM.iter().any(|g| k.contains(g)) && !w.is_null() {
                    *w = Value::String("***".into());
                } else {
                    maskieren(w);
                }
            }
        }
        Value::Array(a) => a.iter_mut().for_each(maskieren),
        _ => {}
    }
}

/// Steht irgendwo "***" aus `maskieren` als Wert? Dann darf der Text das Original nicht ersetzen.
pub fn maskiert(v: &Value) -> bool {
    match v {
        Value::Object(m) => m.values().any(maskiert),
        Value::Array(a) => a.iter().any(maskiert),
        _ => v == "***",
    }
}

/// Datei ganz oder gar nicht ersetzen: erst `<name>.neu` bis auf die Platte schreiben, dann umbenennen.
pub fn ersetzen(datei: &Path, inhalt: &[u8]) -> std::io::Result<()> {
    static SPERRE: Mutex<()> = Mutex::new(()); // zwei Anfragen teilen sich sonst die .neu-Datei
    let _g = SPERRE.lock().unwrap();
    let mut neu = datei.as_os_str().to_owned();
    neu.push(".neu");
    let schreiben = || {
        let mut f = std::fs::File::create(&neu)?;
        f.write_all(inhalt)?;
        f.sync_all()?;
        drop(f);
        // ein fremder Leser (Python, PowerShell) sperrt das Umbenennen, meist nur für einen Augenblick
        for _ in 0..10 {
            match std::fs::rename(&neu, datei) {
                Err(e) if matches!(e.raw_os_error(), Some(5 | 32)) => std::thread::sleep(std::time::Duration::from_millis(50)),
                r => return r,
            }
        }
        std::fs::rename(&neu, datei)
    };
    schreiben().inspect_err(|_| drop(std::fs::remove_file(&neu)))
}

pub fn json_ersetzen(datei: &Path, d: &Value) -> std::io::Result<()> {
    // indent=1 wie Python, damit Diffs/Handbearbeitung gleich aussehen
    let mut buf = Vec::new();
    let mut ser = serde_json::Serializer::with_formatter(&mut buf, serde_json::ser::PrettyFormatter::with_indent(b" "));
    serde::Serialize::serialize(d, &mut ser)?;
    ersetzen(datei, &buf)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Python und PowerShell öffnen ohne FILE_SHARE_DELETE, solange geht kein Umbenennen
    #[test]
    fn fremder_leser_stoert_nur_kurz() {
        use std::os::windows::fs::OpenOptionsExt;
        let f = std::env::temp_dir().join(format!("stellwerk-leser-{}", std::process::id()));
        std::fs::write(&f, "alt").unwrap();
        let leser = std::fs::OpenOptions::new().read(true).share_mode(3).open(&f).unwrap();
        std::thread::scope(|s| {
            s.spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(150));
                drop(leser);
            });
            ersetzen(&f, b"neu").unwrap();
        });
        assert_eq!(std::fs::read(&f).unwrap(), b"neu");
        let _ = std::fs::remove_file(&f);
    }

    #[test]
    fn ordner_und_maske() {
        let b = Path::new(r"C:\x");
        assert!(im_ordner(b, "start.vbs").is_some() && im_ordner(b, r"a\b.lnk").is_some());
        for boese in ["..", r"..\y", r"a\..\..\y", r"C:\Windows", r"\y", "../y", ""] {
            assert!(im_ordner(b, boese).is_none(), "{boese}");
        }
        let mut d = json!({"port": 1, "github_token": "abc", "liste": [{"API_KEY": "k"}], "zugang": {"passwort": "p"}, "code_ordner": null, "tokens": ["abc"]});
        maskieren(&mut d);
        assert_eq!(d, json!({"port": 1, "github_token": "***", "liste": [{"API_KEY": "***"}], "zugang": {"passwort": "***"}, "code_ordner": null, "tokens": "***"}));
        for (vorher, nachher) in [
            ("GET /?k=abc-1&x=2 HTTP", "GET /?k=***&x=2 HTTP"),
            ("https://ntfy.sh/abc/raw?poll=1", "https://ntfy.sh/***"),
            ("cloudflared.exe tunnel run --token eyJh.x_y= ende", "cloudflared.exe tunnel run --token *** ende"),
            (r#"{"a":"Authorization: Bearer abc","b":"gho_abc123"}"#, r#"{"a":"Authorization: Bearer ***","b":"***"}"#),
            ("12:00 Start -NoProfile, Rank=3, https://x.de/a?b=c", "12:00 Start -NoProfile, Rank=3, https://x.de/a?b=c"),
        ] {
            assert_eq!(schwaerzen(vorher), nachher);
        }
        assert!(maskiert(&d) && !maskiert(&json!({"a": ["x", {"b": "**"}]})));
    }
}
