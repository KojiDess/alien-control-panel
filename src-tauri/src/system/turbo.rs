//! Turbo Boost mode (off, aggressive, or the plan's own) through the hidden "Processor performance boost mode" power setting
//! of the active power plan (plugged in and on battery). Original values are journaled and
//! restored on switch-off, on exit, or on the next launch after a crash.

use super::{read_journal, remove_journal, write_journal};
use crate::activity;
use crate::settings::Boost;
use anyhow::{bail, Result};
use serde_json::json;

const JOURNAL: &str = "turbo_restore.json";

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
struct Guid {
    d1: u32,
    d2: u16,
    d3: u16,
    d4: [u8; 8],
}

impl Guid {
    const fn new(d1: u32, d2: u16, d3: u16, d4: [u8; 8]) -> Self {
        Self { d1, d2, d3, d4 }
    }
    fn to_string(self) -> String {
        let d = self.d4;
        format!(
            "{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
            self.d1, self.d2, self.d3, d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7]
        )
    }
    fn parse(s: &str) -> Option<Self> {
        let h: String = s.chars().filter(|c| c.is_ascii_hexdigit()).collect();
        if h.len() != 32 {
            return None;
        }
        let b = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
        let mut d4 = [0u8; 8];
        for (k, v) in d4.iter_mut().enumerate() {
            *v = b(16 + k * 2)?;
        }
        Some(Self::new(
            u32::from_str_radix(&h[0..8], 16).ok()?,
            u16::from_str_radix(&h[8..12], 16).ok()?,
            u16::from_str_radix(&h[12..16], 16).ok()?,
            d4,
        ))
    }
}

const SUB_PROCESSOR: Guid = Guid::new(0x54533251, 0x82be, 0x4824, [0x96, 0xc1, 0x47, 0xb6, 0x0b, 0x74, 0x0d, 0x00]);
const PERFBOOSTMODE: Guid = Guid::new(0xbe337238, 0x0d82, 0x4146, [0xa9, 0x60, 0x4f, 0x37, 0x49, 0xd4, 0x70, 0xc7]);

#[link(name = "powrprof")]
extern "system" {
    fn PowerGetActiveScheme(root: *mut core::ffi::c_void, active: *mut *mut Guid) -> u32;
    fn PowerReadACValueIndex(root: *mut core::ffi::c_void, scheme: *const Guid, sub: *const Guid, setting: *const Guid, value: *mut u32) -> u32;
    fn PowerReadDCValueIndex(root: *mut core::ffi::c_void, scheme: *const Guid, sub: *const Guid, setting: *const Guid, value: *mut u32) -> u32;
    fn PowerWriteACValueIndex(root: *mut core::ffi::c_void, scheme: *const Guid, sub: *const Guid, setting: *const Guid, value: u32) -> u32;
    fn PowerWriteDCValueIndex(root: *mut core::ffi::c_void, scheme: *const Guid, sub: *const Guid, setting: *const Guid, value: u32) -> u32;
    fn PowerSetActiveScheme(root: *mut core::ffi::c_void, scheme: *const Guid) -> u32;
}
#[link(name = "kernel32")]
extern "system" {
    fn LocalFree(mem: *mut core::ffi::c_void) -> *mut core::ffi::c_void;
}

fn check(rc: u32, what: &str) -> Result<()> {
    if rc != 0 {
        bail!("{what} failed (error {rc})");
    }
    Ok(())
}

fn active_scheme() -> Result<Guid> {
    unsafe {
        let mut p: *mut Guid = std::ptr::null_mut();
        check(PowerGetActiveScheme(std::ptr::null_mut(), &mut p), "PowerGetActiveScheme")?;
        let g = *p;
        LocalFree(p.cast());
        Ok(g)
    }
}

fn read(scheme: Guid) -> Result<(u32, u32)> {
    let (mut ac, mut dc) = (0u32, 0u32);
    unsafe {
        check(PowerReadACValueIndex(std::ptr::null_mut(), &scheme, &SUB_PROCESSOR, &PERFBOOSTMODE, &mut ac), "read AC")?;
        check(PowerReadDCValueIndex(std::ptr::null_mut(), &scheme, &SUB_PROCESSOR, &PERFBOOSTMODE, &mut dc), "read DC")?;
    }
    Ok((ac, dc))
}

