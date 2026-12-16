//! Closed-loop fan control.
//!
//! The BIOS only accepts a per-fan "boost" (0-255) on top of its own curve, so a boost value
//! alone gives different RPM at different temperatures. Every tick we read the real RPM,
//! compare it with the target and nudge the boost until the fan sits on target. While any
//! fan is manual we hold the Custom thermal profile (the only one where boost is reliable),
//! put back anything that overrides us, and force 100 % at the failsafe temperature.

use super::journal::{Before, Journal, NoJournal};
use super::*;
use crate::activity;
use crate::settings::{FanMode, FanSetting};
use serde::Serialize;
use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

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

/// What we are holding on the machine right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Hold {
    /// Nothing: the BIOS runs the fans on the user's own preset.
    None,
    /// The Custom profile, for manual fans or the failsafe.
    Custom,
    /// G-Mode, from its shortcut.
    GMode,
}

/// The BIOS or AWCC may switch G-Mode on the same key press as we do: a change this shortly
/// before our key event is that press.
const SAME_PRESS: Duration = Duration::from_secs(2);
/// After our "off" press, keep G-Mode off this long, in case the BIOS reacts to the key later.
const OFF_CHECK: Duration = Duration::from_secs(4);
/// How long a held G-Mode may keep dropping out before we give up on it.
const GMODE_PATIENCE: Duration = Duration::from_secs(3);
/// Time for the firmware to act on a toggle before we judge it. Less than a tick.
const GMODE_SETTLE: Duration = Duration::from_millis(900);

/// G-Mode changed and it wasn't us: how things were before.
struct GmodeChange {
    at: Instant,
    gmode: Option<u32>,
    profile: Option<u8>,
}

/// G-Mode was just turned off by its shortcut and has to stay off, on this preset.
struct OffCheck {
    until: Instant,
    profile: Option<u8>,
}

pub struct Controller {
    pub fans: Vec<FanState>,
    pub sensors: Vec<SensorState>,
    pub profiles: Vec<u8>,
    pub profile: Option<u8>,
    pub gmode: Option<u32>,
    pub failsafe: bool,
    /// G-Mode was switched on by its shortcut: it wins over manual fans and game presets
    /// (never over the failsafe) until the shortcut is pressed again.
    pub gmode_held: bool,
    hold: Hold,
    /// Time of the current tick or press
    now: Instant,
    gmode_change: Option<GmodeChange>,
    off_check: Option<OffCheck>,
    /// When we last toggled G-Mode
    gmode_tried: Option<Instant>,
    /// Held, but found off since then
    gmode_lost: Option<Instant>,
    /// Turning G-Mode off failed and is being retried (logged once)
    gmode_stuck: bool,
    /// G-Mode was on at launch: the only case where quitting may turn it on
    gmode_at_launch: bool,
    /// The shortcut turned off a G-Mode we weren't holding
    gmode_turned_off: bool,
    journal: Box<dyn Journal>,
    journaled: bool,
    /// The user's own preset and G-Mode, from before we held anything.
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
    /// Without a journal: the simulator and tests.
    pub fn new(dev: &mut dyn ThermalBackend, inv: &Inventory) -> Self {
        Self::with_journal(dev, inv, Box::new(NoJournal))
    }

    pub fn with_journal(dev: &mut dyn ThermalBackend, inv: &Inventory, mut journal: Box<dyn Journal>) -> Self {
        let crashed = journal.read();
        let journaled = crashed.is_some_and(|b| match restore(dev, inv, b) {
            Ok(()) => {
                journal.remove();
                activity::push("Previous session didn't clean up: restored G-Mode and the thermal preset");
                false
            }
            Err(e) => {
                activity::push(format!("Previous session didn't clean up, and G-Mode couldn't be restored: {e}"));
                true // the next launch tries again
            }
        });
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
            gmode_held: false,
            hold: Hold::None,
            now: Instant::now(),
            gmode_change: None,
            off_check: None,
            gmode_tried: None,
            gmode_lost: None,
            gmode_stuck: false,
            gmode_at_launch: crashed.map_or(gmode == Some(1), |b| b.gmode),
            gmode_turned_off: false,
            journal,
            journaled,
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
        self.failsafe || !self.gmode_held && self.fans.iter().any(|f| settings.get(&f.id).is_some_and(|s| s.mode != FanMode::Bios))
    }

    /// We set the fan speeds ourselves, on the Custom profile.
    pub fn in_control(&self) -> bool {
        self.hold == Hold::Custom
    }

