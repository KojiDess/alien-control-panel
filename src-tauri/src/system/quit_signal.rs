//! Lets the installer ask a running Alien Panel to quit. The app runs as administrator and
//! the installer as the user, so the installer can't close it (Restart Manager reports
//! "permission denied"). Instead the app waits on a named event that medium-integrity
//! processes may set; the NSIS pre-install hook sets it and waits for the app to exit.

/// Must match windows/installer-hooks.nsh.
pub const NAME: &str = "Local\\AlienControlPanelQuit";

use crate::activity;
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, LocalFree, HANDLE, HLOCAL};
use windows::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject, INFINITE};

/// Everyone may set and wait on it; SYSTEM and administrators get full access. The
/// medium mandatory label lets the (non-elevated) installer open it although the app
/// that created it runs elevated.
const SDDL: &str = "D:(A;;0x100002;;;WD)(A;;GA;;;SY)(A;;GA;;;BA)S:(ML;;NW;;;ME)";

pub struct Event(pub HANDLE);

// A kernel event handle may be waited on from any thread.
unsafe impl Send for Event {}

impl Drop for Event {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

pub fn create(name: &str) -> windows::core::Result<Event> {
    unsafe {
        let mut sd = PSECURITY_DESCRIPTOR::default();
        ConvertStringSecurityDescriptorToSecurityDescriptorW(PCWSTR(HSTRING::from(SDDL).as_ptr()), SDDL_REVISION_1, &mut sd, None)?;
        let sa = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd.0,
            bInheritHandle: false.into(),
        };
        let ev = CreateEventW(Some(&sa), true, false, &HSTRING::from(name));
        let _ = LocalFree(Some(HLOCAL(sd.0)));
        ev.map(Event)
    }
}

/// Wait on its own thread; `on_quit` runs once when the installer asks the app to close.
pub fn listen(on_quit: impl FnOnce() + Send + 'static) {
    let ev = match create(NAME) {
        Ok(e) => e,
        Err(e) => {
            activity::push(format!("Installer quit signal unavailable: {e}"));
            return;
        }
    };
    let _ = std::thread::Builder::new().name("alien-panel-quit".into()).spawn(move || {
        let ev = ev; // move the whole handle owner in, not just its field
        unsafe { WaitForSingleObject(ev.0, INFINITE) };
        activity::push("Installer asked Alien Panel to close");
        on_quit();
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::core::HSTRING;
    use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
    use windows::Win32::System::Threading::{OpenEventW, SetEvent, WaitForSingleObject, EVENT_MODIFY_STATE, SYNCHRONIZATION_SYNCHRONIZE};

    #[test]
    fn installer_can_set_the_quit_event() {
        let name = format!("Local\\AlienControlPanelQuitTest{}", std::process::id());
        let ev = create(&name).expect("create");
        unsafe {
            // what the installer does: open with only modify + synchronize rights, then set
            let other = OpenEventW(EVENT_MODIFY_STATE | SYNCHRONIZATION_SYNCHRONIZE, false, &HSTRING::from(name.as_str())).expect("open");
            SetEvent(other).unwrap();
            let _ = CloseHandle(other);
            assert_eq!(WaitForSingleObject(ev.0, 1000), WAIT_OBJECT_0);
        }
    }
}
