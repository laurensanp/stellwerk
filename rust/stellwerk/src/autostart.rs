//! `/api/autostart`, lesen und umschalten: Autostart-Ordner, Run-Schlüssel der Registry, geplante Aufgaben,
//! Dienste und Projekte, die andere mitstarten. Einträge für alle Konten (HKLM) sind nicht änderbar.

use crate::aktionen::{powershell, ps_text};
use crate::projekte::{Projekte, STARTER, dateien_in, klein, liste, name, text, zuordnen};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::Win32::Foundation::{ERROR_MORE_DATA, ERROR_SUCCESS};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, REG_BINARY, REG_EXPAND_SZ, REG_SZ, RegCloseKey, RegEnumValueW, RegOpenKeyExW,
    RegSetKeyValueW,
};
use windows::core::{HSTRING, PWSTR};

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN32: &str = r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run";
const GENEHMIGT: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\";

/// Werte eines Schlüssels als (Name, Typ, Rohdaten); leer, wenn es ihn nicht gibt
pub fn reg_werte(wurzel: HKEY, pfad: &str) -> Vec<(String, u32, Vec<u8>)> {
    let mut aus = vec![];
    let mut k = HKEY::default();
    if unsafe { RegOpenKeyExW(wurzel, &HSTRING::from(pfad), None, KEY_READ, &mut k) } != ERROR_SUCCESS {
        return aus;
    }
    let (mut n, mut d) = (vec![0u16; 16384], vec![0u8; 65536]);
    for i in 0.. {
        let (mut nl, mut typ, mut dl) = (n.len() as u32, 0u32, d.len() as u32);
        let r = unsafe {
            RegEnumValueW(k, i, Some(PWSTR(n.as_mut_ptr())), &mut nl, None, Some(&mut typ), Some(d.as_mut_ptr()), Some(&mut dl))
        };
        if r == ERROR_MORE_DATA {
            continue; // shortcut: Werte über 64 KB fehlen, Befehlszeilen sind höchstens 32 K Zeichen lang
        }
        if r != ERROR_SUCCESS {
            break;
        }
        aus.push((String::from_utf16_lossy(&n[..nl as usize]), typ, d[..dl as usize].to_vec()));
    }
    let _ = unsafe { RegCloseKey(k) };
    aus
}

pub fn reg_text(typ: u32, d: &[u8]) -> String {
    if typ != REG_SZ.0 && typ != REG_EXPAND_SZ.0 {
        return String::new();
    }
    let w: Vec<u16> = d.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).take_while(|c| *c != 0).collect();
    String::from_utf16_lossy(&w)
}

/// StartupApproved: erstes Byte gerade (02, 06) = an, ungerade (03, 07) = vom Task-Manager abgeschaltet.
fn genehmigt(wurzel: HKEY, unterschluessel: &str) -> HashMap<String, bool> {
    reg_werte(wurzel, &format!("{GENEHMIGT}{unterschluessel}")).into_iter().map(|(n, _, d)| (n, byte_an(&d))).collect()
}

fn byte_an(d: &[u8]) -> bool {
    d.first().is_none_or(|b| b & 1 == 0)
}

/// an, oder wann abgeschaltet (FILETIME), wie der Task-Manager
fn genehmigt_wert(an: bool) -> [u8; 12] {
    let mut w = [0; 12];
    w[0] = if an { 2 } else { 3 };
    if !an {
        let seit = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64 / 100) + 116_444_736_000_000_000;
        w[4..].copy_from_slice(&seit.to_le_bytes());
    }
    w
}

fn genehmigt_setzen(unterschluessel: &str, name: &str, an: bool) -> Result<(), String> {
    let (pfad, w) = (HSTRING::from(format!("{GENEHMIGT}{unterschluessel}")), genehmigt_wert(an));
    let r = unsafe {
        RegSetKeyValueW(HKEY_CURRENT_USER, &pfad, &HSTRING::from(name), REG_BINARY.0, Some(w.as_ptr().cast()), w.len() as u32)
    };
    if r == ERROR_SUCCESS { Ok(()) } else { Err("Die Registry ließ sich nicht ändern.".into()) }
}

fn umbenennen(von: &Path, nach: &Path) -> Result<(), String> {
    std::fs::rename(von, nach).map_err(|_| "Der Eintrag ließ sich nicht verschieben.".into())
}

fn stamm(p: &Path) -> String {
    p.file_stem().unwrap_or_default().to_string_lossy().into_owned()
}

