//! Alienware thermal interface ("AWCC" WMI methods in ROOT\WMI, class AWCCWmiMethodFunction).
//!
//! Protocol reference: the Linux kernel driver `drivers/platform/x86/dell/alienware-wmi-wmax.c`.
//! Every call takes one u32 argument packed as `op | arg1 << 8 | arg2 << 16 | arg3 << 24`
//! and returns one u32 (`0xFFFFFFFF` / `0xFFFFFFFE` mean "not supported").

pub mod controller;
pub mod journal;
pub mod sim;
pub mod wmi;

use anyhow::{bail, Result};

pub const THERMAL_INFORMATION: &str = "Thermal_Information";
pub const THERMAL_CONTROL: &str = "Thermal_Control";
pub const GAME_SHIFT_STATUS: &str = "GameShiftStatus";

pub const OP_SYS_DESC: u8 = 0x02;
pub const OP_RES_ID: u8 = 0x03;
pub const OP_TEMP: u8 = 0x04;
pub const OP_RPM: u8 = 0x05;
pub const OP_MIN_RPM: u8 = 0x08;
pub const OP_MAX_RPM: u8 = 0x09;
pub const OP_CUR_PROFILE: u8 = 0x0B;
pub const OP_GET_BOOST: u8 = 0x0C;
pub const OP_ACTIVATE_PROFILE: u8 = 0x01;
pub const OP_SET_BOOST: u8 = 0x02;
pub const GS_TOGGLE: u8 = 0x01;
pub const GS_STATUS: u8 = 0x02;
pub const PROFILE_CUSTOM: u8 = 0x00;
pub const PROFILE_GMODE: u8 = 0xAB;

pub fn pack(op: u8, a1: u8, a2: u8, a3: u8) -> u32 {
    op as u32 | (a1 as u32) << 8 | (a2 as u32) << 16 | (a3 as u32) << 24
}

/// Raw access to the three AWCC methods. Implemented by the real WMI device and the simulator.
pub trait ThermalBackend {
    fn call(&mut self, method: &str, arg: u32) -> Result<u32>;

    fn checked(&mut self, method: &str, arg: u32) -> Result<u32> {
        let v = self.call(method, arg)?;
        if v == 0xFFFF_FFFF || v == 0xFFFF_FFFE {
            bail!("{method} 0x{arg:08X} not supported on this model");
        }
        Ok(v)
    }
    fn info(&mut self, op: u8, a1: u8) -> Result<u32> {
        self.checked(THERMAL_INFORMATION, pack(op, a1, 0, 0))
    }
    fn control(&mut self, op: u8, a1: u8, a2: u8) -> Result<u32> {
        self.checked(THERMAL_CONTROL, pack(op, a1, a2, 0))
    }
    fn game_shift(&mut self, op: u8) -> Result<u32> {
        self.checked(GAME_SHIFT_STATUS, pack(op, 0, 0, 0))
    }
}

pub fn fan_name(id: u8) -> String {
    match id {
        0x32 => "CPU", 0x33 => "GPU", 0x34 => "PCI", 0x35 => "Mid", 0x36 => "Top",
        0x37 => "Side", 0x38 => "Storage", 0x39 => "Storage 2", 0x3A => "Front",
        0x3B => "CPU 2", 0x3C => "GPU 2", 0x3D => "Top 2", 0x3E => "Top 3",
        0x3F => "Front 2", 0x40 => "Bottom", 0x41 => "Bottom 2",
        _ => return format!("Fan {id:#04x}"),
    }
    .to_string()
}

pub fn sensor_name(id: u8) -> String {
    match id {
        0x01 => "CPU".to_string(),
        0x03 => "Front".to_string(),
        0x06 => "GPU".to_string(),
        _ => format!("Sensor {id:#04x}"),
    }
}

pub fn profile_name(id: u8) -> String {
    match id {
        0x00 => "Custom",
        0x96 | 0xA3 => "Quiet",
        0x97 | 0xA0 => "Balanced",
        0x98 | 0xA1 => "Performance",
        0x99 | 0xA4 => "Max",
        0xA2 => "Cool",
        0xA5 => "Low power",
        0xAB => "G-Mode",
        _ => return format!("Profile {id:#04x}"),
    }
    .to_string()
}

/// Quietest first, loudest last; Custom always at the bottom.
pub fn profile_rank(id: u8) -> u8 {
    match id {
        0xA5 => 0,        // Low power
        0x96 | 0xA3 => 1, // Quiet
        0xA2 => 2,        // Cool
        0x97 | 0xA0 => 3, // Balanced
        0x98 | 0xA1 => 4, // Performance
        0x99 | 0xA4 => 5, // Max
        0xAB => 6,        // G-Mode
        0x00 => 255,      // Custom
        _ => 200,
    }
}

/// What the BIOS says this machine has.
#[derive(Debug, Clone)]
pub struct Inventory {
    pub fans: Vec<u8>,
    pub sensors: Vec<u8>,
    pub profiles: Vec<u8>,
}

pub fn discover(dev: &mut dyn ThermalBackend) -> Result<Inventory> {
    let d = dev.info(OP_SYS_DESC, 0)?;
    let (nf, nt, nu, np) = (d & 0xFF, (d >> 8) & 0xFF, (d >> 16) & 0xFF, (d >> 24) & 0xFF);
    if nf > 16 || nt > 16 || nu > 16 || np > 16 {
        bail!("unexpected system description 0x{d:08X}");
    }
    let mut ids = Vec::new();
    for k in 0..(nf + nt + nu + np) {
        match dev.info(OP_RES_ID, k as u8) {
            Ok(v) => ids.push((v & 0xFF) as u8),
            Err(_) => break, // some models report more profiles than they list
        }
    }
    let (nf, nt, nu) = (nf as usize, nt as usize, nu as usize);
    let fans = ids.iter().take(nf).copied().collect();
    let sensors = ids.iter().skip(nf).take(nt).copied().collect();
    let mut profiles = vec![PROFILE_CUSTOM];
    profiles.extend(ids.iter().skip(nf + nt + nu).copied().filter(|p| *p != PROFILE_CUSTOM));
    profiles.sort_by_key(|&p| (profile_rank(p), p));
    Ok(Inventory { fans, sensors, profiles })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profiles_sort_quiet_to_loud_custom_last() {
        let mut p = vec![0x00, 0xA0, 0xA1, 0xA2, 0xA3, 0xA4];
        p.sort_by_key(|&x| (profile_rank(x), x));
        let names: Vec<String> = p.into_iter().map(profile_name).collect();
        assert_eq!(names, ["Quiet", "Cool", "Balanced", "Performance", "Max", "Custom"]);
    }

    #[test]
    fn packs_little_endian() {
        assert_eq!(pack(0x02, 0x32, 0x80, 0), 0x0080_3202);
        assert_eq!(pack(OP_ACTIVATE_PROFILE, 0xA0, 0, 0), 0xA001);
    }

    #[test]
    fn discovers_simulated_machine() {
        let mut s = sim::SimBackend::new();
        let inv = discover(&mut s).unwrap();
        assert_eq!(inv.fans, vec![0x32, 0x33]);
        assert_eq!(inv.sensors, vec![0x01, 0x06]);
        assert_eq!(inv.profiles.last(), Some(&PROFILE_CUSTOM));
        assert_eq!(inv.profiles[0], 0xA3); // Quiet first
        assert!(inv.profiles.contains(&0xA3));
    }
}
