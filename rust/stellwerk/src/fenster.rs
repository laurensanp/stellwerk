//! Fenster, Symbole und Namen fremder Programme, direkt über die Windows-API. Was daraus wird, entscheidet programme.rs.

use std::ffi::c_void;
use std::path::Path;
use std::time::Duration;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits, HBITMAP, ReleaseDC,
};
use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, HSTRING, w};

#[derive(Clone, Debug, PartialEq)]
pub struct Fenster {
    /// Handle als Zahl
    pub id: isize,
    pub pid: u32,
    pub titel: String,
    pub minimiert: bool,
    /// nimmt seit einigen Sekunden keine Eingaben an
    pub haengt: bool,
}

fn griff(id: isize) -> HWND {
    HWND(id as *mut c_void)
}

fn pid_von(h: HWND) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    pid
}

/// Alles, was auch in der Taskleiste stünde, vorderstes zuerst
/// shortcut: Fenster auf einem anderen virtuellen Desktop fehlen, Windows versteckt sie wie schlafende Store-Apps
pub fn alle() -> Vec<Fenster> {
    unsafe extern "system" fn eins(h: HWND, aus: LPARAM) -> BOOL {
        let aus = unsafe { &mut *(aus.0 as *mut Vec<Fenster>) };
        aus.extend(unsafe { lesen(h) });
        true.into()
    }
    let mut aus: Vec<Fenster> = vec![];
    let _ = unsafe { EnumWindows(Some(eins), LPARAM(&raw mut aus as isize)) };
    aus
}

unsafe fn lesen(h: HWND) -> Option<Fenster> {
    unsafe {
        let stil = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
        let gehoert_wem = GetWindow(h, GW_OWNER).is_ok_and(|o| !o.is_invalid());
        if !IsWindowVisible(h).as_bool() || stil & WS_EX_TOOLWINDOW.0 != 0 || gehoert_wem && stil & WS_EX_APPWINDOW.0 == 0 {
            return None;
        }
        let mut versteckt = 0u32;
        let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &raw mut versteckt as _, 4);
        let (mut b, mut klasse) = ([0u16; 512], [0u16; 64]);
        let (n, m) = (GetWindowTextW(h, &mut b) as usize, GetClassNameW(h, &mut klasse) as usize);
        let (titel, klasse) = (String::from_utf16_lossy(&b[..n]), String::from_utf16_lossy(&klasse[..m]));
        if versteckt != 0 || titel.is_empty() || klasse == "Progman" {
            return None; // Progman ist der Desktop
        }
        // Store-Apps stecken in einem Rahmen von Windows; das Programm selbst besitzt das Fenster darin
        let innen = if klasse == "ApplicationFrameWindow" { FindWindowExW(Some(h), None, w!("Windows.UI.Core.CoreWindow"), None).ok() } else { None };
        Some(Fenster { id: h.0 as isize, pid: pid_von(innen.unwrap_or(h)), titel, minimiert: IsIconic(h).as_bool(), haengt: IsHungAppWindow(h).as_bool() })
    }
}

pub fn nach_vorn(id: isize) -> Result<(), String> {
    let h = griff(id);
    let vorn = || (0..10).any(|_| {
        std::thread::sleep(Duration::from_millis(30));
        unsafe { GetForegroundWindow() == h }
    });
    unsafe {
        if IsIconic(h).as_bool() {
            let _ = ShowWindowAsync(h, SW_RESTORE);
        }
        SwitchToThisWindow(h, true);
        if vorn() {
            return Ok(());
        }
        // Windows lässt Programme im Hintergrund oft nur blinken; ein wiederhergestelltes Fenster kommt immer nach vorn
        let _ = ShowWindowAsync(h, SW_MINIMIZE);
        let _ = ShowWindowAsync(h, SW_RESTORE);
    }
    if vorn() { Ok(()) } else { Err("Windows hat das Fenster nicht nach vorn gelassen.".into()) }
}

/// wie das X am Fenster: das Programm darf noch fragen, ob es speichern soll.
/// Nur mit ids aus `alle()`: Sonderwerte wie 0xFFFF gingen an sämtliche Fenster.
pub fn schliessen(id: isize) -> Result<(), String> {
    unsafe { PostMessageW(Some(griff(id)), WM_CLOSE, WPARAM(0), LPARAM(0)) }
        .map_err(|_| "Windows erlaubt das nicht. Das Programm läuft vermutlich mit Admin-Rechten.".into())
}