impl Projekte {
    /// Aufgaben, Dienste und der Autostart-Ordner aller Konten; Aufgaben und Dienste höchstens alle 30 s neu.
    fn weitere_autostarts(&self) -> Vec<Value> {
        let alt = self.z().weitere.clone();
        let mut aus = match alt {
            Some((zeit, l)) if zeit.elapsed() <= Duration::from_secs(30) => l,
            _ => {
                let d = schnappschuss::autostart();
                let aufgaben = liste(&d, "aufgaben").iter().map(|a| {
                    json!({"id": format!("aufgabe:{}", text(a, "name")), "name": text(a, "name").trim_start_matches('\\'),
                           "befehl": text(a, "text").trim(), "an": a["an"], "quelle": "Geplante Aufgabe", "aenderbar": true})
                });
                let dienste = liste(&d, "dienste").iter().map(|x| {
                    json!({"id": format!("dienst:{}", text(x, "kurz")), "name": x["name"], "befehl": x["text"], "an": true,
                           "quelle": if x["laeuft"] == true { "Dienst" } else { "Dienst, gerade aus" }, "aenderbar": false,
                           "hinweis": "Dienst: nur mit Admin-Rechten, in services.msc ändern."})
                });
                let l: Vec<Value> = aufgaben.chain(dienste).collect();
                self.z().weitere = Some((Instant::now(), l.clone()));
                l
            }
        };
        let programme = std::env::var_os("ProgramData").map_or_else(|| PathBuf::from(r"C:\ProgramData"), Into::into);
        let allgemein = programme.join(r"Microsoft\Windows\Start Menu\Programs\StartUp");
        aus.extend(dateien_in(&allgemein).iter().filter(|f| !name(f).eq_ignore_ascii_case("desktop.ini")).map(|f| {
            json!({"id": format!("allgemein:{}", name(f)), "name": stamm(f), "befehl": f.to_string_lossy(), "an": true,
                   "quelle": "Autostart-Ordner, alle Konten", "aenderbar": false,
                   "hinweis": "Gilt für alle Konten: nur mit Admin-Rechten, im Task-Manager unter Autostart."})
        }));
        aus
    }

    /// Projekte, die ein anderes Projekt über eine Pfaddatei mitstartet (better-presence\clawd-pet.txt → clawd-buddy).
    /// Aus heißt: Datei in *.txt.aus umbenannt, dann findet der Starter sie nicht.
    fn startdateien(&self, ordner: &[(PathBuf, &str)]) -> Vec<Value> {
        let mut aus = vec![];
        for (o, n) in ordner {
            for f in dateien_in(o) {
                let an = !klein(&f).ends_with(".txt.aus");
                if an && !klein(&f).ends_with(".txt") || f.metadata().is_ok_and(|m| m.len() >= 1000) {
                    continue;
                }
                let t = self.lies(&f);
                let ziel = Path::new(t.trim());
                let Some((z, zn)) = ziel.parent().and_then(|p| ordner.iter().find(|(x, _)| klein(x) == klein(p))) else { continue };
                if z != o && STARTER.is_match(&name(ziel)) {
                    let datei = if an { f } else { f.with_extension("") };
                    aus.push(json!({"id": format!("datei:{}", datei.display()), "name": zn, "befehl": ziel, "an": an,
                                    "quelle": format!("Startet mit {n}"), "aenderbar": true, "projekt": zn}));
                }
            }
        }
        aus
    }

