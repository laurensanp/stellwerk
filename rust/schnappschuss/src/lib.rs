//! Schnappschuss des PCs als JSON: Prozesse, Ports, Autostart, Aufgaben; direkt über die Windows-API.
//! Genutzt vom Crate stellwerk.
use serde_json::{json, Value};
use std::ffi::c_void;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};
use windows::core::{BSTR, Interface, PCWSTR, PWSTR};
use windows::Win32::System::Variant::{VARIANT, VT_I4};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::Networking::WinSock::{AF_INET, AF_INET6};
use windows::Win32::System::Com::*;
use windows::Win32::System::Services::*;
use windows::Win32::System::TaskScheduler::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtQuerySystemInformation(klasse: u32, puffer: *mut c_void, laenge: u32, rueck: *mut u32) -> i32;
    fn NtQueryInformationProcess(h: HANDLE, klasse: u32, puffer: *mut c_void, laenge: u32, rueck: *mut u32) -> i32;
}

fn wstr(p: &[u16]) -> String {
    String::from_utf16_lossy(&p[..p.iter().position(|&c| c == 0).unwrap_or(p.len())])
}

unsafe fn befehlszeile(h: HANDLE) -> String {
    let mut n = 0u32;
    unsafe { NtQueryInformationProcess(h, 60, std::ptr::null_mut(), 0, &mut n) }; // ProcessCommandLineInformation
    if n == 0 {
        return String::new();
    }
    let mut buf = vec![0u64; (n as usize).div_ceil(8)];
    if unsafe { NtQueryInformationProcess(h, 60, buf.as_mut_ptr() as _, n, &mut n) } != 0 {
        return String::new();
    }
    // UNICODE_STRING { Length: u16, MaximumLength: u16, Buffer: *u16 }
    let p = buf.as_ptr() as *const u8;
    let laenge = unsafe { *(p as *const u16) } as usize / 2;
    let zeiger = unsafe { *(p.add(8) as *const *const u16) };
    if zeiger.is_null() {
        return String::new();
    }
    String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(zeiger, laenge) }).replace('\0', " ")
}

fn prozesse(jetzt: f64) -> Vec<Value> {
    // SystemProcessInformation liefert Name, Startzeit und RAM auch für Prozesse, die man nicht öffnen darf (Dienste).
    let mut buf: Vec<u64> = vec![0; 1 << 17];
    loop {
        let mut n = 0u32;
        let st = unsafe { NtQuerySystemInformation(5, buf.as_mut_ptr() as _, (buf.len() * 8) as u32, &mut n) };
        if st == 0 {
            break;
        }
        if st as u32 != 0xC000_0004 || buf.len() > 1 << 24 {
            return vec![]; // nicht STATUS_INFO_LENGTH_MISMATCH
        }
        buf = vec![0; (n as usize / 8 + 1) * 2];
    }
    let mut aus = vec![];
    let basis = buf.as_ptr() as *const u8;
    let mut off = 0usize;
    loop {
        unsafe {
            let e = basis.add(off);
            let feld = |o: usize| *(e.add(o) as *const u64);
            let pid = feld(80) as u32;
            let nlen = *(e.add(56) as *const u16) as usize / 2;
            let nptr = feld(64) as *const u16;
            let name = if pid == 0 { "System Idle Process".to_string() }
                       else if nptr.is_null() { String::new() }
                       else { String::from_utf16_lossy(std::slice::from_raw_parts(nptr, nlen)) };
            let start = feld(32);
            let sek = if start == 0 { 0 } else { (jetzt - (start as f64 / 1e7 - 11_644_473_600.0)) as i64 };
            let ram = feld(144);
            let cpu = (feld(40) + feld(48)) as f64 / 1e7; // Sekunden seit dem Start
            let sitzung = *(e.add(100) as *const u32);
            let (mut exe, mut cmd) = (String::new(), String::new());
            if let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
                let mut b = [0u16; 1024];
                let mut n = b.len() as u32;
                if QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n).is_ok() {
                    exe = String::from_utf16_lossy(&b[..n as usize]);
                }
                cmd = befehlszeile(h);
                let _ = CloseHandle(h);
            }
            aus.push(json!({ "pid": pid, "name": name, "exe": exe, "cmd": cmd, "sek": sek, "ram": ram,
                             "eigen": feld(8), "cpu": cpu, "eltern": feld(88) as u32, "sitzung": sitzung }));
            let next = *(e as *const u32) as usize;
            if next == 0 {
                break;
            }
            off += next;
        }
    }
    aus
}