    /// The user's own preset is put aside, for manual fans, the failsafe or G-Mode.
    pub fn holding(&self) -> bool {
        self.hold != Hold::None
    }

    fn remember(&mut self, profile: Option<u8>, gmode: Option<u32>) {
        if self.saved_profile.is_none() {
            self.saved_profile = Some(profile.unwrap_or(PROFILE_CUSTOM));
            self.saved_gmode = gmode;
        }
    }

    /// The user's preset became `id` by our doing: whatever we may put back later is that one.
    fn note_profile(&mut self, id: u8) {
        if let Some(s) = self.saved_profile.as_mut() {
            *s = id;
        }
        if let Some(c) = self.gmode_change.as_mut() {
            c.profile = Some(id);
        }
        if let Some(c) = self.off_check.as_mut() {
            c.profile = Some(id);
        }
        if self.journaled {
            self.write_journal(id);
        }
    }

    fn write_journal(&mut self, profile: u8) {
        let gmode = if self.saved_profile.is_some() { self.saved_gmode == Some(1) } else { self.gmode_at_launch };
        match self.journal.write(Before { profile, gmode }) {
            Ok(()) => self.journaled = true,
            Err(e) => activity::push(format!("Couldn't note the settings to restore after a crash: {e}")),
        }
    }

    /// The firmware only offers a toggle, so look first: whatever else reacts to the G-Mode
    /// key may have switched it already. Without an answer, leave it alone.
    fn set_gmode(&mut self, dev: &mut dyn ThermalBackend, on: bool) -> Result<()> {
        let want = on as u32;
        if dev.game_shift(GS_STATUS)? != want {
            dev.game_shift(GS_TOGGLE)?;
            self.gmode_tried = Some(self.now);
        }
        self.gmode = Some(want);
        Ok(())
    }

    /// The last toggle has had time to show.
    fn settled(&self) -> bool {
        self.gmode_tried.is_none_or(|t| self.now.saturating_duration_since(t) >= GMODE_SETTLE)
    }

    /// The G-Mode shortcut. Takes effect on the next tick, which the caller runs right away.
    pub fn press_gmode(&mut self, dev: &mut dyn ThermalBackend) {
        self.press_gmode_at(dev, Instant::now());
    }

    fn press_gmode_at(&mut self, dev: &mut dyn ThermalBackend, now: Instant) {
        self.now = now;
        // What the user saw when they pressed the key
        let (gmode, profile) = match self.gmode_change.take() {
            Some(c) if now.saturating_duration_since(c.at) < SAME_PRESS => (c.gmode, c.profile),
            _ => (self.gmode, self.profile),
        };
        if self.gmode.is_none() {
            activity::push("This machine has no G-Mode, so its shortcut does nothing");
        } else if self.gmode_held {
            self.gmode_held = false;
            self.off_check = Some(OffCheck { until: now + OFF_CHECK, profile: self.saved_profile });
        } else if gmode == Some(1) {
            match self.set_gmode(dev, false) {
                Ok(()) => {
                    self.gmode_turned_off = true;
                    self.off_check = Some(OffCheck { until: now + OFF_CHECK, profile });
                    activity::push("G-Mode off");
                }
                Err(e) => activity::push(format!("Couldn't turn G-Mode off: {e}")),
            }
        } else {
            self.remember(profile, gmode);
            self.gmode_held = true;
            self.off_check = None;
            if self.failsafe {
                activity::push("G-Mode starts once the failsafe clears");
            }
        }
    }

    /// Read G-Mode, noticing changes that weren't ours. `profile` is the preset before this tick.
    fn watch_gmode(&mut self, dev: &mut dyn ThermalBackend, profile: Option<u8>) {
        if self.off_check.as_ref().is_some_and(|c| self.now >= c.until) {
            self.off_check = None;
        }
        // Not while we hold Custom: there G-Mode is turned off once, never fought every second
        let look = if self.off_check.is_some() { self.settled() } else { !self.in_control() };
        if self.gmode.is_none() || !look {
            return;
        }
        let Ok(v) = dev.game_shift(GS_STATUS) else { return };
        if self.gmode != Some(v) && self.hold == Hold::None && self.off_check.is_none() {
            self.gmode_change = Some(GmodeChange { at: self.now, gmode: self.gmode, profile });
        }
        self.gmode = Some(v);
        let Some(keep) = self.off_check.as_ref().map(|c| c.profile) else { return };
        // While we still hold G-Mode, releasing it is what turns it off
        if v == 1 && self.hold != Hold::GMode && self.set_gmode(dev, false).is_ok() {
            activity::push("G-Mode came back on by itself after its shortcut, turned it off");
            if let (Hold::None, Some(p)) = (self.hold, keep) {
                self.put_profile(dev, p);
            }
        }
    }