    /// POST `/api/autostart`: Eintrag umschalten, gibt den neuen Zustand zurück
    pub fn autostart_schalten(&self, projekte: &[Value], id: &str) -> Result<bool, String> {
        let (art, n) = id.split_once(':').unwrap_or((id, ""));
        let weg = || format!("{n} gibt es nicht mehr.");
        match art {
            "ordner" => {
                let aus = self.hier.join("autostart-aus");
                let pfad = |o: &Path| crate::pruefen::im_ordner(o, n).filter(|_| name(Path::new(n)) == n);
                let (Some(ein), Some(ab)) = (pfad(&self.startup), pfad(&aus)) else { return Err("Ungültiger Eintrag.".into()) };
                if ein.exists() && genehmigt(HKEY_CURRENT_USER, "StartupFolder").get(n) == Some(&false) {
                    return genehmigt_setzen("StartupFolder", n, true).map(|()| true); // der Task-Manager hatte ihn abgeschaltet
                }
                if ein.exists() {
                    if ab.exists() {
                        return Err(format!("{n} liegt schon in {}.", aus.display())); // Umbenennen überschriebe ihn
                    }
                    std::fs::create_dir_all(&aus).map_err(|_| "Der Eintrag ließ sich nicht verschieben.")?;
                    return umbenennen(&ein, &ab).map(|()| false);
                }
                if ab.exists() { umbenennen(&ab, &ein).map(|()| true) } else { Err(weg()) }
            }
            "hkcu" => {
                if !reg_werte(HKEY_CURRENT_USER, RUN).iter().any(|(x, ..)| x == n) {
                    return Err(weg());
                }
                let an = genehmigt(HKEY_CURRENT_USER, "Run").get(n) == Some(&false);
                genehmigt_setzen("Run", n, an).map(|()| an)
            }
            "aufgabe" => {
                // nur Aufgaben aus der Liste
                let e = self.weitere_autostarts().into_iter().find(|e| e["id"] == id).ok_or_else(weg)?;
                let an = e["an"] != true;
                let (pfad, kurz) = n.rsplit_once('\\').unwrap_or(("", n));
                let befehl = format!(
                    "{}-ScheduledTask -TaskPath {} -TaskName {} -ErrorAction Stop | Out-Null",
                    if an { "Enable" } else { "Disable" },
                    ps_text(&format!("{pfad}\\")),
                    ps_text(kurz)
                );
                if powershell(&befehl, 30).is_none() {
                    // mit Admin-Rechten angelegt (PhoneLock): Windows fragt per UAC nach
                    let erhoeht = format!(
                        "$p = Start-Process powershell -Verb RunAs -Wait -PassThru -ArgumentList {}; exit $p.ExitCode",
                        ps_text(&format!("-NoProfile -Command \"{befehl}\"")) // lesbar statt kodiert, Namen von Aufgaben enthalten nie \"
                    );
                    powershell(&erhoeht, 120).ok_or("Abgebrochen oder keine Admin-Rechte.")?;
                }
                self.z().weitere = None; // beim nächsten Laden frisch abfragen
                Ok(an)
            }
            "datei" => {
                let ordner: Vec<(PathBuf, &str)> = projekte.iter().map(|p| (text(p, "ordner").into(), text(p, "name"))).collect();
                if !self.startdateien(&ordner).iter().any(|e| e["id"] == id) {
                    return Err("Ungültiger Eintrag.".into());
                }
                let (ein, ab) = (PathBuf::from(n), PathBuf::from(format!("{n}.aus")));
                if ein.exists() { umbenennen(&ein, &ab).map(|()| false) } else { umbenennen(&ab, &ein).map(|()| true) }
            }
            _ => Err("Einträge für alle Konten brauchen Admin-Rechte; im Task-Manager unter Autostart ändern.".into()),
        }
    }

