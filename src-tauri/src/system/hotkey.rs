//! Global key listener: a message-only window registered for keyboard raw input with
//! RIDEV_INPUTSINK, so it sees keys whatever window has focus and without consuming them.

use crate::activity;
use std::cell::RefCell;
use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::{
    GetRawInputData, RegisterRawInputDevices, HRAWINPUT, RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER, RIDEV_INPUTSINK, RID_INPUT,
    RIM_TYPEKEYBOARD,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, RegisterClassW, HWND_MESSAGE, MSG, WINDOW_EX_STYLE, WINDOW_STYLE,
    WM_INPUT, WM_KEYDOWN, WM_SYSKEYDOWN, WNDCLASSW,
};

/// Turns raw key events into presses: the first key-down counts, auto-repeat doesn't,
/// key-up re-arms the key.
/// Only the last key pressed is tracked: auto-repeat only ever repeats that key, and any
/// other key press heals a key-up that never arrived (secure desktop, make-only devices).
#[derive(Default)]
pub struct Repeat {
    last_down: Option<u16>,
}

impl Repeat {
    pub fn press(&mut self, vk: u16, down: bool) -> bool {
        if down {
            let new = self.last_down != Some(vk);
            self.last_down = Some(vk);
            new
        } else {
            if self.last_down == Some(vk) {
                self.last_down = None;
            }
            false
        }
    }
}

pub fn key_name(vk: u16) -> String {
    match vk {
        0x70..=0x87 => format!("F{}", vk - 0x6F),
        0x30..=0x39 | 0x41..=0x5A => char::from(vk as u8).to_string(),
        0x1B => "Esc".into(),
        0x20 => "Space".into(),
        0x2C => "Print Screen".into(),
        0x13 => "Pause".into(),
        0x91 => "Scroll Lock".into(),
        0xAD => "Mute".into(),
        0xAE => "Volume down".into(),
        0xAF => "Volume up".into(),
        _ => format!("Key 0x{vk:02X}"),
    }
}

thread_local! {
    static HANDLER: RefCell<Option<(Box<dyn Fn(u16)>, Repeat)>> = const { RefCell::new(None) };
}

/// Start listening on its own thread; `on_press(vk)` runs once per key press.
pub fn spawn(on_press: impl Fn(u16) + Send + 'static) {
    let started = std::thread::Builder::new().name("alien-panel-keys".into()).spawn(move || {
        HANDLER.with(|h| *h.borrow_mut() = Some((Box::new(on_press), Repeat::default())));
        if let Err(e) = unsafe { run() } {
            activity::push(format!("Key listener unavailable: {e}"));
        }
    });
    if let Err(e) = started {
        activity::push(format!("Key listener unavailable: {e}"));
    }
}

unsafe fn run() -> windows::core::Result<()> {
    let instance = GetModuleHandleW(None)?;
    let class = w!("AlienPanelKeys");
    let wc = WNDCLASSW { lpfnWndProc: Some(wndproc), hInstance: instance.into(), lpszClassName: class, ..Default::default() };
    RegisterClassW(&wc);
    let hwnd = CreateWindowExW(WINDOW_EX_STYLE(0), class, w!(""), WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, Some(instance.into()), None)?;
    // Windows keeps one raw-input target per process for keyboards (page 1, usage 6): this
    // registration replaces the one tao makes for its device events, which the app doesn't
    // use. Nothing else in the app may register keyboard raw input, or the brightness key
    // silently stops working.
    let dev = RAWINPUTDEVICE { usUsagePage: 0x01, usUsage: 0x06, dwFlags: RIDEV_INPUTSINK, hwndTarget: hwnd };
    RegisterRawInputDevices(&[dev], std::mem::size_of::<RAWINPUTDEVICE>() as u32)?;
    let mut msg = MSG::default();
    while GetMessageW(&mut msg, None, 0, 0).as_bool() {
        DispatchMessageW(&msg);
    }
    Ok(())
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_INPUT {
        let mut raw = RAWINPUT::default();
        let mut size = std::mem::size_of::<RAWINPUT>() as u32;
        let hdr = std::mem::size_of::<RAWINPUTHEADER>() as u32;
        let n = GetRawInputData(HRAWINPUT(lp.0 as _), RID_INPUT, Some(&mut raw as *mut _ as *mut _), &mut size, hdr);
        if n != u32::MAX && raw.header.dwType == RIM_TYPEKEYBOARD.0 {
            let kb = raw.data.keyboard;
            let down = kb.Message == WM_KEYDOWN || kb.Message == WM_SYSKEYDOWN;
            HANDLER.with(|h| {
                if let Some((f, rep)) = h.borrow_mut().as_mut() {
                    if rep.press(kb.VKey, down) {
                        f(kb.VKey);
                    }
                }
            });
        }
    }
    DefWindowProcW(hwnd, msg, wp, lp)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeat_counts_once() {
        let mut r = Repeat::default();
        assert!(r.press(0x81, true));
        assert!(!r.press(0x81, true), "auto-repeat");
        assert!(!r.press(0x81, false));
        assert!(r.press(0x81, true));
    }

    #[test]
    fn missed_key_up_does_not_swallow_the_next_press() {
        let mut r = Repeat::default();
        assert!(r.press(0x81, true));
        // the key-up never arrives (secure desktop, a make-only hotkey device)
        assert!(r.press(0x41, true), "another key heals it");
        assert!(r.press(0x81, true));
        assert!(r.press(0x81, false) == false && r.press(0x81, true), "normal up/down still counts");
    }

    #[test]
    fn names_keys() {
        assert_eq!(key_name(0x81), "F18");
        assert_eq!(key_name(0x70), "F1");
        assert_eq!(key_name(0x41), "A");
        assert_eq!(key_name(0x07), "Key 0x07");
    }
}