    fn take_control(&mut self, dev: &mut dyn ThermalBackend) {
        self.remember(self.profile, self.gmode);
        if self.hold != Hold::Custom {
            self.hold = Hold::Custom;
            activity::push(format!(
                "Taking control of the fans (saved profile: {})",
                profile_name(self.saved_profile.unwrap_or(0))
            ));
        }
        if self.gmode == Some(1) && self.set_gmode(dev, false).is_ok() {
            activity::push("Turned G-Mode off (it pins the fans at full speed)");
        }
        if self.profile != Some(PROFILE_CUSTOM) && dev.control(OP_ACTIVATE_PROFILE, PROFILE_CUSTOM, 0).is_ok() {
            self.profile = Some(PROFILE_CUSTOM);
            activity::push("Switched to the Custom thermal profile");
        }
    }

    /// Hold G-Mode on the user's own preset. If the firmware won't have it, give up.
    fn hold_gmode(&mut self, dev: &mut dyn ThermalBackend) {
        if self.hold != Hold::GMode {
            self.drop_boosts(dev);
            if let (Hold::Custom, Some(p)) = (self.hold, self.saved_profile) {
                self.put_profile(dev, p);
            }
            self.hold = Hold::GMode;
            self.gmode_lost = None;
            self.write_journal(self.saved_profile.unwrap_or(PROFILE_CUSTOM));
            match self.set_gmode(dev, true) {
                Ok(()) => activity::push("G-Mode on, until its shortcut is pressed again"),
                Err(_) => self.gmode_lost = Some(self.now),
            }
        } else if self.gmode == Some(1) {
            self.gmode_lost = None;
        } else {
            // By the clock: ticks also run on every change in the UI
            let since = *self.gmode_lost.get_or_insert(self.now);
            if self.now.saturating_duration_since(since) >= GMODE_PATIENCE {
                self.gmode_held = false;
                activity::push("G-Mode doesn't stay on, going back to the earlier settings");
            } else if self.settled() {
                let _ = self.set_gmode(dev, true);
            }
        }
    }

    fn drop_boosts(&mut self, dev: &mut dyn ThermalBackend) {
        for f in &mut self.fans {
            drop_boost(dev, f);
        }
    }

    fn put_profile(&mut self, dev: &mut dyn ThermalBackend, p: u8) {
        if p != PROFILE_CUSTOM || self.profile != Some(p) {
            let _ = dev.control(OP_ACTIVATE_PROFILE, p, 0);
        }
        self.profile = Some(p);
    }

    /// Hand the fans back to the BIOS: boost 0, original profile and G-Mode. If G-Mode can't be
    /// turned off, everything stays noted and the next tick tries again.
    pub fn release(&mut self, dev: &mut dyn ThermalBackend) {
        self.drop_boosts(dev);
        if let Some(p) = self.saved_profile {
            let on = self.saved_gmode == Some(1);
            let was_held = self.hold == Hold::GMode;
            // G-Mode first: leaving it may change the preset
            if !on && (was_held || self.gmode == Some(1)) {
                if let Err(e) = self.set_gmode(dev, false) {
                    if !std::mem::replace(&mut self.gmode_stuck, true) {
                        activity::push(format!("Couldn't turn G-Mode off, trying again: {e}"));
                    }
                    return;
                }
                if was_held {
                    activity::push("G-Mode off");
                }
            }
            self.put_profile(dev, p);
            if on && self.gmode != Some(1) {
                self.off_check = None;
                if let Err(e) = self.set_gmode(dev, true) {
                    activity::push(format!("Couldn't turn G-Mode back on: {e}"));
                }
            }
            self.saved_profile = None;
            self.saved_gmode = None;
            self.gmode_stuck = false;
            if std::mem::take(&mut self.journaled) {
                self.journal.remove();
            }
            activity::push(format!("Gave the fans back to the BIOS ({})", profile_name(p)));
        }
        self.hold = Hold::None;
    }

    /// Quit or update: leave the machine as it was before Alien Panel.
    pub fn shutdown(&mut self, dev: &mut dyn ThermalBackend) {
        self.gmode_held = false;
        if !self.gmode_at_launch {
            self.saved_gmode = self.saved_gmode.map(|_| 0);
        }
        // There is no next tick. If G-Mode stays stuck, its journal is left for the next launch
        for _ in 0..3 {
            self.release(dev);
            if !self.holding() {
                break;
            }
        }
        if self.gmode_at_launch && self.gmode_turned_off {
            let _ = self.set_gmode(dev, true);
        }
    }