    pub fn autostart_liste(&self, projekte: &[Value]) -> Vec<Value> {
        let s = self.letzter();
        let ordner: Vec<(PathBuf, &str)> = projekte.iter().map(|p| (text(p, "ordner").into(), text(p, "name"))).collect();
        let projekt = |t: &str| {
            let o = zuordnen(t, ordner.iter().map(|(o, _)| o))?;
            ordner.iter().find(|(x, _)| x == o).map(|(_, n)| *n)
        };
        let abgeschaltet = klein(&self.hier.join("autostart-aus"));
        let startordner = genehmigt(HKEY_CURRENT_USER, "StartupFolder");
        let mut aus = vec![];
        for e in liste(&s, "eintraege") {
            let f = Path::new(text(e, "pfad"));
            let an = f.parent().map(klein) != Some(abgeschaltet.clone()) && startordner.get(&name(f)) != Some(&false);
            aus.push(json!({"id": format!("ordner:{}", name(f)), "name": stamm(f), "befehl": text(e, "text").trim(), "an": an,
                            "quelle": "Autostart-Ordner", "aenderbar": true, "projekt": projekt(text(e, "text"))}));
        }
        for (wurzel, pfad, gen_name, art, quelle) in [
            (HKEY_CURRENT_USER, RUN, "Run", "hkcu", "Registry, dein Konto"),
            (HKEY_LOCAL_MACHINE, RUN, "Run", "hklm", "Registry, alle Konten"),
            (HKEY_LOCAL_MACHINE, RUN32, "Run32", "hklm", "Registry, alle Konten"),
        ] {
            let g = genehmigt(wurzel, gen_name);
            for (n, typ, d) in reg_werte(wurzel, pfad) {
                let befehl = reg_text(typ, &d);
                aus.push(json!({"id": format!("{art}:{n}"), "name": n, "befehl": befehl, "quelle": quelle, "an": g.get(&n) != Some(&false),
                                "aenderbar": art == "hkcu", "projekt": projekt(&befehl)}));
            }
        }
        for mut e in self.weitere_autostarts() {
            e["projekt"] = json!(projekt(text(&e, "befehl")));
            aus.push(e);
        }
        aus.extend(self.startdateien(&ordner));
        aus.sort_by_cached_key(|e| (e["projekt"].is_null(), text(e, "name").to_lowercase()));
        aus
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_werte() {
        assert!(byte_an(&[2, 0]) && byte_an(&[6]) && byte_an(&[]));
        assert!(!byte_an(&[3, 0]) && !byte_an(&[7]));
        assert!(byte_an(&genehmigt_wert(true)) && !byte_an(&genehmigt_wert(false)));
        assert_eq!(genehmigt_wert(false)[11], 1); // eine FILETIME von heute endet oben mit 0x01
        assert_eq!(reg_text(REG_SZ.0, &[b'a', 0, b'b', 0, 0, 0, b'x', 0]), "ab");
        assert_eq!(reg_text(4, &[1, 0, 0, 0]), "");
        let w = reg_werte(HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\Windows NT\CurrentVersion");
        assert!(w.iter().any(|(n, t, d)| n == "SystemRoot" && reg_text(*t, d).to_lowercase().ends_with("windows")));
        assert!(reg_werte(HKEY_CURRENT_USER, r"Software\GibtEsNicht_Stellwerk").is_empty());
    }

    #[test]
    fn mitgestartet() {
        let basis = std::env::temp_dir().join(format!("stellwerk-autostart-{}", std::process::id()));
        let (a, b) = (basis.join("a"), basis.join("b"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        std::fs::write(a.join("pet.txt"), format!("{}\r\n", b.join("start.vbs").display())).unwrap();
        std::fs::write(a.join("alt.txt.aus"), b.join("start alt.cmd").to_string_lossy().as_bytes()).unwrap();
        std::fs::write(a.join("notiz.txt"), b.join("lies.md").to_string_lossy().as_bytes()).unwrap();
        std::fs::write(b.join("selbst.txt"), b.join("start.vbs").to_string_lossy().as_bytes()).unwrap();
        let mut pr = Projekte::neu(&basis);
        pr.startup = basis.join("startup");
        std::fs::create_dir_all(&pr.startup).unwrap();
        let mut l = pr.startdateien(&[(a.clone(), "A"), (b.clone(), "B")]);
        l.sort_by_key(|e| e["an"] == true);
        assert_eq!(l.len(), 2);
        assert_eq!((&l[0]["id"], &l[0]["an"]), (&json!(format!("datei:{}", a.join("alt.txt").display())), &json!(false)));
        assert_eq!((&l[1]["projekt"], &l[1]["quelle"]), (&json!("B"), &json!("Startet mit A")));
        // umschalten: Pfaddatei und Autostart-Ordner, hin und zurück
        let p = [json!({"ordner": a, "name": "A"}), json!({"ordner": b, "name": "B"})];
        let pet = format!("datei:{}", a.join("pet.txt").display());
        assert_eq!(pr.autostart_schalten(&p, &pet), Ok(false));
        assert!(a.join("pet.txt.aus").exists());
        assert_eq!(pr.autostart_schalten(&p, &pet), Ok(true));
        assert!(pr.autostart_schalten(&p, &format!("datei:{}", a.join("notiz.txt").display())).is_err());
        let lnk = pr.startup.join("stellwerk test 7f3.lnk");
        std::fs::write(&lnk, "x").unwrap();
        assert_eq!(pr.autostart_schalten(&p, "ordner:stellwerk test 7f3.lnk"), Ok(false));
        assert!(!lnk.exists() && basis.join(r"autostart-aus\stellwerk test 7f3.lnk").exists());
        assert_eq!(pr.autostart_schalten(&p, "ordner:stellwerk test 7f3.lnk"), Ok(true));
        assert!(lnk.exists());
        // unter demselben Namen liegt schon einer in autostart-aus: beide bleiben
        let weggelegt = basis.join(r"autostart-aus\stellwerk test 7f3.lnk");
        std::fs::write(&weggelegt, "anderer").unwrap();
        assert!(pr.autostart_schalten(&p, "ordner:stellwerk test 7f3.lnk").is_err());
        assert_eq!((std::fs::read(&lnk).unwrap(), std::fs::read(&weggelegt).unwrap()), (b"x".to_vec(), b"anderer".to_vec()));
        for falsch in ["ordner:", "ordner:..", r"ordner:..\a\pet.txt", r"ordner:C:\x", "ordner:fehlt.lnk", "hkcu:fehlt 7f3", "hklm:x", "dienst:x", ""] {
            assert!(pr.autostart_schalten(&p, falsch).is_err(), "{falsch}");
        }
        let _ = std::fs::remove_dir_all(&basis);
    }
}