fn ports() -> Vec<Value> {
    let mut aus = vec![];
    for fam in [AF_INET.0 as u32, AF_INET6.0 as u32] {
        let mut n = 0u32;
        unsafe {
            GetExtendedTcpTable(None, &mut n, false, fam, TCP_TABLE_OWNER_PID_LISTENER, 0);
            let mut buf = vec![0u64; (n as usize).div_ceil(8) + 1];
            if GetExtendedTcpTable(Some(buf.as_mut_ptr() as _), &mut n, false, fam, TCP_TABLE_OWNER_PID_LISTENER, 0) != 0 {
                continue;
            }
            if fam == AF_INET.0 as u32 {
                let t = &*(buf.as_ptr() as *const MIB_TCPTABLE_OWNER_PID);
                for r in std::slice::from_raw_parts(t.table.as_ptr(), t.dwNumEntries as usize) {
                    let adr = std::net::Ipv4Addr::from(u32::from_be(r.dwLocalAddr));
                    aus.push(json!({ "pid": r.dwOwningPid, "adr": adr.to_string(), "port": u16::from_be(r.dwLocalPort as u16) }));
                }
            } else {
                let t = &*(buf.as_ptr() as *const MIB_TCP6TABLE_OWNER_PID);
                for r in std::slice::from_raw_parts(t.table.as_ptr(), t.dwNumEntries as usize) {
                    let adr = std::net::Ipv6Addr::from(r.ucLocalAddr);
                    aus.push(json!({ "pid": r.dwOwningPid, "adr": adr.to_string(), "port": u16::from_be(r.dwLocalPort as u16) }));
                }
            }
        }
    }
    aus
}

fn verknuepfung(pfad: &Path) -> String {
    unsafe {
        let Ok(l) = CoCreateInstance::<_, IShellLinkW>(&ShellLink, None, CLSCTX_INPROC_SERVER) else { return String::new() };
        let Ok(pf) = l.cast::<IPersistFile>() else { return String::new() };
        let w: Vec<u16> = pfad.as_os_str().encode_wide_null();
        if pf.Load(PCWSTR(w.as_ptr()), STGM_READ).is_err() {
            return String::new();
        }
        let mut b = [0u16; 2048];
        let _ = l.GetPath(&mut b, std::ptr::null_mut(), 0u32);
        let ziel = wstr(&b);
        b.fill(0);
        let _ = l.GetArguments(&mut b);
        let arg = wstr(&b);
        b.fill(0);
        let _ = l.GetWorkingDirectory(&mut b);
        format!("{ziel} {arg} {}", wstr(&b))
    }
}

trait Breit {
    fn encode_wide_null(&self) -> Vec<u16>;
}
impl Breit for std::ffi::OsStr {
    fn encode_wide_null(&self) -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        self.encode_wide().chain([0]).collect()
    }
}

fn eintraege(ordner: &[String]) -> Vec<Value> {
    let mut aus = vec![];
    for d in ordner {
        let Ok(rd) = std::fs::read_dir(d) else { continue };
        for f in rd.flatten() {
            use std::os::windows::fs::MetadataExt;
            // wie Get-ChildItem ohne -Force: versteckte Dateien (desktop.ini) auslassen
            if !f.metadata().is_ok_and(|m| m.is_file() && m.file_attributes() & 2 == 0) {
                continue;
            }
            let p = f.path();
            let text = if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk")) {
                verknuepfung(&p)
            } else {
                let b = std::fs::read(&p).unwrap_or_default();
                if let Some(r) = b.strip_prefix(&[0xFF, 0xFE][..]) {
                    String::from_utf16_lossy(&r.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>())
                } else {
                    String::from_utf8_lossy(b.strip_prefix(&[0xEF, 0xBB, 0xBF][..]).unwrap_or(&b)).into_owned()
                }
            };
            aus.push(json!({ "pfad": p.to_string_lossy(), "text": text }));
        }
    }
    aus
}

// OLE-Datum (Tage seit 30.12.1899, lokale Zeit) als „yyyy-MM-ddTHH:mm:ss“ wie ToString('s').
fn ole_datum(d: f64) -> String {
    let sek = ((d - 25569.0) * 86400.0).round() as i64; // 25569 = 1.1.1970
    let (tage, rest) = (sek.div_euclid(86400), sek.rem_euclid(86400));
    // Tage → Datum (Howard Hinnant, civil_from_days)
    let z = tage + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let tag = doy - (153 * mp + 2) / 5 + 1;
    let monat = if mp < 10 { mp + 3 } else { mp - 9 };
    let jahr = yoe + era * 400 + i64::from(monat <= 2);
    format!("{jahr:04}-{monat:02}-{tag:02}T{:02}:{:02}:{:02}", rest / 3600, rest / 60 % 60, rest % 60)
}