    pub fn set_profile(&mut self, dev: &mut dyn ThermalBackend, id: u8, settings: &HashMap<u8, FanSetting>) -> Result<()> {
        if self.gmode_held {
            bail!("Turn G-Mode off with its shortcut first");
        }
        if self.manual(settings) {
            bail!("Set every fan to BIOS first: manual control keeps the Custom profile locked");
        }
        dev.control(OP_ACTIVATE_PROFILE, id, 0)?;
        self.profile = Some(id);
        self.note_profile(id);
        activity::push(format!("Thermal profile set to {}", profile_name(id)));
        Ok(())
    }

    /// Switch to a preset for a game. Refused while we hold Custom or G-Mode.
    pub fn activate(&mut self, dev: &mut dyn ThermalBackend, id: u8) -> Result<()> {
        if self.holding() {
            bail!("manual fan control or G-Mode holds the preset");
        }
        if self.profile != Some(id) {
            dev.control(OP_ACTIVATE_PROFILE, id, 0)?;
            self.profile = Some(id);
        }
        self.note_profile(id);
        Ok(())
    }

    /// Put a preset back after a game. If we hold Custom or G-Mode right now, it becomes the preset
    /// handed back when the fans return to the BIOS.
    pub fn restore_profile(&mut self, dev: &mut dyn ThermalBackend, id: u8) {
        if self.saved_profile.is_none() && self.profile != Some(id) && dev.control(OP_ACTIVATE_PROFILE, id, 0).is_ok() {
            self.profile = Some(id);
        }
        self.note_profile(id);
    }

    /// Once a second, and after a change that should show at once.
    pub fn tick(&mut self, dev: &mut dyn ThermalBackend, settings: &HashMap<u8, FanSetting>) {
        self.tick_at(dev, settings, Instant::now());
    }

    fn tick_at(&mut self, dev: &mut dyn ThermalBackend, settings: &HashMap<u8, FanSetting>, now: Instant) {
        self.now = now;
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
        let before = self.profile;
        if let Ok(p) = dev.info(OP_CUR_PROFILE, 0) {
            self.profile = Some((p & 0xFF) as u8);
        }
        self.watch_gmode(dev, before);

        if self.gmode_held && !self.failsafe {
            self.hold_gmode(dev); // may give up
        }
        if self.manual(settings) {
            if self.in_control() && self.profile != Some(PROFILE_CUSTOM) {
                activity::push("Something changed the thermal profile, forcing Custom back");
            }
            self.take_control(dev);
        } else if !self.gmode_held {
            self.release(dev);
        }

        let temps: HashMap<u8, u32> = self.sensors.iter().map(|s| (s.id, s.celsius)).collect();
        let failsafe = self.failsafe;
        for i in 0..self.fans.len() {
            let id = self.fans[i].id;
            let default = FanSetting::default();
            let setting = settings.get(&id).filter(|_| !self.gmode_held).unwrap_or(&default);
            let sensor = setting.sensor.or_else(|| self.default_sensor_for(id));
            control_fan(dev, &mut self.fans[i], setting, sensor.and_then(|s| temps.get(&s).copied()), failsafe);
        }
    }
}

/// Put back what a crashed session left. Fails if G-Mode can't be read or switched.
fn restore(dev: &mut dyn ThermalBackend, inv: &Inventory, b: Before) -> Result<()> {
    for &id in &inv.fans {
        let _ = dev.control(OP_SET_BOOST, id, 0);
    }
    let gmode = dev.game_shift(GS_STATUS).and_then(|v| if v != b.gmode as u32 { dev.game_shift(GS_TOGGLE) } else { Ok(v) });
    if dev.info(OP_CUR_PROFILE, 0).ok().map(|p| (p & 0xFF) as u8) != Some(b.profile) {
        dev.control(OP_ACTIVATE_PROFILE, b.profile, 0)?;
    }
    gmode.map(|_| ())
}

/// Take our boost off a fan the BIOS runs again. Tried again later if it fails.
fn drop_boost(dev: &mut dyn ThermalBackend, f: &mut FanState) {
    if f.written.is_some_and(|w| w == 0) || f.written.is_some() && dev.control(OP_SET_BOOST, f.id, 0).is_ok() {
        f.written = None;
    }
}

