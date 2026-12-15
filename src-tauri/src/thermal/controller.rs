//! Closed-loop fan control.
//!
//! The BIOS only accepts a per-fan "boost" (0-255) on top of its own curve, so a boost value
//! alone gives different RPM at different temperatures. Every tick we read the real RPM,
//! compare it with the target and nudge the boost until the fan sits on target. While any
//! fan is manual we hold the Custom thermal profile (the only one where boost is reliable),
//! put back anything that overrides us, and force 100 % at the failsafe temperature.

use super::*;
use crate::activity;
use crate::settings::{FanMode, FanSetting};
use serde::Serialize;
use std::collections::{HashMap, VecDeque};

pub const FAILSAFE_ON: u32 = 95;
pub const FAILSAFE_OFF: u32 = 85;
const HISTORY: usize = 90;

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum FanStatus {
    Bios,
    Locked,
    Tracking,
    /// BIOS curve is above the target; boost cannot go below 0.
    Floor,
    Ceiling,
    Minimum,
}

#[derive(Debug, Clone, Serialize)]
pub struct FanState {
    pub id: u8,
    pub label: String,
    pub max: u32,
    pub rpm: u32,
    pub boost: u8,
    pub goal: Option<u32>,
    pub status: FanStatus,
    pub overrides: u32,
    pub history: VecDeque<(u32, Option<u32>)>,
    #[serde(skip)]
    written: Option<u8>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SensorState {
    pub id: u8,
    pub label: String,
    pub celsius: u32,
}

pub struct Controller {
    pub fans: Vec<FanState>,
    pub sensors: Vec<SensorState>,
    pub profiles: Vec<u8>,
    pub profile: Option<u8>,
    pub gmode: Option<u32>,
    pub failsafe: bool,
    saved_profile: Option<u8>,
    saved_gmode: Option<u32>,
}

pub fn curve_value(points: &[(i32, u8)], temp: f64) -> f64 {
    let mut pts = points.to_vec();
    pts.sort_by_key(|p| p.0);
    let Some(first) = pts.first() else { return 0.0 };
    if temp <= first.0 as f64 {
        return first.1 as f64;
    }
    for w in pts.windows(2) {
        let ((t0, p0), (t1, p1)) = (w[0], w[1]);
        if temp <= t1 as f64 {
            let span = ((t1 - t0) as f64).max(1e-6);
            return p0 as f64 + (p1 as f64 - p0 as f64) * (temp - t0 as f64) / span;
        }
    }
    pts.last().unwrap().1 as f64
}

impl Controller {
    pub fn new(dev: &mut dyn ThermalBackend, inv: &Inventory) -> Self {
        let fans = inv
            .fans
            .iter()
            .map(|&id| FanState {
                id,
                label: fan_name(id),
                max: dev.info(OP_MAX_RPM, id).ok().filter(|m| *m > 0).unwrap_or(6000),
                rpm: 0,
                boost: 0,
                goal: None,
                status: FanStatus::Bios,
                overrides: 0,
                history: VecDeque::new(),
                written: None,
            })
            .collect();
        let sensors = inv
            .sensors
            .iter()
            .map(|&id| SensorState { id, label: sensor_name(id), celsius: 0 })
            .collect();
        let gmode = dev.game_shift(GS_STATUS).ok();
        Self {
            fans,
            sensors,
            profiles: inv.profiles.clone(),
            profile: dev.info(OP_CUR_PROFILE, 0).ok().map(|p| (p & 0xFF) as u8),
            gmode,
            failsafe: false,
            saved_profile: None,
            saved_gmode: None,
        }
    }

    pub fn default_sensor_for(&self, fan_id: u8) -> Option<u8> {
        let want = if fan_name(fan_id).starts_with("GPU") { 0x06 } else { 0x01 };
        self.sensors
            .iter()
            .find(|s| s.id == want)
            .or_else(|| self.sensors.first())
            .map(|s| s.id)
    }