fn zahl(i: i32) -> VARIANT {
    let mut v = VARIANT::default();
    unsafe {
        (*v.Anonymous.Anonymous).vt = VT_I4;
        (*v.Anonymous.Anonymous).Anonymous.lVal = i;
    }
    v
}

fn aufgaben() -> windows::core::Result<Vec<Value>> {
    let pf = std::env::var("ProgramFiles").unwrap_or_default().to_lowercase();
    let la = std::env::var("LOCALAPPDATA").unwrap_or_default().to_lowercase();
    let mut aus = vec![];
    unsafe {
        let s: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
        s.Connect(&VARIANT::default(), &VARIANT::default(), &VARIANT::default(), &VARIANT::default())?;
        let tasks = s.GetFolder(&BSTR::from("\\"))?.GetTasks(TASK_ENUM_HIDDEN.0)?;
        for i in 1..=tasks.Count()? {
            let Ok(t) = tasks.get_Item(&zahl(i)) else { continue };
            let Ok(def) = t.Definition() else { continue };
            let text = aktionen(&def);
            let klein = text.to_lowercase();
            if !(klein.contains(&pf) && !pf.is_empty() || klein.contains(&la) && !la.is_empty()) {
                continue;
            }
            let zustand = match t.State().map(|s| s.0).unwrap_or(0) {
                1 => "Disabled",
                2 => "Queued",
                3 => "Ready",
                4 => "Running",
                _ => "Unknown",
            };
            let mut benutzer = BSTR::new();
            if let Ok(p) = def.Principal() {
                let _ = p.UserId(&mut benutzer);
            }
            let zuletzt = t.LastRunTime().ok().filter(|&d| d > 36526.0).map(ole_datum).unwrap_or_default(); // > 1.1.2000
            let name = t.Name().unwrap_or_default();
            aus.push(json!({ "name": name.display().to_string(), "zustand": zustand, "text": text, "benutzer": benutzer.display().to_string(),
                             "zuletzt": zuletzt, "ergebnis": t.LastTaskResult().unwrap_or(0) as u32 }));
        }
    }
    Ok(aus)
}

fn aktionen(def: &ITaskDefinition) -> String {
    let mut teile = vec![];
    unsafe {
        if let Ok(acts) = def.Actions() {
            let mut n = 0i32;
            let _ = acts.Count(&mut n);
            for j in 1..=n {
                if let Ok(e) = acts.get_Item(j).and_then(|a| a.cast::<IExecAction>()) {
                    let mut p = BSTR::new();
                    let mut a = BSTR::new();
                    let _ = e.Path(&mut p);
                    let _ = e.Arguments(&mut a);
                    teile.push(format!("{} {}", p.display(), a.display()));
                }
            }
        }
    }
    teile.join(" ")
}

// Wie WEITERE_PS: Aufgaben außerhalb \Microsoft\ mit Anmelde- oder Start-Auslöser.
unsafe fn ordner_aufgaben(f: &ITaskFolder, aus: &mut Vec<Value>) {
    unsafe {
        let pfad = f.Path().unwrap_or_default().display().to_string();
        let k = pfad.to_lowercase();
        if k == r"\microsoft" || k.starts_with(r"\microsoft\") {
            return;
        }
        if let Ok(tasks) = f.GetTasks(TASK_ENUM_HIDDEN.0) {
            for i in 1..=tasks.Count().unwrap_or(0) {
                let Ok(t) = tasks.get_Item(&zahl(i)) else { continue };
                let Ok(def) = t.Definition() else { continue };
                let Ok(tr) = def.Triggers() else { continue };
                let mut n = 0i32;
                let _ = tr.Count(&mut n);
                let start = (1..=n).any(|j| {
                    let mut typ = TASK_TRIGGER_TYPE2(0);
                    tr.get_Item(j).is_ok_and(|x| x.Type(&mut typ).is_ok()) && (typ == TASK_TRIGGER_LOGON || typ == TASK_TRIGGER_BOOT)
                });
                if !start {
                    continue;
                }
                let mut benutzer = BSTR::new();
                if let Ok(p) = def.Principal() {
                    let _ = p.UserId(&mut benutzer);
                }
                aus.push(json!({ "name": t.Path().unwrap_or_default().display().to_string(), "an": t.State().map(|s| s.0).unwrap_or(0) != 1,
                                 "benutzer": benutzer.display().to_string(), "text": aktionen(&def) }));
            }
        }
        if let Ok(unter) = f.GetFolders(0) {
            for i in 1..=unter.Count().unwrap_or(0) {
                if let Ok(u) = unter.get_Item(&zahl(i)) {
                    ordner_aufgaben(&u, aus);
                }
            }
        }
    }
}