/// Name aus den Dateieigenschaften („Brave Browser“ statt brave.exe)
pub fn programmname(exe: &Path) -> Option<String> {
    let datei = HSTRING::from(exe);
    unsafe {
        let n = GetFileVersionInfoSizeW(&datei, None);
        if n == 0 {
            return None;
        }
        let mut b = vec![0u8; n as usize];
        GetFileVersionInfoW(&datei, None, n, b.as_mut_ptr() as _).ok()?;
        let wert = |k: &str| {
            let (mut p, mut n) = (std::ptr::null_mut::<c_void>(), 0u32);
            (VerQueryValueW(b.as_ptr() as _, &HSTRING::from(k), &mut p, &mut n).as_bool() && n > 0 && !p.is_null()).then_some((p as *const u16, n as usize))
        };
        let (sprache, n) = wert(r"\VarFileInfo\Translation")?;
        if n < 4 {
            return None;
        }
        let (p, n) = wert(&format!(r"\StringFileInfo\{:04x}{:04x}\FileDescription", *sprache, *sprache.add(1)))?;
        let t = String::from_utf16_lossy(std::slice::from_raw_parts(p, n));
        // manche Programme geben die Länge zu groß an, der Text endet trotzdem an der 0
        Some(t.split('\0').next().unwrap_or("").trim().to_owned()).filter(|t| !t.is_empty())
    }
}

const GROESSE: usize = 48;

/// Symbol des Programms als .ico mit einem Bild, 48 px
pub fn symbol(exe: &Path) -> Option<Vec<u8>> {
    let mut datei = [0u16; 260];
    let pfad: Vec<u16> = std::os::windows::ffi::OsStrExt::encode_wide(exe.as_os_str()).collect();
    datei.get_mut(..pfad.len()).filter(|_| pfad.len() < 260)?.copy_from_slice(&pfad);
    unsafe {
        let mut icon = [HICON::default()];
        if PrivateExtractIconsW(&datei, 0, GROESSE as i32, GROESSE as i32, Some(&mut icon), None, 0) != 1 || icon[0].is_invalid() {
            return None;
        }
        let mut i = ICONINFO::default();
        let da = GetIconInfo(icon[0], &mut i).is_ok();
        let _ = DestroyIcon(icon[0]);
        if !da {
            return None;
        }
        let (farbe, maske) = (bildpunkte(i.hbmColor), bildpunkte(i.hbmMask));
        let _ = (DeleteObject(i.hbmColor.into()), DeleteObject(i.hbmMask.into()));
        Some(ico(farbe?, &maske?))
    }
}

/// BGRA, unterste Zeile zuerst
unsafe fn bildpunkte(b: HBITMAP) -> Option<Vec<u8>> {
    let mut aus = vec![0u8; GROESSE * GROESSE * 4];
    let mut i = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER { biSize: 40, biWidth: GROESSE as i32, biHeight: GROESSE as i32, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() },
        ..Default::default()
    };
    unsafe {
        let dc = GetDC(None);
        let n = GetDIBits(dc, b, 0, GROESSE as u32, Some(aus.as_mut_ptr() as _), &mut i, DIB_RGB_COLORS);
        ReleaseDC(None, dc);
        (n == GROESSE as i32).then_some(aus)
    }
}

fn ico(mut farbe: Vec<u8>, maske: &[u8]) -> Vec<u8> {
    // alte Symbole haben keine Deckkraft, nur die Maske (weiß = durchsichtig)
    if farbe.chunks(4).all(|p| p[3] == 0) {
        farbe.chunks_mut(4).zip(maske.chunks(4)).for_each(|(f, m)| f[3] = if m[0] == 0 { 255 } else { 0 });
    }
    let leer = GROESSE * GROESSE.div_ceil(32) * 4; // 1-Bit-Maske dahinter, bei 32 Bit Farbe ohne Wirkung
    let mut aus = vec![0, 0, 1, 0, 1, 0, GROESSE as u8, GROESSE as u8, 0, 0, 1, 0, 32, 0];
    aus.extend(((40 + farbe.len() + leer) as u32).to_le_bytes());
    aus.extend(22u32.to_le_bytes());
    for w in [40, GROESSE as u32, 2 * GROESSE as u32, 32 << 16 | 1, 0, 0, 0, 0, 0, 0] {
        aus.extend(w.to_le_bytes());
    }
    aus.extend(farbe);
    aus.resize(aus.len() + leer, 0);
    aus
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symbol_und_name() {
        let exe = Path::new(r"C:\Windows\explorer.exe");
        let s = symbol(exe).unwrap();
        assert_eq!((&s[..6], s.len()), (&[0, 0, 1, 0, 1, 0][..], 22 + 40 + 48 * 48 * 4 + 48 * 8));
        assert!(s[62..62 + 48 * 48 * 4].chunks(4).any(|p| p[3] > 0), "ganz durchsichtig");
        assert!(programmname(exe).is_some());
        let fehlt = Path::new(r"C:\gibt\es\nicht.exe");
        assert!(symbol(fehlt).is_none() && programmname(fehlt).is_none());
        // ohne Deckkraft zählt die Maske
        let mut maske = vec![0; 48 * 48 * 4];
        maske[0] = 255;
        let i = ico(vec![0; 48 * 48 * 4], &maske);
        assert_eq!((i[62 + 3], i[62 + 7]), (0, 255));
    }

    #[test]
    fn fenster_lesbar() {
        assert!(alle().iter().all(|f| f.pid != 0 && !f.titel.is_empty()));
    }
}
