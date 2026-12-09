//! Lock the app when Windows suspends or locks the session.
//!
//! The webview can be frozen during suspend, so the lock transition runs in
//! Rust on a short-lived thread. Manual lock remains the fallback if a
//! notification cannot be registered.

use crate::AppStateInner;
use std::sync::{Arc, OnceLock};

static LOCK_STATE: OnceLock<Arc<AppStateInner>> = OnceLock::new();

pub fn install(state: Arc<AppStateInner>, hwnd: Option<isize>) {
    let _ = LOCK_STATE.set(state);
    #[cfg(windows)]
    {
        power::install();
        if let Some(hwnd) = hwnd {
            wts::install(hwnd);
        }
    }
    #[cfg(not(windows))]
    {
        let _ = hwnd;
    }
}

fn lock_from_system(reason: &'static str) {
    let Some(state) = LOCK_STATE.get() else {
        return;
    };
    let state = Arc::clone(state);
    std::thread::spawn(move || {
        let _ = state.lock_now(reason);
    });
}

#[cfg(windows)]
mod power {
    use super::lock_from_system;
    use std::ffi::c_void;
    use windows_sys::Win32::Foundation::WIN32_ERROR;
    use windows_sys::Win32::System::Power::{
        DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS, PowerRegisterSuspendResumeNotification,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{DEVICE_NOTIFY_CALLBACK, PBT_APMSUSPEND};

    unsafe extern "system" fn callback(
        _context: *const c_void,
        event: u32,
        _setting: *const c_void,
    ) -> u32 {
        if event == PBT_APMSUSPEND {
            lock_from_system("suspend");
        }
        0
    }

    pub(super) fn install() {
        let params = Box::new(DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS {
            Callback: Some(callback),
            Context: std::ptr::null_mut(),
        });
        let recipient = Box::into_raw(params).cast::<c_void>();
        let mut handle: *mut c_void = std::ptr::null_mut();
        let result: WIN32_ERROR = unsafe {
            PowerRegisterSuspendResumeNotification(DEVICE_NOTIFY_CALLBACK, recipient, &mut handle)
        };
        if result != 0 {
            hragents_core::logging::error(
                "session-guard",
                &format!("power suspend notification unavailable ({result})"),
            );
        }
        // The recipient struct and registration handle intentionally live for
        // the process lifetime; the OS owns the callback registration.
    }
}

#[cfg(windows)]
mod wts {
    use super::lock_from_system;
    use windows_sys::Win32::Foundation::{HWND, LRESULT};
    use windows_sys::Win32::System::RemoteDesktop::{
        NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification,
    };
    use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
    use windows_sys::Win32::UI::WindowsAndMessaging::{WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK};

    unsafe extern "system" fn subclass(
        hwnd: HWND,
        message: u32,
        wparam: usize,
        lparam: isize,
        _id: usize,
        _data: usize,
    ) -> LRESULT {
        if message == WM_WTSSESSION_CHANGE && wparam == WTS_SESSION_LOCK as usize {
            lock_from_system("session_lock");
        }
        unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
    }

    pub(super) fn install(hwnd: isize) {
        let hwnd = hwnd as HWND;
        let registered = unsafe { WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION) };
        if registered == 0 {
            hragents_core::logging::error(
                "session-guard",
                "WTS session-lock notification unavailable",
            );
            return;
        }
        let installed = unsafe { SetWindowSubclass(hwnd, Some(subclass), 1, 0) };
        if installed == 0 {
            hragents_core::logging::error(
                "session-guard",
                "could not subclass the window for session lock",
            );
        }
    }
}