fn dienste() -> Vec<Value> {
    let mut aus = vec![];
    unsafe {
        let Ok(sc) = OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_ENUMERATE_SERVICE) else { return aus };
        let (mut n, mut zahl_, mut weiter) = (0u32, 0u32, 0u32);
        let _ = EnumServicesStatusExW(sc, SC_ENUM_PROCESS_INFO, SERVICE_WIN32, SERVICE_STATE_ALL, None, &mut n, &mut zahl_, Some(&mut weiter), PCWSTR::null());
        let mut buf = vec![0u8; n as usize + 4096];
        weiter = 0;
        if EnumServicesStatusExW(sc, SC_ENUM_PROCESS_INFO, SERVICE_WIN32, SERVICE_STATE_ALL, Some(&mut buf), &mut n, &mut zahl_, Some(&mut weiter), PCWSTR::null()).is_ok() {
            let liste = std::slice::from_raw_parts(buf.as_ptr() as *const ENUM_SERVICE_STATUS_PROCESSW, zahl_ as usize);
            for d in liste {
                let Ok(h) = OpenServiceW(sc, PCWSTR(d.lpServiceName.0), SERVICE_QUERY_CONFIG) else { continue };
                let mut m = 0u32;
                let _ = QueryServiceConfigW(h, None, 0, &mut m);
                let mut c = vec![0u64; m as usize / 8 + 1];
                if QueryServiceConfigW(h, Some(c.as_mut_ptr() as _), m, &mut m).is_ok() {
                    let k = &*(c.as_ptr() as *const QUERY_SERVICE_CONFIGW);
                    let pfad = k.lpBinaryPathName.to_string().unwrap_or_default();
                    if k.dwStartType == SERVICE_AUTO_START && !pfad.to_lowercase().contains(r"\windows\") {
                        aus.push(json!({ "kurz": d.lpServiceName.to_string().unwrap_or_default(), "name": d.lpDisplayName.to_string().unwrap_or_default(),
                                         "text": pfad, "laeuft": d.ServiceStatusProcess.dwCurrentState == SERVICE_RUNNING }));
                    }
                }
                let _ = CloseServiceHandle(h);
            }
        }
        let _ = CloseServiceHandle(sc);
    }
    aus
}

fn autostart_lesen() -> Value {
    let mut aufgaben = vec![];
    unsafe {
        if let Ok(s) = CoCreateInstance::<_, ITaskService>(&TaskScheduler, None, CLSCTX_INPROC_SERVER) {
            if s.Connect(&VARIANT::default(), &VARIANT::default(), &VARIANT::default(), &VARIANT::default()).is_ok() {
                if let Ok(f) = s.GetFolder(&BSTR::from("\\")) {
                    ordner_aufgaben(&f, &mut aufgaben);
                }
            }
        }
    }
    json!({ "aufgaben": aufgaben, "dienste": dienste() })
}

/// COM für diesen Aufruf; jedes geglückte CoInitializeEx braucht sein CoUninitialize (das Stellwerk ruft das dauernd auf).
fn mit_com(f: impl FnOnce() -> Value) -> Value {
    let an = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
    let v = f();
    if an {
        unsafe { CoUninitialize() };
    }
    v
}

/// Autostart-Einträge aus `ordner` (Startup-Ordner und autostart-aus), Prozesse, lauschende Ports, Aufgaben.
pub fn aufnehmen(ordner: &[String]) -> Value {
    let jetzt = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs_f64();
    mit_com(|| {
        json!({
            "zeit": jetzt,
            "eintraege": eintraege(ordner),
            "prozesse": prozesse(jetzt),
            "ports": ports(),
            "aufgaben": aufgaben().unwrap_or_default(),
        })
    })
}

/// Aufgaben mit Anmelde- oder Start-Auslöser und automatisch startende Dienste.
pub fn autostart() -> Value {
    mit_com(autostart_lesen)
}