fn write(scheme: Guid, ac: u32, dc: u32) -> Result<()> {
    unsafe {
        check(PowerWriteACValueIndex(std::ptr::null_mut(), &scheme, &SUB_PROCESSOR, &PERFBOOSTMODE, ac), "write AC")?;
        check(PowerWriteDCValueIndex(std::ptr::null_mut(), &scheme, &SUB_PROCESSOR, &PERFBOOSTMODE, dc), "write DC")?;
        if active_scheme()? == scheme {
            check(PowerSetActiveScheme(std::ptr::null_mut(), &scheme), "PowerSetActiveScheme")?; // apply now
        }
    }
    Ok(())
}

pub fn mode_name(v: u32) -> &'static str {
    match v {
        0 => "Disabled",
        1 => "Enabled",
        2 => "Aggressive",
        3 => "Efficient enabled",
        4 => "Efficient aggressive",
        5 => "Aggressive at guaranteed",
        6 => "Efficient aggressive at guaranteed",
        _ => "Custom",
    }
}

pub struct Turbo {
    /// What Alien Panel is holding the boost mode at right now.
    pub mode: Boost,
    pub original: Option<String>,
    simulated: bool,
}

/// Power-plan value to hold for a mode; None = leave the plan's own value.
fn target(mode: Boost) -> Option<u32> {
    match mode {
        Boost::Normal => None,
        Boost::Off => Some(0),
        Boost::Aggressive => Some(2),
    }
}

impl Turbo {
    pub fn new(simulated: bool) -> Self {
        if !simulated && read_journal(JOURNAL).is_some() {
            activity::push("Previous session didn't clean up: restoring Turbo Boost");
            restore();
        }
        let original = if simulated { Some("Aggressive".into()) } else { active_scheme().and_then(read).ok().map(|(ac, _)| mode_name(ac).to_string()) };
        Self { mode: Boost::Normal, original, simulated }
    }

    /// Hold `value` on the active plan, journaling that plan's original values first. Returns
    /// true if a change had to be made (used to detect something else changing it back).
    fn apply(&self, value: u32) -> Result<bool> {
        let scheme = active_scheme()?;
        let mut j = match read_journal(JOURNAL) {
            Some(serde_json::Value::Object(m)) => m,
            _ => serde_json::Map::new(),
        };
        let key = scheme.to_string();
        if !j.contains_key(&key) {
            let (ac, dc) = read(scheme)?;
            j.insert(key, json!([ac, dc]));
            write_journal(JOURNAL, &serde_json::Value::Object(j))?;
        }
        if read(scheme)? != (value, value) {
            write(scheme, value, value)?;
            return Ok(true);
        }
        Ok(false)
    }

    pub fn set(&mut self, mode: Boost) {
        if mode == self.mode {
            return;
        }
        match target(mode) {
            Some(v) => {
                if !self.simulated {
                    if let Err(e) = self.apply(v) {
                        activity::push(format!("Couldn't set Turbo Boost to {}: {e}", mode_name(v)));
                        return;
                    }
                }
                activity::push(match mode {
                    Boost::Off => "Turbo Boost off: the CPU stays at its base clock".to_string(),
                    _ => format!("Turbo Boost set to {}", mode_name(v)),
                });
            }
            None => {
                if !self.simulated {
                    restore();
                }
                activity::push(format!("Turbo Boost back to normal ({})", self.original.as_deref().unwrap_or("original setting")));
            }
        }
        self.mode = mode;
    }

    pub fn tick(&mut self) {
        if let (Some(v), false) = (target(self.mode), self.simulated) {
            if let Ok(true) = self.apply(v) {
                activity::push(format!("Turbo Boost was changed by something else, set it back to {}", mode_name(v)));
            }
        }
    }
}

fn restore() {
    if let Some(serde_json::Value::Object(j)) = read_journal(JOURNAL) {
        for (scheme, v) in j {
            if let (Some(g), Some(ac), Some(dc)) = (Guid::parse(&scheme), v[0].as_u64(), v[1].as_u64()) {
                if let Err(e) = write(g, ac as u32, dc as u32) {
                    activity::push(format!("Couldn't restore Turbo Boost on plan {scheme}: {e}"));
                }
            }
        }
    }
    remove_journal(JOURNAL);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guid_round_trip() {
        let s = "381b4222-f694-41f0-9685-ff5bb260df2e";
        assert_eq!(Guid::parse(s).unwrap().to_string(), s);
        assert_eq!(SUB_PROCESSOR.to_string(), "54533251-82be-4824-96c1-47b60b740d00");
    }

    #[test]
    fn reads_active_plan() {
        let (ac, dc) = read(active_scheme().unwrap()).unwrap();
        assert!(ac <= 6 && dc <= 6);
    }
}
