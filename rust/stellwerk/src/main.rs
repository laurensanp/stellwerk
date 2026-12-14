//! Stellwerk: lokales Dashboard, ein HTTP-Server in einer exe.
//! Ordner: Umgebung `STELLWERK_ORDNER`, sonst der Ordner der exe.
//! Port: Umgebung `STELLWERK_PORT`, sonst "port" aus einstellungen.json, sonst 8090. Lauscht nur auf 127.0.0.1.

// ohne Konsolenfenster; Ausgaben gehen nach stellwerk.log
#![cfg_attr(not(test), windows_subsystem = "windows")]

mod aktionen;
mod anmeldung;
mod autostart;
mod fenster;
mod geheim;
mod github;
mod http;
mod kalender;
mod oauth;
mod planung;
mod programme;
mod projekte;
mod pruefen;
mod signale;
mod terminal;
mod tokens;
mod verlauf;

use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use std::sync::atomic::{AtomicU16, Ordering};
use std::time::SystemTime;
use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};

/// Port, auf dem dieses Stellwerk wirklich lauscht
pub static PORT: AtomicU16 = AtomicU16::new(8090);

/// stellwerk.log im Ordner; in Tests leer, dann nur stdout
static LOGDATEI: OnceLock<PathBuf> = OnceLock::new();

fn zerlegt(t: SystemTime) -> SYSTEMTIME {
    let n = t.duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64 / 100) + 116_444_736_000_000_000; // ab 1601
    let mut s = SYSTEMTIME::default();
    let _ = unsafe { FileTimeToSystemTime(&FILETIME { dwLowDateTime: n as u32, dwHighDateTime: (n >> 32) as u32 }, &mut s) };
    s
}

fn iso(t: SYSTEMTIME) -> String {
    format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
}

pub fn utc(t: SystemTime) -> String {
    iso(zerlegt(t))
}

pub fn ortszeit(t: SystemTime) -> String {
    let mut s = SYSTEMTIME::default();
    let _ = unsafe { SystemTimeToTzSpecificLocalTime(None, &zerlegt(t), &mut s) };
    iso(s)
}

pub fn log(text: &str) {
    let z = format!("{} {text}", ortszeit(SystemTime::now()).replace('T', " "));
    println!("{z}");
    if let Some(d) = LOGDATEI.get() {
        let _ = std::fs::OpenOptions::new().create(true).append(true).open(d).and_then(|mut f| writeln!(f, "{z}"));
    }
}

fn main() {
    let ordner = std::env::var_os("STELLWERK_ORDNER").map(Into::into).unwrap_or_else(|| {
        std::env::current_exe().ok().and_then(|p| p.parent().map(Into::into)).unwrap_or_else(|| ".".into())
    });
    let _ = LOGDATEI.set(PathBuf::clone(&ordner).join("stellwerk.log"));
    // ohne Konsole ginge die Meldung sonst verloren
    std::panic::set_hook(Box::new(|i| log(&format!("Abbruch: {i}"))));
    let l = Arc::new(http::Stellwerk {
        anm: anmeldung::Anmeldung::neu(std::path::PathBuf::clone(&ordner)),
        projekte: projekte::Projekte::neu(&ordner),
        terminals: Default::default(),
        vorgaenge: Default::default(),
        curl: github::curl,
        schluessel: anmeldung::schluessel(&ordner),
        ordner,
    });
    let port = l.umgebung("STELLWERK_PORT").and_then(|p| p.parse().ok()).unwrap_or_else(|| {
        l.einst().and_then(|d| d.get("port").and_then(|p| p.as_u64())).unwrap_or(8090)
    });
    PORT.store(port as u16, Ordering::Relaxed);
    // beim Selbst-Neustart gibt der Vorgänger den Port erst nach 0,5 s frei
    let mut server = None;
    for _ in 0..40 {
        match tiny_http::Server::http(("127.0.0.1", port as u16)) {
            Ok(s) => {
                server = Some(s);
                break;
            }
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(250)),
        }
    }
    let server = server.unwrap_or_else(|| panic!("Port {port} ist belegt"));
    log(&format!("Stellwerk läuft auf http://localhost:{port}"));
    projekte::Projekte::schleifen(&l);
    for rq in server.incoming_requests() {
        let l = Arc::clone(&l);
        std::thread::spawn(move || http::bearbeiten(&l, rq));
    }
}