    fn manual(&self, settings: &HashMap<u8, FanSetting>) -> bool {
        self.failsafe || self.fans.iter().any(|f| settings.get(&f.id).is_some_and(|s| s.mode != FanMode::Bios))
    }

    pub fn in_control(&self) -> bool {
        self.saved_profile.is_some()
    }

    fn take_control(&mut self, dev: &mut dyn ThermalBackend) {
        if self.saved_profile.is_none() {
            self.saved_profile = Some(self.profile.unwrap_or(PROFILE_CUSTOM));
            self.saved_gmode = self.gmode;
            activity::push(format!(
                "Taking control of the fans (saved profile: {})",
                profile_name(self.profile.unwrap_or(0))
            ));
        }
        if self.gmode == Some(1) && dev.game_shift(GS_TOGGLE).is_ok() {
            self.gmode = Some(0);
            activity::push("Turned G-Mode off (it pins the fans at full speed)");
        }
        if self.profile != Some(PROFILE_CUSTOM) && dev.control(OP_ACTIVATE_PROFILE, PROFILE_CUSTOM, 0).is_ok() {
            self.profile = Some(PROFILE_CUSTOM);
            activity::push("Switched to the Custom thermal profile");
        }
    }

    /// Hand the fans back to the BIOS: boost 0, original profile and G-Mode.
    pub fn release(&mut self, dev: &mut dyn ThermalBackend) {
        for f in &mut self.fans {
            if f.written.is_some_and(|w| w != 0) {
                let _ = dev.control(OP_SET_BOOST, f.id, 0);
            }
            f.written = None;
        }
        if let Some(p) = self.saved_profile.take() {
            if p != PROFILE_CUSTOM {
                let _ = dev.control(OP_ACTIVATE_PROFILE, p, 0);
            }
            self.profile = Some(p);
            if self.saved_gmode == Some(1) && self.gmode != Some(1) && dev.game_shift(GS_TOGGLE).is_ok() {
                self.gmode = Some(1);
            }
            self.saved_gmode = None;
            activity::push(format!("Gave the fans back to the BIOS ({})", profile_name(p)));
        }
    }

    pub fn set_profile(&mut self, dev: &mut dyn ThermalBackend, id: u8, settings: &HashMap<u8, FanSetting>) -> Result<()> {
        if self.manual(settings) {
            bail!("Set every fan to BIOS first: manual control keeps the Custom profile locked");
        }
        dev.control(OP_ACTIVATE_PROFILE, id, 0)?;
        self.profile = Some(id);
        activity::push(format!("Thermal profile set to {}", profile_name(id)));
        Ok(())
    }

    /// Switch to a preset for a game. Refused while we hold Custom for manual fans.
    pub fn activate(&mut self, dev: &mut dyn ThermalBackend, id: u8) -> Result<()> {
        if self.in_control() {
            bail!("manual fan control holds the Custom profile");
        }
        if self.profile != Some(id) {
            dev.control(OP_ACTIVATE_PROFILE, id, 0)?;
            self.profile = Some(id);
        }
        Ok(())
    }

    /// Put a preset back after a game. If we hold Custom right now, it becomes the preset
    /// handed back when the fans return to the BIOS.
    pub fn restore_profile(&mut self, dev: &mut dyn ThermalBackend, id: u8) {
        if let Some(s) = self.saved_profile.as_mut() {
            *s = id;
        } else if self.profile != Some(id) && dev.control(OP_ACTIVATE_PROFILE, id, 0).is_ok() {
            self.profile = Some(id);
        }
    }

