//! Is Windows battery saver (called energy saver since Windows 11 24H2) on right now?

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Once;

#[repr(C)]
#[derive(Default)]
struct PowerStatus {
    ac: u8,
    flag: u8,
    percent: u8,
    /// 1 while battery saver is on
    saver: u8,
    life: u32,
    full_life: u32,
}

#[repr(C)]
struct Guid(u32, u16, u16, [u8; 8]);

/// GUID_ENERGY_SAVER_STATUS: 0 off, 1 standard, 2 high savings. Also covers energy saver
/// while plugged in, which the older status byte may not.
const ENERGY_SAVER: Guid = Guid(0x550e8400, 0xe29b, 0x41d4, [0xa7, 0x16, 0x44, 0x66, 0x55, 0x44, 0x00, 0x00]);

#[repr(C)]
struct Setting {
    id: Guid,
    len: u32,
    data: u32,
}

#[repr(C)]
struct Subscription {
    callback: unsafe extern "system" fn(*mut core::ffi::c_void, u32, *const Setting) -> u32,
    context: *mut core::ffi::c_void,
}

#[link(name = "kernel32")]
extern "system" {
    fn GetSystemPowerStatus(s: *mut PowerStatus) -> i32;
}
#[link(name = "powrprof")]
extern "system" {
    fn PowerSettingRegisterNotification(setting: *const Guid, flags: u32, recipient: *const Subscription, handle: *mut *mut core::ffi::c_void) -> u32;
}

const DEVICE_NOTIFY_CALLBACK: u32 = 2;
const PBT_POWERSETTINGCHANGE: u32 = 0x8013;

static LEVEL: AtomicU32 = AtomicU32::new(0);

unsafe extern "system" fn changed(_: *mut core::ffi::c_void, kind: u32, s: *const Setting) -> u32 {
    if kind == PBT_POWERSETTINGCHANGE && !s.is_null() && (*s).len >= 4 {
        LEVEL.store((*s).data, Ordering::Relaxed);
    }
    0
}

/// Cheap enough to ask every second. Windows versions without the energy saver setting
/// refuse the subscription and only have the status byte.
pub fn is_on() -> bool {
    static SUBSCRIBE: Once = Once::new();
    SUBSCRIBE.call_once(|| unsafe {
        let sub = Subscription { callback: changed, context: std::ptr::null_mut() };
        let mut handle = std::ptr::null_mut(); // kept for the life of the process
        PowerSettingRegisterNotification(&ENERGY_SAVER, DEVICE_NOTIFY_CALLBACK, &sub, &mut handle);
    });
    let mut s = PowerStatus::default();
    let byte = unsafe { GetSystemPowerStatus(&mut s) } != 0 && s.saver == 1;
    byte || LEVEL.load(Ordering::Relaxed) > 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_matches_windows() {
        assert_eq!(std::mem::size_of::<PowerStatus>(), 12);
        assert_eq!(std::mem::size_of::<Guid>(), 16);
        assert_eq!(std::mem::offset_of!(Setting, data), 20);
    }

    #[test]
    fn can_be_asked_again_and_again() {
        for _ in 0..3 {
            is_on();
        }
    }
}
