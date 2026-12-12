//! Stellwerk: Grenzen, die dem Original fehlen. Der Server soll auch hinter einem Proxy ohne eigene Grenzen bestehen.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::Header;

/// Größter Body; mehr wird nach der angekündigten Länge abgewiesen
pub const BODY_MAX: usize = 1 << 20;
/// Anfragezeile und Kopfzeilen zusammen
pub const KOPF_MAX: usize = 64 * 1024;
/// Gleichzeitige Verbindungen, weitere werden sofort geschlossen
pub const VERBINDUNGEN_MAX: usize = 256;
/// Davon höchstens so viele für Anfragen über einen Proxy, der Rest bleibt für den PC selbst
pub const NETZ_MAX: usize = 64;
/// Offene Verbindung ohne neue Anfrage; länger als die 90 s, die Go-Proxys ihre Verbindungen aufheben
pub(crate) const LEERLAUF: Duration = Duration::from_secs(120);
/// Vom ersten Byte einer Anfrage bis zum Ende ihres Bodys
pub(crate) const ANFRAGE: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 30 });
/// So lange darf ein einzelnes Schreiben stocken
pub(crate) const SCHREIBEN: Duration = Duration::from_secs(30);
/// Nach einer Absage noch kurz lesen, sonst verwirft ein Verbindungsabbruch die Antwort
pub(crate) const AUSKLANG: Duration = Duration::from_secs(1);

/// Bis wann gelesen werden darf. `None`: verpasst, und das bleibt so. Sonst gälte der Rest eines halben Bodys als nächste Anfrage.
pub(crate) struct Frist(Mutex<Option<Instant>>);

impl Frist {
    pub fn neu() -> Frist {
        Frist(Mutex::new(Some(Instant::now() + LEERLAUF)))
    }

    pub fn setzen(&self, dauer: Duration) {
        if let Some(bis) = self.0.lock().unwrap().as_mut() {
            *bis = Instant::now() + dauer;
        }
    }

    pub fn rest(&self) -> Option<Duration> {
        let bis = (*self.0.lock().unwrap())?;
        bis.checked_duration_since(Instant::now()).filter(|d| !d.is_zero())
    }

    pub fn verpasst(&self) {
        *self.0.lock().unwrap() = None;
    }
}

/// Platz einer Anfrage über einen Proxy, frei nach ihrer Antwort
pub(crate) struct Platz(Arc<AtomicUsize>);

impl Platz {
    pub fn nehmen(belegt: &Arc<AtomicUsize>) -> Option<Platz> {
        let vorher = belegt.fetch_add(1, Ordering::SeqCst);
        // bei None gibt das Wegwerfen den Platz gleich wieder frei
        Some(Platz(belegt.clone())).filter(|_| vorher < NETZ_MAX)
    }
}

