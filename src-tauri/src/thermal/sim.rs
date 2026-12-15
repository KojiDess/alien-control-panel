//! A fake m15 R6-like machine for development and tests: BIOS curve, boost, fan inertia.
//! Measured on a real m15 R6: with boost 0 the BIOS holds ~2,300 / ~2,600 RPM when warm
//! (60-85 C) and lets the fans drop lower when the CPU is cool.

use super::*;
use std::time::Instant;

struct SimFan {
    id: u8,
    rpm: f64,
    boost: u8,
    max: u32,
    sensor: u8,
}

pub struct SimBackend {
    fans: Vec<SimFan>,
    temps: Vec<(u8, f64)>,
    profile: u8,
    gmode: u32,
    last: Instant,
    t0: Instant,
    ids: Vec<u8>,
}

impl SimBackend {
    pub fn new() -> Self {
        Self {
            fans: vec![
                SimFan { id: 0x32, rpm: 2300.0, boost: 0, max: 4900, sensor: 0x01 },
                SimFan { id: 0x33, rpm: 2600.0, boost: 0, max: 5100, sensor: 0x06 },
            ],
            temps: vec![(0x01, 62.0), (0x06, 45.0)],
            profile: 0xA0,
            gmode: 0,
            last: Instant::now(),
            t0: Instant::now(),
            ids: vec![0x32, 0x33, 0x01, 0x06, 0xA0, 0xA1, 0xA2, 0xA3, 0xA4],
        }
    }

    fn step(&mut self) {
        let now = Instant::now();
        let dt = (now - self.last).as_secs_f64().min(2.0);
        self.last = now;
        let t = (now - self.t0).as_secs_f64();
        for f in &mut self.fans {
            let temp = self.temps.iter().find(|s| s.0 == f.sensor).map(|s| s.1).unwrap_or(50.0);
            // BIOS floor: ~1,500 RPM when cool, ~2,300+ when warm, ramps above 85 C
            let warm = ((temp - 50.0) / 12.0).clamp(0.0, 1.0);
            let hot = ((temp - 85.0) / 12.0).clamp(0.0, 1.0);
            let mut base = 1500.0 + warm * (f.max as f64 * 0.47 - 1500.0) + hot * (f.max as f64 * 0.4);
            if self.gmode == 1 || self.profile == 0xAB {
                base = f.max as f64;
            }
            let target = base + f.boost as f64 / 255.0 * (f.max as f64 - base);
            f.rpm += (target - f.rpm) * (dt / 1.8).min(1.0);
        }
        for (i, s) in self.temps.iter_mut().enumerate() {
            let fan = &self.fans[i.min(self.fans.len() - 1)];
            let load = 74.0 + 12.0 * (t / 25.0).sin();
            let goal = load - fan.rpm / fan.max as f64 * 28.0;
            s.1 += (goal - s.1) * dt / 12.0;
        }
    }

    fn jitter(&self) -> f64 {
        // deterministic small wobble so readings look alive
        ((self.t0.elapsed().as_millis() % 97) as f64 - 48.0) * 0.5
    }
}

impl Default for SimBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl ThermalBackend for SimBackend {
    fn call(&mut self, method: &str, arg: u32) -> Result<u32> {
        self.step();
        let (op, a1, a2) = ((arg & 0xFF) as u8, ((arg >> 8) & 0xFF) as u8, ((arg >> 16) & 0xFF) as u8);
        let fan = |s: &Self| s.fans.iter().position(|f| f.id == a1);
        match (method, op) {
            (THERMAL_INFORMATION, OP_SYS_DESC) => Ok(pack(2, 2, 0, 5)),
            (THERMAL_INFORMATION, OP_RES_ID) => {
                self.ids.get(a1 as usize).map(|v| *v as u32).ok_or_else(|| anyhow::anyhow!("no id"))
            }
            (THERMAL_INFORMATION, OP_TEMP) => self
                .temps
                .iter()
                .find(|s| s.0 == a1)
                .map(|s| s.1.round() as u32)
                .ok_or_else(|| anyhow::anyhow!("no sensor")),
            (THERMAL_INFORMATION, OP_RPM) => {
                let i = fan(self).ok_or_else(|| anyhow::anyhow!("no fan"))?;
                Ok((self.fans[i].rpm + self.jitter()).max(0.0) as u32)
            }
            (THERMAL_INFORMATION, OP_MIN_RPM) => Ok(0),
            (THERMAL_INFORMATION, OP_MAX_RPM) => {
                fan(self).map(|i| self.fans[i].max).ok_or_else(|| anyhow::anyhow!("no fan"))
            }
            (THERMAL_INFORMATION, OP_CUR_PROFILE) => Ok(self.profile as u32),
            (THERMAL_INFORMATION, OP_GET_BOOST) => {
                fan(self).map(|i| self.fans[i].boost as u32).ok_or_else(|| anyhow::anyhow!("no fan"))
            }
            (THERMAL_CONTROL, OP_ACTIVATE_PROFILE) => {
                self.profile = a1;
                Ok(0)
            }
            (THERMAL_CONTROL, OP_SET_BOOST) => {
                let i = fan(self).ok_or_else(|| anyhow::anyhow!("no fan"))?;
                self.fans[i].boost = a2;
                Ok(0)
            }
            (GAME_SHIFT_STATUS, GS_STATUS) => Ok(self.gmode),
            (GAME_SHIFT_STATUS, GS_TOGGLE) => {
                self.gmode ^= 1;
                Ok(self.gmode)
            }
            _ => Ok(0xFFFF_FFFF),
        }
    }
}
