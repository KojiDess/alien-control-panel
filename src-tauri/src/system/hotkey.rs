//! Global key listener: a message-only window registered for keyboard raw input with
//! RIDEV_INPUTSINK, so it sees keys whatever window has focus and without consuming them.

use crate::activity;
use crate::shortcuts::{Chord, Held};
use std::cell::RefCell;
use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::{
    GetRawInputData, RegisterRawInputDevices, HRAWINPUT, RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER, RIDEV_INPUTSINK, RID_INPUT,
    RIM_TYPEKEYBOARD,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, MapVirtualKeyW, MAPVK_VK_TO_CHAR, VIRTUAL_KEY, VK_LCONTROL, VK_LMENU, VK_LWIN, VK_RCONTROL, VK_RMENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, RegisterClassW, HWND_MESSAGE, MSG, WINDOW_EX_STYLE, WINDOW_STYLE,
    WM_INPUT, WM_KEYDOWN, WM_SYSKEYDOWN, WNDCLASSW,
};

/// Turns raw key events into presses: the first key-down counts, auto-repeat doesn't,
/// key-up re-arms the key.
/// Only the last key pressed is tracked: auto-repeat only ever repeats that key, and any
/// other key press heals a key-up that never arrived (secure desktop, make-only devices).
/// Keys sent by software are tracked apart, so a macro tool can't release a key that is still
/// held down and make its auto-repeat count again.
#[derive(Default)]
pub struct Repeat {
    last_down: Option<u16>,
    injected_down: Option<u16>,
}

impl Repeat {
    pub fn press(&mut self, vk: u16, down: bool, injected: bool) -> bool {
        let new = down && self.last_down != Some(vk) && self.injected_down != Some(vk);
        let slot = if injected { &mut self.injected_down } else { &mut self.last_down };
        if down {
            *slot = Some(vk);
        } else if *slot == Some(vk) {
            *slot = None;
        }
        // A real key heals an injected key-up that never came
        if !injected && (!down || self.injected_down != Some(vk)) {
            self.injected_down = None;
        }
        new
    }
}

pub fn key_name(vk: u16) -> String {
    match vk {
        0x70..=0x87 => format!("F{}", vk - 0x6F),
        0x30..=0x39 | 0x41..=0x5A => char::from(vk as u8).to_string(),
        0x08 => "Backspace".into(),
        0x09 => "Tab".into(),
        0x0D => "Enter".into(),
        0x1B => "Esc".into(),
        0x20 => "Space".into(),
        0x21 => "Page Up".into(),
        0x22 => "Page Down".into(),
        0x23 => "End".into(),
        0x24 => "Home".into(),
        0x25 => "Left".into(),
        0x26 => "Up".into(),
        0x27 => "Right".into(),
        0x28 => "Down".into(),
        0x2D => "Insert".into(),
        0x2E => "Delete".into(),
        0x60..=0x69 => format!("Num {}", vk - 0x60),
        0x6A => "Num *".into(),
        0x6B => "Num +".into(),
        0x6D => "Num -".into(),
        0x6E => "Num .".into(),
        0x6F => "Num /".into(),
        0x2C => "Print Screen".into(),
        0x13 => "Pause".into(),
        0x91 => "Scroll Lock".into(),
        0xAD => "Mute".into(),
        0xAE => "Volume down".into(),
        0xAF => "Volume up".into(),
        0xB0 => "Next track".into(),
        0xB1 => "Previous track".into(),
        0xB2 => "Stop".into(),
        0xB3 => "Play/Pause".into(),
        // Punctuation sits on different keys in every layout: ask Windows what this one types
        0xBA..=0xC2 | 0xDB..=0xDF | 0xE2 => layout_char(vk).unwrap_or_else(|| format!("Key 0x{vk:02X}")),
        _ => format!("Key 0x{vk:02X}"),
    }
}

fn layout_char(vk: u16) -> Option<String> {
    let c = unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_CHAR) } & 0x7FFF_FFFF; // top bit: dead key
    char::from_u32(c).filter(|c| !c.is_control() && !c.is_whitespace()).map(|c| c.to_string())
}

/// Read at the moment of a press, not tracked: a missed key-up can't leave a modifier stuck.
fn modifiers() -> Held {
    let down = |k: VIRTUAL_KEY| unsafe { GetAsyncKeyState(k.0 as i32) } < 0;
    Held {
        lctrl: down(VK_LCONTROL),
        rctrl: down(VK_RCONTROL),
        lalt: down(VK_LMENU),
        ralt: down(VK_RMENU),
        shift: down(VK_SHIFT),
        win: down(VK_LWIN) || down(VK_RWIN),
    }
}

thread_local! {
    static HANDLER: RefCell<Option<(Box<dyn Fn(Chord)>, Repeat)>> = const { RefCell::new(None) };
}

/// Start listening on its own thread; `on_press(chord)` runs once per key press.
pub fn spawn(on_press: impl Fn(Chord) + Send + 'static) {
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
                    // Keys sent by software carry no device
                    if rep.press(kb.VKey, down, raw.header.hDevice.0.is_null()) {
                        f(Chord::new(kb.VKey, modifiers()));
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
        assert!(r.press(0x81, true, false));
        assert!(!r.press(0x81, true, false), "auto-repeat");
        assert!(!r.press(0x81, false, false));
        assert!(r.press(0x81, true, false));
    }

    #[test]
    fn missed_key_up_does_not_swallow_the_next_press() {
        let mut r = Repeat::default();
        assert!(r.press(0x81, true, false));
        // the key-up never arrives (secure desktop, a make-only hotkey device)
        assert!(r.press(0x41, true, false), "another key heals it");
        assert!(r.press(0x81, true, false));
        assert!(r.press(0x81, false, false) == false && r.press(0x81, true, false), "normal up/down still counts");
    }

    #[test]
    fn injected_keys_never_rearm_a_held_key() {
        let mut r = Repeat::default();
        assert!(r.press(0x51, true, false));
        for (vk, down) in [(0x51, true), (0x51, false), (0xA0, true), (0xA0, false)] {
            r.press(vk, down, true);
            assert!(!r.press(0x51, true, false), "auto-repeat after injected {vk:#x} {down}");
        }
        r.press(0x51, false, false);
        assert!(r.press(0x51, true, false));
    }

    #[test]
    fn injected_presses_count_and_heal() {
        let mut r = Repeat::default();
        assert!(r.press(0x51, true, true));
        assert!(!r.press(0x51, true, true));
        r.press(0x51, false, true);
        assert!(r.press(0x51, true, true));
        // its key-up never arrives; any real key clears it
        assert!(r.press(0x41, true, false));
        assert!(r.press(0x51, true, false));
    }

    #[test]
    fn names_keys() {
        assert_eq!(key_name(0x26), "Up");
        assert_eq!(key_name(0x65), "Num 5");
        assert_eq!(key_name(0x81), "F18");
        assert_eq!(key_name(0x70), "F1");
        assert_eq!(key_name(0x41), "A");
        assert_eq!(key_name(0x07), "Key 0x07");
    }
}