    pub fn tick(&mut self, dev: &mut dyn ThermalBackend, settings: &HashMap<u8, FanSetting>) {
        for s in &mut self.sensors {
            if let Ok(c) = dev.info(OP_TEMP, s.id) {
                s.celsius = c;
            }
        }
        let hottest = self.sensors.iter().map(|s| s.celsius).max().unwrap_or(0);
        if !self.failsafe && hottest >= FAILSAFE_ON {
            self.failsafe = true;
            activity::push(format!("FAILSAFE: {hottest} °C, all fans forced to 100 %"));
        } else if self.failsafe && hottest <= FAILSAFE_OFF {
            self.failsafe = false;
            activity::push("Failsafe cleared");
        }
        if let Ok(p) = dev.info(OP_CUR_PROFILE, 0) {
            self.profile = Some((p & 0xFF) as u8);
        }

        if self.manual(settings) {
            if self.saved_profile.is_some() && self.profile != Some(PROFILE_CUSTOM) {
                activity::push("Something changed the thermal profile, forcing Custom back");
            }
            self.take_control(dev);
        } else {
            self.release(dev);
        }

        let temps: HashMap<u8, u32> = self.sensors.iter().map(|s| (s.id, s.celsius)).collect();
        let failsafe = self.failsafe;
        for i in 0..self.fans.len() {
            let id = self.fans[i].id;
            let default = FanSetting::default();
            let setting = settings.get(&id).unwrap_or(&default);
            let sensor = setting.sensor.or_else(|| self.default_sensor_for(id));
            control_fan(dev, &mut self.fans[i], setting, sensor.and_then(|s| temps.get(&s).copied()), failsafe);
        }
    }
}

fn control_fan(dev: &mut dyn ThermalBackend, f: &mut FanState, s: &FanSetting, temp: Option<u32>, failsafe: bool) {
    if let Ok(r) = dev.info(OP_RPM, f.id) {
        f.rpm = r;
    }
    let actual = dev.info(OP_GET_BOOST, f.id).ok().map(|b| b as u8).or(f.written);
    let mode = if failsafe { FanMode::Fixed } else { s.mode };

    let push_hist = |f: &mut FanState| {
        f.history.push_back((f.rpm, f.goal));
        while f.history.len() > HISTORY {
            f.history.pop_front();
        }
    };

    if mode == FanMode::Bios {
        f.status = FanStatus::Bios;
        f.boost = actual.unwrap_or(0);
        f.goal = None;
        push_hist(f);
        return;
    }
    let pct = if failsafe {
        100.0
    } else if mode == FanMode::Fixed {
        s.target as f64
    } else {
        curve_value(&s.curve, temp.unwrap_or(0) as f64)
    }
    .clamp(0.0, 100.0);
    let mx = f.max as f64;
    let goal = pct / 100.0 * mx;
    f.goal = Some(goal.round() as u32);

    // AWCC or the BIOS overwrote our boost: count it and re-assert
    if let (Some(w), Some(a)) = (f.written, actual) {
        if w != a {
            f.overrides += 1;
            activity::push(format!("{} fan: boost changed externally ({w} → {a}), re-applying", f.label));
            f.written = None;
        }
    }

    let mut boost = match f.written {
        Some(_) => f.boost as f64,
        None => {
            // First step: BIOS speed ≈ base + boost/255·(max − base); treat current RPM as base.
            let base = (f.rpm as f64).min(mx * 0.95);
            if goal > base { (goal - base) / (mx - base) * 255.0 } else { 0.0 }
        }
    };
    if pct >= 99.5 {
        boost = 255.0;
    } else if pct <= 0.5 {
        boost = 0.0;
    } else {
        let err = (goal - f.rpm as f64) / mx;
        if err.abs() > 0.015 {
            boost += 0.22 * err * 255.0; // gentle: fans take ~2 s to respond
        }
    }
    let boost = boost.round().clamp(0.0, 255.0) as u8;
    if Some(boost) != f.written && dev.control(OP_SET_BOOST, f.id, boost).is_ok() {
        f.written = Some(boost);
    }
    f.boost = boost;

    let err = f.rpm as f64 - goal;
    f.status = if pct <= 0.5 {
        FanStatus::Minimum
    } else if err.abs() <= 0.04 * mx {
        FanStatus::Locked
    } else if boost == 0 && err > 0.0 {
        FanStatus::Floor
    } else if boost == 255 && err < 0.0 {
        FanStatus::Ceiling
    } else {
        FanStatus::Tracking
    };
    push_hist(f);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::thermal::sim::SimBackend;

    fn fixed(pct: u8) -> FanSetting {
        FanSetting { mode: FanMode::Fixed, target: pct, ..Default::default() }
    }

    #[test]
    fn curve_interpolates_and_clamps() {
        let c = vec![(40, 20), (60, 40), (80, 100)];
        assert_eq!(curve_value(&c, 30.0), 20.0);
        assert_eq!(curve_value(&c, 50.0), 30.0);
        assert_eq!(curve_value(&c, 90.0), 100.0);
    }

    #[test]
    fn takes_custom_profile_and_releases() {
        let mut dev = SimBackend::new();
        let inv = discover(&mut dev).unwrap();
        let mut c = Controller::new(&mut dev, &inv);
        assert_eq!(c.profile, Some(0xA0));
        let mut s = HashMap::new();
        s.insert(0x32, fixed(80));
        c.tick(&mut dev, &s);
        assert_eq!(c.profile, Some(PROFILE_CUSTOM));
        assert!(c.fans[0].boost > 0);
        c.tick(&mut dev, &HashMap::new());
        assert_eq!(c.profile, Some(0xA0));
        assert_eq!(dev.info(OP_GET_BOOST, 0x32).unwrap(), 0);
    }

    #[test]
    fn full_speed_sends_max_boost() {
        let mut dev = SimBackend::new();
        let inv = discover(&mut dev).unwrap();
        let mut c = Controller::new(&mut dev, &inv);
        let s = HashMap::from([(0x33, fixed(100))]);
        c.tick(&mut dev, &s);
        assert_eq!(dev.info(OP_GET_BOOST, 0x33).unwrap(), 255);
    }

    #[test]
    fn reasserts_overwritten_boost() {
        let mut dev = SimBackend::new();
        let inv = discover(&mut dev).unwrap();
        let mut c = Controller::new(&mut dev, &inv);
        let s = HashMap::from([(0x32, fixed(90))]);
        c.tick(&mut dev, &s);
        dev.control(OP_SET_BOOST, 0x32, 0).unwrap(); // someone else writes
        c.tick(&mut dev, &s);
        assert_eq!(c.fans[0].overrides, 1);
        assert!(dev.info(OP_GET_BOOST, 0x32).unwrap() > 0);
    }

    #[test]
    fn restored_preset_survives_manual_control() {
        let mut dev = SimBackend::new();
        let inv = discover(&mut dev).unwrap();
        let mut c = Controller::new(&mut dev, &inv);
        let s = HashMap::from([(0x32, fixed(40))]);
        c.tick(&mut dev, &s); // holds Custom, saved Balanced
        assert!(c.activate(&mut dev, 0xA1).is_err());
        c.restore_profile(&mut dev, 0xA3);
        assert_eq!(c.profile, Some(PROFILE_CUSTOM));
        c.tick(&mut dev, &HashMap::new()); // release hands back the restored preset
        assert_eq!(c.profile, Some(0xA3));
        c.activate(&mut dev, 0xA1).unwrap();
        assert_eq!(dev.info(OP_CUR_PROFILE, 0).unwrap() & 0xFF, 0xA1);
    }

    #[test]
    fn profile_change_refused_while_manual() {
        let mut dev = SimBackend::new();
        let inv = discover(&mut dev).unwrap();
        let mut c = Controller::new(&mut dev, &inv);
        let s = HashMap::from([(0x32, fixed(50))]);
        assert!(c.set_profile(&mut dev, 0xA3, &s).is_err());
        assert!(c.set_profile(&mut dev, 0xA3, &HashMap::new()).is_ok());
    }
}
