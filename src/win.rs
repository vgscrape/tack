//! The few things winit doesn't cover: the cursor in screen pixels while dragging, each monitor's
//! work area (the screen minus the taskbar), start-with-Windows, one running copy, a beep, and
//! opening a file in its default program.
use std::io;
use std::path::Path;

use windows_sys::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, LPARAM, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO};
use windows_sys::Win32::System::Diagnostics::Debug::MessageBeep;
use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW};
use windows_sys::Win32::System::Threading::{CreateEventW, CreateMutexW, EVENT_MODIFY_STATE, INFINITE, OpenEventW, SetEvent, WaitForSingleObject};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::{GetCursorPos, MB_ICONASTERISK, SW_SHOWNORMAL};

use crate::geometry::Rect;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn cursor() -> (i32, i32) {
    let mut p = POINT { x: 0, y: 0 };
    // GetCursorPos only fails without a desktop (a locked workstation); (0, 0) is harmless then.
    unsafe { GetCursorPos(&mut p) };
    (p.x, p.y)
}

pub fn left_button_down() -> bool {
    // The high bit is set while the key is down; the swap-buttons setting is already applied.
    unsafe { GetAsyncKeyState(i32::from(VK_LBUTTON)) as u16 & 0x8000 != 0 }
}

/// Work areas of all monitors, the primary first (Windows enumerates it first).
pub fn work_areas() -> Vec<Rect> {
    unsafe extern "system" fn each(monitor: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> windows_sys::core::BOOL {
        let out = unsafe { &mut *(data as *mut Vec<Rect>) };
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..unsafe { std::mem::zeroed() } };
        if unsafe { GetMonitorInfoW(monitor, &mut info) } != 0 {
            let r = info.rcWork;
            out.push(Rect::new(f64::from(r.left), f64::from(r.top), f64::from(r.right - r.left), f64::from(r.bottom - r.top)));
        }
        1
    }
    let mut out: Vec<Rect> = Vec::new();
    unsafe { EnumDisplayMonitors(std::ptr::null_mut(), std::ptr::null(), Some(each), &mut out as *mut Vec<Rect> as LPARAM) };
    out
}

/// The work area under a point, else the primary one.
pub fn area_at(x: f64, y: f64) -> Rect {
    let areas = work_areas();
    let probe = Rect::new(x, y, 0.0, 0.0);
    areas.iter().copied().find(|a| probe.center_in(a)).or_else(|| areas.first().copied()).unwrap_or(Rect::new(0.0, 0.0, 1280.0, 720.0))
}

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE: &str = "Tack";

fn exe_command() -> io::Result<String> {
    Ok(format!("\"{}\"", std::env::current_exe()?.display()))
}

/// On only when the Run entry points at this copy of Tack.
pub fn startup_enabled() -> bool {
    let mut buf = [0u16; 1024];
    let mut size = (buf.len() * 2) as u32;
    let found = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, wide(RUN_KEY).as_ptr(), wide(RUN_VALUE).as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), buf.as_mut_ptr().cast(), &mut size)
    } == 0;
    let value = String::from_utf16_lossy(&buf[..(size as usize / 2).saturating_sub(1)]);
    found && exe_command().is_ok_and(|me| me.eq_ignore_ascii_case(&value))
}

pub fn set_startup(on: bool) -> io::Result<()> {
    let key = wide(RUN_KEY);
    let name = wide(RUN_VALUE);
    let err = if on {
        let data = wide(&exe_command()?);
        unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), REG_SZ, data.as_ptr().cast(), (data.len() * 2) as u32) }
    } else {
        match unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr()) } {
            // ERROR_FILE_NOT_FOUND: already off.
            2 => 0,
            e => e,
        }
    };
    if err == 0 { Ok(()) } else { Err(io::Error::from_raw_os_error(err as i32)) }
}

/// Opens `path` in whatever program Windows has for its type, as a double-click in Explorer would.
pub fn open(path: &Path) -> io::Result<()> {
    let file = wide(&path.to_string_lossy());
    let verb = wide("open");
    let r = unsafe { ShellExecuteW(std::ptr::null_mut(), verb.as_ptr(), file.as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL) };
    // ShellExecute's odd contract: a value above 32 is success, anything else an error code.
    if r as usize > 32 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

pub fn beep() {
    unsafe { MessageBeep(MB_ICONASTERISK) };
}

/// Claims "the running Tack" for the data folder `dir`, so a test copy pointed elsewhere with
/// TACK_DATA runs beside the real one. A second launch on the same folder signals the first
/// (which calls `on_wake`, so it can bring its notes forward) and gets `false` back.
pub fn claim(dir: &Path, on_wake: impl Fn() + Send + 'static) -> io::Result<bool> {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    dir.to_string_lossy().to_lowercase().hash(&mut h);
    let tag = format!("{:016x}", h.finish());
    let (mutex_name, wake_name) = (wide(&format!(r"Local\Tack-{tag}")), wide(&format!(r"Local\Tack-{tag}-wake")));
    unsafe {
        let mutex = CreateMutexW(std::ptr::null(), 0, mutex_name.as_ptr());
        if mutex.is_null() {
            return Err(io::Error::last_os_error());
        }
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let event = OpenEventW(EVENT_MODIFY_STATE, 0, wake_name.as_ptr());
            if !event.is_null() {
                SetEvent(event);
                CloseHandle(event);
            }
            return Ok(false);
        }
        // The mutex stays open for the life of the process; that's the claim.
        let event = CreateEventW(std::ptr::null(), 0, 0, wake_name.as_ptr());
        if event.is_null() {
            return Err(io::Error::last_os_error());
        }
        let handle = event as usize;
        std::thread::Builder::new().name("tack-wake".into()).spawn(move || {
            while WaitForSingleObject(handle as _, INFINITE) == 0 {
                on_wake();
            }
        })?;
        Ok(true)
    }
}