fn control_fan(dev: &mut dyn ThermalBackend, f: &mut FanState, s: &FanSetting, temp: Option<u32>, failsafe: bool) {
    if let Ok(r) = dev.info(OP_RPM, f.id) {
        f.rpm = r;
    }
    let mode = if failsafe { FanMode::Fixed } else { s.mode };
    if mode == FanMode::Bios {
        drop_boost(dev, f);
    }
    let actual = dev.info(OP_GET_BOOST, f.id).ok().map(|b| b as u8).or(f.written);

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

    /// The simulator with a temperature we pick, and firmware that misbehaves.
    struct Rig {
        sim: SimBackend,
        temp: Option<u32>,
        no_gmode: bool,
        /// Accepts the G-Mode toggle but ignores it
        deaf: bool,
        /// Can't say whether G-Mode is on
        mute: bool,
    }

    impl ThermalBackend for Rig {
        fn call(&mut self, method: &str, arg: u32) -> Result<u32> {
            if method == GAME_SHIFT_STATUS && self.no_gmode {
                return Ok(0xFFFF_FFFF);
            }
            if method == GAME_SHIFT_STATUS && self.mute && arg == GS_STATUS as u32 {
                return Ok(0xFFFF_FFFF);
            }
            if method == GAME_SHIFT_STATUS && self.deaf && arg == GS_TOGGLE as u32 {
                return Ok(0);
            }
            match self.temp {
                Some(t) if method == THERMAL_INFORMATION && arg & 0xFF == OP_TEMP as u32 => Ok(t),
                _ => self.sim.call(method, arg),
            }
        }
    }

    fn rig() -> (Rig, Controller) {
        let mut dev = Rig { sim: SimBackend::new(), temp: Some(60), no_gmode: false, deaf: false, mute: false };
        let inv = discover(&mut dev).unwrap();
        let c = Controller::new(&mut dev, &inv);
        (dev, c)
    }

    /// (G-Mode, preset, CPU fan boost) as the machine reports them.
    fn machine(dev: &mut Rig) -> (u32, u8, u32) {
        (dev.game_shift(GS_STATUS).unwrap(), dev.info(OP_CUR_PROFILE, 0).unwrap() as u8, dev.info(OP_GET_BOOST, 0x32).unwrap())
    }

    #[test]
    fn gmode_wins_over_manual_fans_until_pressed_again() {
        let (mut dev, mut c) = rig();
        let s = HashMap::from([(0x32, fixed(80))]);
        c.tick(&mut dev, &s);
        assert_eq!(machine(&mut dev).1, PROFILE_CUSTOM);
        c.press_gmode(&mut dev);
        for _ in 0..3 {
            c.tick(&mut dev, &s);
            assert_eq!(machine(&mut dev), (1, 0xA0, 0));
            assert!(!c.in_control() && c.fans[0].status == FanStatus::Bios);
        }
        c.press_gmode(&mut dev);
        c.tick(&mut dev, &s);
        let (g, p, boost) = machine(&mut dev);
        assert_eq!((g, p), (0, PROFILE_CUSTOM));
        assert!(boost > 0 && c.in_control());
        c.shutdown(&mut dev);
        assert_eq!(machine(&mut dev), (0, 0xA0, 0));
    }

    #[test]
    fn gmode_puts_the_preset_back() {
        let (mut dev, mut c) = rig();
        let none = HashMap::new();
        c.set_profile(&mut dev, 0xA3, &none).unwrap();
        c.press_gmode(&mut dev);
        c.tick(&mut dev, &none);
        dev.control(OP_ACTIVATE_PROFILE, 0xAB, 0).unwrap(); // firmware that shows G-Mode as a preset
        c.tick(&mut dev, &none);
        assert!(c.set_profile(&mut dev, 0xA1, &none).is_err());
        c.press_gmode(&mut dev);
        c.tick(&mut dev, &none);
        assert_eq!(machine(&mut dev), (0, 0xA3, 0));
    }

    #[test]
    fn a_game_closing_under_gmode_hands_back_the_earlier_preset() {
        let (mut dev, mut c) = rig();
        let none = HashMap::new();
        c.activate(&mut dev, 0xA1).unwrap(); // the game's preset
        c.press_gmode(&mut dev);
        c.tick(&mut dev, &none);
        assert!(c.activate(&mut dev, 0xA4).is_err(), "another game's preset waits");
        c.restore_profile(&mut dev, 0xA0);
        assert_eq!(machine(&mut dev).0, 1);
        c.press_gmode(&mut dev);
        c.tick(&mut dev, &none);
        assert_eq!(machine(&mut dev), (0, 0xA0, 0));
    }

    #[test]
    fn failsafe_beats_gmode_and_gmode_comes_back() {
        let (mut dev, mut c) = rig();
        let none = HashMap::new();
        c.press_gmode(&mut dev);
        c.tick(&mut dev, &none);
        dev.temp = Some(FAILSAFE_ON);
        c.tick(&mut dev, &none);
        assert!(c.failsafe);
        assert_eq!(machine(&mut dev), (0, PROFILE_CUSTOM, 255));
        dev.temp = Some(FAILSAFE_OFF);
        c.tick(&mut dev, &none);
        assert_eq!(machine(&mut dev), (1, 0xA0, 0));
        c.shutdown(&mut dev);
        assert_eq!(machine(&mut dev), (0, 0xA0, 0));
    }

    #[test]
    fn quitting_restores_the_original_gmode() {
        for presses in 0..4 {
            for manual in [false, true] {
                for on in [false, true] {
                    let (mut dev, _) = rig();
                    if on {
                        dev.game_shift(GS_TOGGLE).unwrap();
                    }
                    let inv = discover(&mut dev).unwrap();
                    let mut c = Controller::new(&mut dev, &inv);
                    let s = if manual { HashMap::from([(0x32, fixed(80))]) } else { HashMap::new() };
                    c.tick(&mut dev, &s);
                    for _ in 0..presses {
                        c.press_gmode(&mut dev);
                        c.tick(&mut dev, &s);
                    }
                    c.shutdown(&mut dev);
                    assert_eq!(machine(&mut dev), (on as u32, 0xA0, 0), "presses {presses} manual {manual} on {on}");
                }
            }
        }
    }

    #[test]
    fn a_key_the_bios_also_handles_is_not_toggled_twice() {
        let (mut dev, mut c) = rig();
        let none = HashMap::new();
        c.tick(&mut dev, &none);
        for want in [1, 0, 1] {
            dev.game_shift(GS_TOGGLE).unwrap(); // the BIOS reacts to the same key
            c.press_gmode(&mut dev);
            c.tick(&mut dev, &none);
            assert_eq!(machine(&mut dev).0, want);
        }
    }

    #[test]
    fn gmode_turned_off_by_something_else_comes_back() {
        let ((mut dev, mut c), t) = (rig(), Instant::now());
        c.press_gmode_at(&mut dev, t);
        c.tick_at(&mut dev, &HashMap::new(), t);
        for s in [60, 120] {
            dev.game_shift(GS_TOGGLE).unwrap();
            c.tick_at(&mut dev, &HashMap::new(), t + Duration::from_secs(s));
            assert_eq!(machine(&mut dev).0, 1);
            c.tick_at(&mut dev, &HashMap::new(), t + Duration::from_secs(s + 1));
        }
    }

    #[test]
    fn firmware_that_ignores_gmode_gives_the_fans_back() {
        let ((mut dev, mut c), t) = (rig(), Instant::now());
        dev.deaf = true;
        let s = HashMap::from([(0x32, fixed(80))]);
        c.press_gmode_at(&mut dev, t);
        for _ in 0..20 {
            c.tick_at(&mut dev, &s, t); // a slider being dragged: not a second has passed
        }
        assert!(c.gmode_held, "only time counts, not ticks");
        for k in 1..=6 {
            c.tick_at(&mut dev, &s, t + Duration::from_secs(k));
        }
        assert!(!c.gmode_held && c.in_control());
        assert_eq!(machine(&mut dev).1, PROFILE_CUSTOM);
    }

    const S: Duration = Duration::from_secs(1);

    fn toggle(dev: &mut Rig) {
        dev.game_shift(GS_TOGGLE).unwrap();
    }

    #[test]
    fn quitting_never_turns_on_a_gmode_that_was_off_at_launch() {
        let ((mut dev, mut c), t) = (rig(), Instant::now());
        let none = HashMap::new();
        toggle(&mut dev); // the laptop's own key
        c.tick_at(&mut dev, &none, t);
        c.press_gmode_at(&mut dev, t + 10 * S);
        c.tick_at(&mut dev, &none, t + 10 * S);
        assert_eq!(machine(&mut dev).0, 0);
        c.shutdown(&mut dev);
        assert_eq!(machine(&mut dev), (0, 0xA0, 0));

        // the same with manual fans, which turned it off
        let ((mut dev, mut c), t) = (rig(), Instant::now());
        toggle(&mut dev);
        c.tick_at(&mut dev, &none, t);
        c.tick_at(&mut dev, &HashMap::from([(0x32, fixed(80))]), t + 10 * S);
        c.shutdown(&mut dev);
        assert_eq!(machine(&mut dev), (0, 0xA0, 0));
    }

    #[test]
    fn a_bios_toggle_seen_before_our_press_is_the_same_press() {
        let ((mut dev, mut c), t) = (rig(), Instant::now());
        let none = HashMap::new();
        c.tick_at(&mut dev, &none, t);
        // on: the BIOS is first and a tick sees it, preset included
        toggle(&mut dev);
        dev.control(OP_ACTIVATE_PROFILE, PROFILE_GMODE, 0).unwrap();
        c.tick_at(&mut dev, &none, t + S);
        c.press_gmode_at(&mut dev, t + S + S / 2);
        c.tick_at(&mut dev, &none, t + S + S / 2);
        assert!(c.gmode_held);
        assert_eq!(machine(&mut dev).0, 1);
        // off, the same way round
        toggle(&mut dev);
        c.tick_at(&mut dev, &none, t + 10 * S);
        c.press_gmode_at(&mut dev, t + 10 * S + S / 2);
        c.tick_at(&mut dev, &none, t + 10 * S + S / 2);
        assert_eq!(machine(&mut dev), (0, 0xA0, 0));
        // a G-Mode that has been on for a while is turned off by a press
        toggle(&mut dev);
        c.tick_at(&mut dev, &none, t + 20 * S);
        c.press_gmode_at(&mut dev, t + 30 * S);
        c.tick_at(&mut dev, &none, t + 30 * S);
        assert!(!c.gmode_held);
        assert_eq!(machine(&mut dev).0, 0);
    }

    #[test]
    fn a_bios_toggle_after_our_off_press_is_undone() {
        for fans in [HashMap::new(), HashMap::from([(0x32, fixed(80))])] {
            let ((mut dev, mut c), t) = (rig(), Instant::now());
            c.press_gmode_at(&mut dev, t);
            c.tick_at(&mut dev, &fans, t);
            c.tick_at(&mut dev, &fans, t + 10 * S);
            c.press_gmode_at(&mut dev, t + 20 * S);
            c.tick_at(&mut dev, &fans, t + 20 * S);
            let off = machine(&mut dev);
            toggle(&mut dev);
            dev.control(OP_ACTIVATE_PROFILE, PROFILE_GMODE, 0).unwrap();
            c.tick_at(&mut dev, &fans, t + 20 * S + S / 10); // too soon to judge
            c.tick_at(&mut dev, &fans, t + 21 * S);
            c.tick_at(&mut dev, &fans, t + 22 * S);
            assert_eq!((machine(&mut dev).0, machine(&mut dev).1), (0, off.1));
            // long after, it is someone else's doing and stays
            if fans.is_empty() {
                toggle(&mut dev);
                c.tick_at(&mut dev, &fans, t + 40 * S);
                c.tick_at(&mut dev, &fans, t + 41 * S);
                assert_eq!(machine(&mut dev).0, 1);
            }
        }
    }

    #[test]
    fn a_bios_toggle_after_our_on_press_is_undone() {
        let ((mut dev, mut c), t) = (rig(), Instant::now());
        c.press_gmode_at(&mut dev, t);
        c.tick_at(&mut dev, &HashMap::new(), t);
        toggle(&mut dev);
        c.tick_at(&mut dev, &HashMap::new(), t + S);
        c.tick_at(&mut dev, &HashMap::new(), t + 2 * S);
        assert!(c.gmode_held);
        assert_eq!(machine(&mut dev).0, 1);
    }

    #[test]
    fn gmode_is_never_toggled_without_knowing_its_state() {
        let ((mut dev, mut c), t) = (rig(), Instant::now());
        let none = HashMap::new();
        c.press_gmode_at(&mut dev, t);
        c.tick_at(&mut dev, &none, t);
        dev.mute = true;
        c.press_gmode_at(&mut dev, t + 10 * S);
        c.tick_at(&mut dev, &none, t + 10 * S);
        assert_eq!(dev.sim.call(GAME_SHIFT_STATUS, GS_STATUS as u32).unwrap(), 1, "left alone for now");
        dev.mute = false;
        c.tick_at(&mut dev, &none, t + 11 * S);
        assert_eq!(machine(&mut dev), (0, 0xA0, 0), "tried again once the state is known");
        assert!(!c.holding());

        dev.mute = true;
        c.press_gmode_at(&mut dev, t + 20 * S);
        for k in 20..30 {
            c.tick_at(&mut dev, &none, t + k * S);
        }
        assert!(!c.gmode_held);
        assert_eq!(dev.sim.call(GAME_SHIFT_STATUS, GS_STATUS as u32).unwrap(), 0);
    }

    #[derive(Clone, Default)]
    struct MemJournal(std::rc::Rc<std::cell::RefCell<Option<Before>>>);

    impl Journal for MemJournal {
        fn read(&self) -> Option<Before> {
            *self.0.borrow()
        }
        fn write(&mut self, b: Before) -> std::io::Result<()> {
            *self.0.borrow_mut() = Some(b);
            Ok(())
        }
        fn remove(&mut self) {
            *self.0.borrow_mut() = None;
        }
    }

    #[test]
    fn a_crash_under_gmode_is_put_right_at_the_next_launch() {
        let (mut dev, _) = rig();
        let inv = discover(&mut dev).unwrap();
        let j = MemJournal::default();
        let none = HashMap::new();
        let mut c = Controller::with_journal(&mut dev, &inv, Box::new(j.clone()));
        c.activate(&mut dev, 0xA1).unwrap(); // a game's preset
        c.press_gmode(&mut dev);
        c.tick(&mut dev, &none);
        assert_eq!(j.read(), Some(Before { profile: 0xA1, gmode: false }));
        c.restore_profile(&mut dev, 0xA3); // the game closes
        assert_eq!(j.read().unwrap().profile, 0xA3);
        dev.control(OP_SET_BOOST, 0x32, 255).unwrap();
        drop(c); // crash

        let mut c = Controller::with_journal(&mut dev, &inv, Box::new(j.clone()));
        assert_eq!(machine(&mut dev), (0, 0xA3, 0));
        assert_eq!((c.gmode, c.profile, j.read()), (Some(0), Some(0xA3), None));
        c.press_gmode(&mut dev);
        c.tick(&mut dev, &none);
        c.press_gmode(&mut dev);
        c.tick(&mut dev, &none);
        assert_eq!(j.read(), None, "gone once released");
        c.press_gmode(&mut dev);
        c.tick(&mut dev, &none);
        c.shutdown(&mut dev);
        assert_eq!((machine(&mut dev), j.read()), ((0, 0xA3, 0), None));
    }

    #[test]
    fn the_journal_waits_for_firmware_that_does_not_answer() {
        let (mut dev, _) = rig();
        let inv = discover(&mut dev).unwrap();
        let mut j = MemJournal::default();
        j.write(Before { profile: 0xA3, gmode: false }).unwrap();
        toggle(&mut dev);
        dev.mute = true;
        Controller::with_journal(&mut dev, &inv, Box::new(j.clone()));
        assert!(j.read().is_some());
        dev.mute = false;
        Controller::with_journal(&mut dev, &inv, Box::new(j.clone()));
        assert_eq!((machine(&mut dev), j.read()), ((0, 0xA3, 0), None));
    }

    #[test]
    fn a_fan_back_on_bios_loses_its_boost() {
        // one of two manual fans goes back to BIOS
        let (mut dev, mut c) = rig();
        c.tick(&mut dev, &HashMap::from([(0x32, fixed(100)), (0x33, fixed(100))]));
        assert_eq!(machine(&mut dev).2, 255);
        let one = HashMap::from([(0x33, fixed(100))]);
        c.tick(&mut dev, &one);
        assert_eq!((machine(&mut dev).2, c.fans[0].boost), (0, 0));
        assert_eq!(dev.info(OP_GET_BOOST, 0x33).unwrap(), 255);
        // the failsafe pushes every fan, then clears
        dev.temp = Some(FAILSAFE_ON);
        c.tick(&mut dev, &one);
        assert_eq!(machine(&mut dev).2, 255);
        dev.temp = Some(FAILSAFE_OFF);
        c.tick(&mut dev, &one);
        assert_eq!(machine(&mut dev).2, 0);
    }

    #[test]
    fn no_gmode_means_nothing_happens() {
        let mut dev = Rig { sim: SimBackend::new(), temp: Some(60), no_gmode: true, deaf: false, mute: false };
        let inv = discover(&mut dev).unwrap();
        let mut c = Controller::new(&mut dev, &inv);
        c.press_gmode(&mut dev);
        c.tick(&mut dev, &HashMap::new());
        assert!(!c.gmode_held && !c.holding());
        assert_eq!(dev.info(OP_CUR_PROFILE, 0).unwrap(), 0xA0);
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