impl Drop for Platz {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Statuscode der Absage, wenn die Länge des Bodys nicht eindeutig oder zu groß ist
pub(crate) fn absage(headers: &[Header]) -> Option<u16> {
    if headers.iter().any(|h| h.field.equiv("Transfer-Encoding")) {
        return Some(411);
    }
    let mut laengen = headers.iter().filter(|h| h.field.equiv("Content-Length")).map(|h| h.value.as_str());
    let laenge = laengen.next()?;
    if laengen.next().is_some() || laenge.is_empty() || !laenge.bytes().all(|b| b.is_ascii_digit()) {
        return Some(400);
    }
    // lauter Ziffern, aber zu groß für usize: auch zu groß
    match laenge.parse::<usize>() {
        Ok(n) if n <= BODY_MAX => None,
        _ => Some(413),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpStream;

    /// Server, der jede Anfrage mit ihrem Pfad und der Länge des gelesenen Bodys beantwortet
    fn server() -> u16 {
        let server = crate::Server::http("127.0.0.1:0").unwrap();
        let port = server.server_addr().to_ip().unwrap().port();
        std::thread::spawn(move || {
            for mut rq in server.incoming_requests() {
                std::thread::spawn(move || {
                    let mut b = Vec::new();
                    let _ = rq.as_reader().read_to_end(&mut b);
                    let t = format!("[{} {}]", rq.url(), b.len());
                    let _ = rq.respond(crate::Response::from_string(t));
                });
            }
        });
        port
    }

    fn verbinden(port: u16) -> TcpStream {
        let s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        s
    }

    /// alles, was bis zum Ende der Verbindung kommt; ein Fehler heißt: sie blieb offen
    fn rest(mut s: TcpStream) -> String {
        let mut b = Vec::new();
        s.read_to_end(&mut b).expect("Verbindung bleibt offen");
        String::from_utf8_lossy(&b).into_owned()
    }

    fn frage(port: u16, t: &str) -> String {
        let mut s = verbinden(port);
        s.write_all(t.as_bytes()).unwrap();
        rest(s)
    }

    const ZWEI: &str = "GET /zwei HTTP/1.1\r\nConnection: close\r\n\r\n";

    /// Absage, und was auf derselben Verbindung folgt, wird nie eine Anfrage
    #[test]
    fn absagen() {
        let port = server();
        for (koepfe, code) in [
            ("Content-Length: abc", 400),
            ("Content-Length: +5", 400),
            ("Content-Length: -1", 400),
            ("Content-Length:", 400),
            ("Content-Length: 5, 5", 400),
            ("Content-Length: 5\r\ncontent-length: 5", 400),
            ("Content-Length: 1048577", 413),
            ("Content-Length: 1099511627776", 413),
            ("Content-Length: 99999999999999999999999999", 413),
            ("Transfer-Encoding: chunked", 411),
            ("Content-Length: 5\r\nTransfer-Encoding: chunked", 411),
        ] {
            let r = frage(port, &format!("POST /eins HTTP/1.1\r\n{}\r\n\r\n{}", koepfe, ZWEI));
            assert!(r.starts_with(&format!("HTTP/1.1 {}", code)) && !r.contains("/zwei"), "{}: {}", koepfe, r);
        }
        assert!(frage(port, &format!("GET / HTTP/2.0\r\n\r\n{}", ZWEI)).starts_with("HTTP/1.1 505"));
        assert!(frage(port, &format!("GET / HTTP/1.1\r\nX: {}\r\n\r\n", "x".repeat(KOPF_MAX))).starts_with("HTTP/1.1 431"));
        // genau die Grenze geht noch, und die nächste Anfrage auf derselben Verbindung auch
        let r = frage(port, &format!("POST /eins HTTP/1.1\r\nContent-Length: {}\r\n\r\n{}{}", BODY_MAX, "x".repeat(BODY_MAX), ZWEI));
        assert!(r.contains("[/eins 1048576]") && r.contains("[/zwei 0]"), "{}", r);
    }

    /// Langsame Absender: alle 100 ms ein Byte hilft nicht, die Frist gilt für die ganze Anfrage
    #[test]
    fn fristen() {
        let port = server();
        for anfang in ["GET / HTTP/1.1\r\nX: ", "POST /a HTTP/1.1\r\nContent-Length: 900\r\n\r\n", "POST /b HTTP/1.1\r\nContent-Length: 9000\r\n\r\n"] {
            let mut s = verbinden(port);
            s.write_all(anfang.as_bytes()).unwrap();
            let start = Instant::now();
            while start.elapsed() < ANFRAGE * 2 && s.write_all(b"x").is_ok() {
                std::thread::sleep(Duration::from_millis(100));
            }
            // der verspätete Rest eines Bodys ist keine neue Anfrage
            let _ = s.write_all(ZWEI.as_bytes());
            let mut b = Vec::new();
            let offen = s.read_to_end(&mut b).err().map_or(false, |e| matches!(e.kind(), std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock));
            assert!(!offen && !String::from_utf8_lossy(&b).contains("/zwei"), "{}", anfang);
        }
    }

    /// Halbe Anfragen aus dem Netz sperren den PC nicht aus
    #[test]
    fn netz() {
        let port = server();
        let halb: Vec<_> = (0..NETZ_MAX)
            .map(|_| {
                let mut s = verbinden(port);
                s.write_all(b"POST / HTTP/1.1\r\nX-Forwarded-For: 1.2.3.4\r\nContent-Length: 9000\r\n\r\nx").unwrap();
                s
            })
            .collect();
        std::thread::sleep(Duration::from_millis(300));
        let netz = format!("X-Forwarded-For: 1.2.3.4\r\n{}", "Connection: close\r\n\r\n");
        assert!(frage(port, &format!("GET / HTTP/1.1\r\n{}", netz)).starts_with("HTTP/1.1 503"));
        assert!(frage(port, ZWEI).contains("[/zwei 0]"));
        drop(halb);
        std::thread::sleep(Duration::from_millis(300));
        assert!(frage(port, &format!("GET /drei HTTP/1.1\r\n{}", netz)).contains("[/drei 0]"));
    }

    /// Über der Grenze wird geschlossen, und freie Plätze gibt es wieder
    #[test]
    fn verbindungen() {
        let port = server();
        let voll: Vec<_> = (0..VERBINDUNGEN_MAX).map(|_| verbinden(port)).collect();
        std::thread::sleep(Duration::from_millis(300));
        let mut s = verbinden(port);
        let _ = s.write_all(ZWEI.as_bytes());
        let mut b = Vec::new();
        let _ = s.read_to_end(&mut b);
        assert!(b.is_empty());
        drop(voll);
        std::thread::sleep(Duration::from_millis(300));
        assert!(frage(port, ZWEI).contains("[/zwei 0]"));
    }
}
