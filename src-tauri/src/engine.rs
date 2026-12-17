//! The engine thread owns all hardware (COM/WMI must stay on one thread). The UI talks to it
//! through commands; it publishes a snapshot every second.

mod shortcuts;

use self::shortcuts::Recording;
use crate::activity;
use crate::games::{self, Game};
use crate::lighting::{setup::{self, SetupLight}, DeviceView, Lighting};
use crate::settings::{fan_map, FanSetting, GameProfile, LightMeta, LightingSetting, ManualGame, Settings, Store, ALL_GAMES, Boost};
use crate::shortcuts::{dressed, Chord, Theme};
use crate::system::{autostart, killswitch::KillSwitch, turbo::Turbo};
use crate::thermal::controller::{Controller, FanState, SensorState};
use crate::thermal::journal::{FileJournal, Journal, NoJournal};
use crate::thermal::{self, discover, profile_name, sim::SimBackend, ThermalBackend};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

pub enum Cmd {
    SetFan(u8, FanSetting),
    SetThermalProfile(u8),
    RestoreBios,
    SetKillSwitch(bool),
    SetTurboOff(bool),
    SetLighting(LightingSetting),
    SetLightMeta(String, LightMeta),
    AddLight(String, u8),
    Identify(String, u8),
    SaveLightSetup(String, Vec<SetupLight>),
    SetGameProfile(String, GameProfile),
    AddGame(String),
    HideGame(String, bool),
    Rescan,
    SetAppOptions { close_to_tray: bool, start_with_windows: bool },
    FollowBatterySaver(bool),
    /// From the key listener, once per press.
    KeyPressed(Chord),
    /// Start (true) or cancel (false) recording a new brightness key.
    RecordKey(bool),
    SetBrightnessKey(u16),
    /// Start recording the keys for this action, or cancel (None).
    RecordShortcut(Option<String>),
    ClearShortcut(String),
    /// The window lost the focus or went to the tray.
    LeaveWindow,
    SaveTheme(String),
    DeleteTheme(String),
    ApplyTheme(String),
    Shutdown,
}

#[derive(Serialize, Clone)]
pub struct ProfileInfo {
    pub id: u8,
    pub name: String,
}

#[derive(Serialize, Clone, Default)]
pub struct KillView {
    pub active: bool,
    pub kills: u32,
    pub agents: Vec<String>,
    pub services: Vec<String>,
}

#[derive(Serialize, Clone, Default)]
pub struct TurboView {
    pub off: bool,
    /// "normal", "off" or "aggressive": what is held right now
    pub mode: Boost,
    pub original: Option<String>,
}

/// What the running game's profiles (All games, then its own) change right now.
#[derive(Serialize, Clone, Default, Debug, PartialEq)]
pub struct Overrides {
    pub preset: Option<u8>,
    pub fans: bool,
    pub lighting: bool,
    pub turbo: bool,
    /// Windows battery saver is on and decides preset, Turbo and lighting limits
    pub saver: bool,
}

/// Effective settings: Desktop, then the All games profile, then the running game's own.
pub struct Active {
    pub fans: HashMap<u8, FanSetting>,
    pub light: LightingSetting,
    pub boost: Boost,
    pub who: String,
    pub over: Overrides,
}

/// Whose lighting is on show: the running game's own, else the All games one, else None for
/// Desktop (same order as `layer`).
fn shown_key(s: &Settings, running: Option<&str>) -> Option<String> {
    running
        .and_then(|id| [id, ALL_GAMES].into_iter().find(|k| s.games.get(*k).is_some_and(|g| g.enabled && g.lighting.is_some())))
        .map(str::to_string)
}

/// The lighting setting on show right now, which the brightness key changes.
pub fn shown_lighting<'a>(s: &'a mut Settings, running: Option<&str>) -> &'a mut LightingSetting {
    let key = shown_key(s, running);
    match key.and_then(|k| s.games.get_mut(&k)).and_then(|g| g.lighting.as_mut()) {
        Some(l) => l,
        None => &mut s.desktop.lighting,
    }
}

/// The lighting with its effect stopped: what the lights should show once Alien Panel
/// stops animating them (quit, update).
pub fn at_rest(l: &LightingSetting) -> LightingSetting {
    let mut r = l.clone();
    r.effect.kind = crate::settings::EffectKind::Static;
    r
}

/// About 30 frames a second for lighting effects.
const FRAME: Duration = Duration::from_millis(33);

/// How long Settings > Change waits for a key before giving up.
pub const RECORD_WINDOW: Duration = Duration::from_secs(15);

pub fn recording_live(started: Option<Instant>, now: Instant) -> bool {
    started.is_some_and(|t| now.saturating_duration_since(t) < RECORD_WINDOW)
}

/// How long after launch the user's preset is defended against AWCC's last actions.
const START_WINDOW: Duration = Duration::from_secs(10);

/// Brightest the lights get on battery saver.
const SAVER_BRIGHTNESS: u8 = 50;

/// Battery saver wins over Desktop and games: Turbo off, the Quiet preset, no effects and
/// dimmer lights. Fans set by hand stay as they are. Nothing is saved, so it all comes back.
pub fn save_power(mut a: Active, desktop: &crate::settings::Profile, quiet: Option<u8>) -> Active {
    if a.over.preset.is_some() {
        a.fans = fan_map(&desktop.fans); // the game's preset had handed them to the BIOS
    }
    a.over.preset = quiet;
    a.over.turbo = false;
    a.over.saver = true;
    a.boost = Boost::Off;
    a.light = at_rest(&a.light);
    a.light.brightness = a.light.brightness.min(SAVER_BRIGHTNESS);
    a
}

pub fn layer(settings: &Settings, running: Option<&str>) -> Active {
    let d = &settings.desktop;
    let mut a = Active {
        fans: fan_map(&d.fans),
        light: d.lighting.clone(),
        boost: if d.turbo_off { Boost::Off } else { Boost::Normal },
        who: "desktop".into(),
        over: Overrides::default(),
    };
    let Some(id) = running else { return a };
    for key in [ALL_GAMES, id] {
        let Some(g) = settings.games.get(key).filter(|g| g.enabled) else { continue };
        if let Some(f) = &g.fans {
            a.fans = fan_map(f);
            a.over.fans = true;
            a.over.preset = None;
        } else if let Some(p) = g.thermal {
            // A preset means the BIOS runs the fans on that preset, as in AWCC.
            a.fans = HashMap::new();
            a.over.fans = false;
            a.over.preset = Some(p);
        }
        if let Some(l) = &g.lighting {
            a.light = l.clone();
            a.over.lighting = true;
        }
        if let Some(t) = g.turbo {
            a.boost = t;
            a.over.turbo = true;
        }
        a.who = id.to_string();
    }
    a
}

#[derive(Serialize, Clone, Default)]
pub struct Snapshot {
    pub simulated: bool,
    pub elevated: bool,
    pub model: String,
    pub thermal_error: Option<String>,
    pub fans: Vec<FanState>,
    pub sensors: Vec<SensorState>,
    pub thermal_profiles: Vec<ProfileInfo>,
    pub thermal_profile: Option<u8>,
    pub gmode: Option<u32>,
    /// G-Mode is on from its shortcut and holds the fans
    pub gmode_held: bool,
    pub failsafe: bool,
    pub in_control: bool,
    pub kill: KillView,
    pub turbo: TurboView,
    pub lighting: Vec<DeviceView>,
    pub settings: Settings,
    pub games: Vec<Game>,
    pub running_game: Option<String>,
    /// "desktop" or the id of the game whose profile is applied
    pub active_profile: String,
    pub overrides: Overrides,
    pub recording_key: bool,
    /// Action whose keys are being recorded
    pub recording_shortcut: Option<String>,
    /// Action -> its keys, one name per keycap
    pub shortcut_keys: BTreeMap<String, Vec<String>>,
    /// Theme shown over the running game's own lighting
    pub theme_over: Option<String>,
    pub brightness_key_name: String,
    pub activity: Vec<(u64, String)>,
}

pub type Reply = Sender<Result<(), String>>;

#[derive(Clone)]
pub struct EngineHandle {
    tx: Sender<(Cmd, Reply)>,
    pub snapshot: Arc<Mutex<Snapshot>>,
}

impl EngineHandle {
    pub fn send(&self, cmd: Cmd) -> Result<(), String> {
        let (rtx, rrx) = channel();
        self.tx.send((cmd, rtx)).map_err(|_| "engine stopped".to_string())?;
        rrx.recv_timeout(Duration::from_secs(20)).map_err(|_| "engine did not answer".to_string())?
    }

    /// Send without waiting for the answer (key presses must not stall the listener).
    pub fn post(&self, cmd: Cmd) {
        let (rtx, _) = channel();
        let _ = self.tx.send((cmd, rtx));
    }
}

pub fn model_name() -> String {
    winreg::RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE)
        .open_subkey(r"HARDWARE\DESCRIPTION\System\BIOS")
        .and_then(|k| k.get_value::<String, _>("SystemProductName"))
        .unwrap_or_else(|_| "Unknown PC".into())
}

#[link(name = "shell32")]
extern "system" {
    fn IsUserAnAdmin() -> i32;
}

pub fn spawn(on_tick: impl Fn(&Snapshot) + Send + 'static) -> EngineHandle {
    let (tx, rx) = channel();
    let snapshot = Arc::new(Mutex::new(Snapshot::default()));
    let snap = snapshot.clone();
    std::thread::Builder::new()
        .name("alien-panel-engine".into())
        .spawn(move || Engine::new().run(rx, snap, on_tick))
        .expect("engine thread");
    EngineHandle { tx, snapshot }
}

struct Thermal {
    dev: Box<dyn ThermalBackend>,
    ctl: Controller,
}

struct Engine {
    simulated: bool,
    elevated: bool,
    model: String,
    store: Store,
    settings: Settings,
    thermal: Option<Thermal>,
    thermal_error: Option<String>,
    lighting: Lighting,
    kill: KillSwitch,
    turbo: Turbo,
    sys: System,
    games: Vec<Game>,
    running_game: Option<String>,
    /// Preset that was active before a game switched it; put back when the game closes.
    preset_saved: Option<u8>,
    /// (game, preset) already applied, so a manual change during the game is left alone.
    preset_applied: Option<(String, u8)>,
    /// Settings is waiting for a key.
    recording: Option<Recording>,
    /// Theme picked while a game shows its own lighting; gone when the game closes.
    theme_over: Option<Theme>,
    /// Last theme picked, where "next theme" goes on from.
    theme_last: Option<String>,
    /// Battery saver is on and followed.
    saver: bool,
    /// Until then, put the user's preset back if something changes it: AWCC is being stopped.
    own_preset_until: Option<Instant>,
    /// Clock for lighting effects.
    started: Instant,
}

impl Engine {
    fn new() -> Self {
        let elevated = unsafe { IsUserAnAdmin() } != 0;
        let force_sim = std::env::var_os("ALIEN_PANEL_SIMULATE").is_some();
        let model = model_name();
        // Real interface first; it has to answer a discovery call, not just connect.
        let real = if force_sim {
            Err(anyhow::anyhow!("simulator forced"))
        } else {
            thermal::wmi::AwccWmi::connect().and_then(|mut dev| {
                let inv = discover(&mut dev)?;
                Ok((Box::new(dev) as Box<dyn ThermalBackend>, inv))
            })
        };
        // Development builds run unelevated: fall back to the simulator there.
        let simulated = force_sim || (real.is_err() && cfg!(debug_assertions));
        let mut thermal_error = None;
        let found = match real {
            Ok(x) => Some(x),
            Err(_) if simulated => {
                let mut dev: Box<dyn ThermalBackend> = Box::new(SimBackend::new());
                discover(dev.as_mut()).ok().map(|inv| (dev, inv))
            }
            Err(e) => {
                activity::push(format!("Thermal interface unusable: {e:#}"));
                thermal_error = Some(format!("{e:#}"));
                None
            }
        };
        let thermal = found.map(|(mut dev, inv)| {
            activity::push(format!(
                "{}: {} fans, {} sensors, {} thermal profiles",
                if simulated { "Simulator" } else { "Thermal interface" },
                inv.fans.len(),
                inv.sensors.len(),
                inv.profiles.len()
            ));
            let journal: Box<dyn Journal> = if simulated { Box::new(NoJournal) } else { Box::new(FileJournal) };
            let ctl = Controller::with_journal(dev.as_mut(), &inv, journal);
            Thermal { dev, ctl }
        });
        let store = Store::new(simulated);
        let mut settings = store.load();
        if settings.start_with_windows && elevated && !simulated && !cfg!(debug_assertions) {
            std::thread::spawn(autostart::repair); // asks Task Scheduler: don't hold up the fans
        }
        let profiles = thermal.as_ref().map(|t| t.ctl.profiles.clone()).unwrap_or_default();
        if crate::settings::migrate(&mut settings, &profiles) {
            store.save(&settings);
            if let Some(all) = settings.games.get(ALL_GAMES) {
                activity::push(format!(
                    "All games profile: {} and aggressive Turbo while any game runs",
                    all.thermal.map(profile_name).unwrap_or_else(|| "BIOS fans".into())
                ));
            }
        }
        let lighting = Lighting::discover(simulated, &model);
        let mut sys = System::new();
        refresh_processes(&mut sys);
        let games = games::scan(&settings.manual_games);
        activity::push(format!("Game library: {} games found", games.len()));
        Self {
            simulated,
            elevated,
            model,
            kill: KillSwitch::new(simulated),
            turbo: Turbo::new(simulated),
            store,
            settings,
            thermal,
            thermal_error,
            lighting,
            sys,
            games,
            running_game: None,
            preset_saved: None,
            preset_applied: None,
            recording: None,
            theme_over: None,
            theme_last: None,
            saver: false,
            own_preset_until: None,
            started: Instant::now(),
        }
    }

    fn active(&self) -> Active {
        let mut a = layer(&self.settings, self.running_game.as_deref());
        if let (true, Some(t)) = (a.over.lighting, &self.theme_over) {
            a.light = dressed(&a.light, &t.lighting);
        }
        if self.saver {
            let quiet = self.thermal.as_ref().and_then(|t| crate::settings::quiet_id(&t.ctl.profiles));
            a = save_power(a, &self.settings.desktop, quiet);
        }
        a
    }

    /// Notice battery saver being switched on or off, if the user wants it followed.
    fn watch_saver(&mut self, on: bool) {
        let on = on && self.settings.follow_battery_saver;
        if on != self.saver {
            self.saver = on;
            activity::push(if on { "Battery saver is on: Turbo off, Quiet preset, steady and dimmer lights" } else { "Battery saver is off: back to your settings" });
        }
    }

    /// AWCC sets its own preset whenever it runs, as it does while Alien Panel is closed or
    /// updating: start from the one the user picked, not from whatever is active.
    fn start_own_preset(&mut self) {
        let now = Instant::now();
        self.own_preset_until = Some(now + START_WINDOW);
        self.keep_own_preset(now);
    }

    fn keep_own_preset(&mut self, now: Instant) {
        if self.own_preset_until.is_none_or(|t| now >= t) {
            self.own_preset_until = None;
            return;
        }
        let set_aside = self.active().over.preset.is_some(); // a game or battery saver decides
        let (Some(p), Some(t)) = (self.settings.desktop.preset, self.thermal.as_mut()) else { return };
        if set_aside || t.ctl.holding() || t.ctl.profile == Some(p) || !t.ctl.profiles.contains(&p) {
            return;
        }
        match t.ctl.activate(t.dev.as_mut(), p) {
            Ok(()) => activity::push(format!("Thermal preset set to {}, as you left it", profile_name(p))),
            Err(e) => {
                self.own_preset_until = None;
                activity::push(format!("Couldn't set the {} preset again: {e}", profile_name(p)));
            }
        }
    }

    /// Who asks for the preset: battery saver, the running game or Desktop.
    fn preset_owner(a: &Active) -> &str {
        if a.over.saver { "Battery saver" } else { &a.who }
    }

    /// Game closed (or its profile no longer sets a preset): put the earlier preset back.
    fn restore_preset(&mut self, want: Option<u8>) {
        if want.is_some() {
            return;
        }
        self.preset_applied = None;
        if let (Some(p), Some(t)) = (self.preset_saved.take(), self.thermal.as_mut()) {
            t.ctl.restore_profile(t.dev.as_mut(), p);
            activity::push(format!("Thermal preset back to {}", profile_name(p)));
        }
    }

    /// Game started with a preset: remember the current one and switch, once per game.
    fn apply_preset(&mut self, want: Option<u8>, who: &str) {
        let (Some(p), Some(t)) = (want, self.thermal.as_mut()) else { return };
        let key = (who.to_string(), p);
        if self.preset_applied.as_ref() == Some(&key) || t.ctl.holding() {
            return; // already done, or the failsafe or G-Mode holds the preset: retry next tick
        }
        if self.preset_saved.is_none() {
            self.preset_saved = t.ctl.profile;
        }
        self.preset_applied = Some(key);
        let name = self.games.iter().find(|g| g.id == who).map(|g| g.name.clone()).unwrap_or_else(|| who.to_string());
        match t.ctl.activate(t.dev.as_mut(), p) {
            Ok(()) => activity::push(format!("{name}: thermal preset {}", profile_name(p))),
            Err(e) => activity::push(format!("{name}: couldn't switch to {}: {e}", profile_name(p))),
        }
    }

    fn run(mut self, rx: Receiver<(Cmd, Reply)>, snap: Arc<Mutex<Snapshot>>, on_tick: impl Fn(&Snapshot)) {
        if self.settings.kill_awcc {
            self.kill.enable(&mut self.sys);
        }
        self.start_own_preset();
        let mut next = Instant::now();
        let mut slow = Instant::now();
        let mut next_frame = Instant::now();
        loop {
            // While an effect plays, frames run on their own fixed deadline, so a stream of
            // commands (every keystroke comes through here) can't stall the animation.
            let light = self.active().light;
            if self.lighting.end_flash(Instant::now()) {
                self.show(&light);
                self.publish(&snap, &on_tick);
            }
            let flash = self.lighting.flash_until();
            let animating = flash.is_none() && crate::lighting::effects::animated(&light) && !self.lighting.order(&self.settings).is_empty();
            if animating && Instant::now() >= next_frame {
                self.show(&light);
                next_frame = Instant::now() + FRAME;
            }
            let deadline = if animating { next.min(next_frame) } else { flash.map_or(next, |t| next.min(t)) };
            match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                Ok((Cmd::KeyPressed(c), _)) => {
                    // Every key on the machine comes through here: only publish on a change.
                    if self.key_pressed(c) {
                        self.publish(&snap, &on_tick);
                    }
                    continue;
                }
                Ok((Cmd::LeaveWindow, _)) => {
                    if self.leave_window() {
                        self.publish(&snap, &on_tick);
                    }
                    continue;
                }
                // Answered once the key is in, or recording ends
                Ok((Cmd::RecordKey(true), reply)) => {
                    self.start_recording(None, reply);
                    self.publish(&snap, &on_tick);
                    continue;
                }
                Ok((Cmd::RecordShortcut(Some(action)), reply)) => {
                    self.start_recording(Some(action), reply);
                    self.publish(&snap, &on_tick);
                    continue;
                }
                Ok((Cmd::Shutdown, reply)) => {
                    self.shutdown();
                    let _ = reply.send(Ok(()));
                    return;
                }
                Ok((cmd, reply)) => {
                    let r = self.handle(cmd);
                    let _ = reply.send(r);
                    self.publish(&snap, &on_tick);
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => {
                    self.shutdown();
                    return;
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
            if Instant::now() < next {
                continue; // woke for an animation frame or the end of a flash: see the top of the loop
            }
            next = Instant::now() + Duration::from_secs(1);
            self.expire_recording();
            self.watch_saver(!self.simulated && crate::system::saver::is_on());
            if slow.elapsed() >= Duration::from_secs(3) {
                slow = Instant::now();
                refresh_processes(&mut self.sys);
                self.watch_games();
                self.kill.tick(&mut self.sys);
                self.turbo.tick();
            }
            let a = self.active();
            self.restore_preset(a.over.preset);
            if let Some(t) = self.thermal.as_mut() {
                t.ctl.tick(t.dev.as_mut(), &a.fans);
            }
            self.keep_own_preset(Instant::now());
            self.apply_preset(a.over.preset, Self::preset_owner(&a));
            self.show(&a.light);
            self.turbo.set(a.boost);
            self.publish(&snap, &on_tick);
        }
    }

    fn watch_games(&mut self) {
        let now = games::running(&self.games, &self.sys);
        if now != self.running_game {
            let name = |id: &Option<String>| {
                id.as_ref().and_then(|i| self.games.iter().find(|g| &g.id == i)).map(|g| g.name.clone())
            };
            match (&now, name(&now)) {
                (Some(id), Some(n)) => {
                    let has = [ALL_GAMES, id.as_str()].iter().any(|k| self.settings.games.get(*k).is_some_and(|g| g.enabled));
                    activity::push(if has { format!("{n} started: its profile is active") } else { format!("{n} started (no profile, Desktop stays active)") });
                }
                _ => {
                    if let Some(n) = name(&self.running_game) {
                        activity::push(format!("{n} closed: back to the Desktop profile"));
                    }
                }
            }
            self.running_game = now;
            self.theme_over = None;
        }
    }

    /// Send a lighting setting: as is when static, or the current frame of its effect.
    fn show(&mut self, light: &LightingSetting) {
        if crate::lighting::effects::animated(light) {
            let order = self.lighting.order(&self.settings);
            let t = self.started.elapsed().as_millis() as u64;
            let f = crate::lighting::effects::frame(light, &order, t);
            self.lighting.apply(&f, &self.settings, false);
        } else {
            self.lighting.apply(light, &self.settings, false);
        }
    }

    fn save(&self) {
        self.store.save(&self.settings);
    }

    fn handle(&mut self, cmd: Cmd) -> Result<(), String> {
        match cmd {
            Cmd::SetFan(id, s) => {
                self.settings.desktop.fans.insert(id.to_string(), s);
                self.save();
                self.tick_fans();
            }
            Cmd::SetThermalProfile(p) => {
                let a = self.active();
                let t = self.thermal.as_mut().ok_or("No thermal interface")?;
                t.ctl.set_profile(t.dev.as_mut(), p, &a.fans).map_err(|e| e.to_string())?;
                if a.over.preset.is_none() {
                    self.settings.desktop.preset = Some(p); // else it only lasts for the game
                    self.save();
                }
            }
            Cmd::RestoreBios => {
                for s in self.settings.desktop.fans.values_mut() {
                    s.mode = crate::settings::FanMode::Bios;
                }
                self.save();
                self.tick_fans();
                activity::push(self.bios_message());
            }
            Cmd::SetKillSwitch(on) => {
                if on {
                    self.kill.enable(&mut self.sys)
                } else {
                    self.kill.disable()
                }
                self.settings.kill_awcc = on;
                self.save();
            }
            Cmd::SetTurboOff(off) => {
                self.settings.desktop.turbo_off = off;
                self.save();
                let t = self.active().boost;
                self.turbo.set(t);
            }
            Cmd::SetLighting(l) => {
                self.settings.desktop.lighting = l;
                self.save();
                let light = self.active().light;
                self.show(&light);
            }
            Cmd::SetLightMeta(key, meta) => {
                let meta = setup::edit_meta(self.settings.light_meta.get(&key), meta);
                self.settings.light_meta.insert(key, meta);
                self.save();
            }
            Cmd::AddLight(dev, id) => {
                let v = self.settings.extra_lights.entry(dev).or_default();
                if !v.contains(&id) {
                    v.push(id);
                }
                self.save();
            }
            Cmd::Identify(dev, id) => {
                self.lighting.identify(&dev, id, &self.settings, Instant::now()).map_err(|e| e.to_string())?;
            }
            Cmd::SaveLightSetup(dev, lights) => {
                self.lighting.save_setup(&dev, lights, &mut self.settings)?;
                self.save();
                let light = self.active().light;
                self.show(&light);
                activity::push(format!("Light setup saved for {dev}"));
            }
            Cmd::SetGameProfile(id, p) => {
                let lighting = |e: &Self| {
                    let a = layer(&e.settings, e.running_game.as_deref());
                    a.over.lighting.then_some(a.light)
                };
                let before = lighting(self);
                self.settings.games.insert(id, p);
                if lighting(self) != before {
                    self.theme_over = None; // show the edit, not the theme over it
                }
                self.save();
                self.tick_fans();
                let a = self.active();
                self.show(&a.light);
                self.turbo.set(a.boost);
            }
            Cmd::AddGame(exe) => {
                let path = std::path::Path::new(&exe);
                let name = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| exe.clone());
                let id = format!("manual:{}", exe.to_lowercase());
                if !self.settings.manual_games.iter().any(|g| g.id == id) {
                    self.settings.manual_games.push(ManualGame { id: id.clone(), name, exe });
                    self.settings.hidden_games.retain(|h| h != &id);
                    self.save();
                    self.games = games::scan(&self.settings.manual_games);
                }
            }
            Cmd::HideGame(id, hide) => {
                if hide {
                    if id.starts_with("manual:") {
                        self.settings.manual_games.retain(|g| g.id != id);
                        self.games.retain(|g| g.id != id);
                    } else if !self.settings.hidden_games.contains(&id) {
                        self.settings.hidden_games.push(id);
                    }
                } else {
                    self.settings.hidden_games.retain(|h| h != &id);
                }
                self.save();
            }
            Cmd::Rescan => {
                self.games = games::scan(&self.settings.manual_games);
                activity::push(format!("Game library: {} games found", self.games.len()));
            }
            Cmd::SetAppOptions { close_to_tray, start_with_windows } => {
                if start_with_windows != self.settings.start_with_windows && !self.simulated {
                    autostart::set(start_with_windows).map_err(|e| format!("Couldn't change start with Windows: {e}"))?;
                }
                self.settings.close_to_tray = close_to_tray;
                self.settings.start_with_windows = start_with_windows;
                self.save();
            }
            Cmd::FollowBatterySaver(on) => {
                self.settings.follow_battery_saver = on;
                self.save();
            }
            Cmd::RecordKey(_) | Cmd::RecordShortcut(_) => self.stop_recording(),
            Cmd::SetBrightnessKey(vk) => {
                self.stop_recording();
                self.set_brightness_key(Chord { vk, ..Default::default() })?;
            }
            Cmd::ClearShortcut(action) => self.clear_shortcut(&action),
            Cmd::SaveTheme(name) => self.save_theme(&name)?,
            Cmd::DeleteTheme(name) => self.delete_theme(&name)?,
            Cmd::ApplyTheme(name) => self.apply_theme(&name)?,
            Cmd::KeyPressed(_) | Cmd::LeaveWindow | Cmd::Shutdown => unreachable!(), // the run loop takes these
        }
        Ok(())
    }

    fn tick_fans(&mut self) {
        let fans = self.active().fans;
        if let Some(t) = self.thermal.as_mut() {
            t.ctl.tick(t.dev.as_mut(), &fans);
        }
    }

    fn shutdown(&mut self) {
        self.stop_recording();
        self.theme_over = None;
        // Don't leave the lights frozen on a random effect frame.
        let rest = at_rest(&self.active().light);
        self.lighting.apply(&rest, &self.settings, true);
        self.restore_preset(None);
        if let Some(t) = self.thermal.as_mut() {
            t.ctl.shutdown(t.dev.as_mut());
        }
        self.kill.disable();
        self.turbo.set(Boost::Normal);
        self.save();
    }

    fn publish(&self, snap: &Arc<Mutex<Snapshot>>, on_tick: &impl Fn(&Snapshot)) {
        let Active { who, over, .. } = self.active();
        let (fans, sensors, profiles, profile, gmode, gmode_held, failsafe, in_control) = match &self.thermal {
            Some(t) => (
                t.ctl.fans.clone(),
                t.ctl.sensors.clone(),
                t.ctl.profiles.iter().map(|&id| ProfileInfo { id, name: profile_name(id) }).collect(),
                t.ctl.profile,
                t.ctl.gmode,
                t.ctl.gmode_held,
                t.ctl.failsafe,
                t.ctl.in_control(),
            ),
            None => Default::default(),
        };
        let s = Snapshot {
            simulated: self.simulated,
            elevated: self.elevated,
            model: self.model.clone(),
            thermal_error: self.thermal_error.clone(),
            fans,
            sensors,
            thermal_profiles: profiles,
            thermal_profile: profile,
            gmode,
            gmode_held,
            failsafe,
            in_control,
            kill: KillView {
                active: self.kill.active,
                kills: self.kill.kills,
                agents: crate::system::killswitch::running_agents(&self.sys),
                services: KillSwitch::installed_services().iter().map(|s| s.to_string()).collect(),
            },
            turbo: TurboView { off: self.turbo.mode == Boost::Off, mode: self.turbo.mode, original: self.turbo.original.clone() },
            lighting: self.lighting.views(&self.settings),
            settings: self.settings.clone(),
            games: self.games.clone(),
            running_game: self.running_game.clone(),
            active_profile: who,
            overrides: over,
            recording_key: self.recording.as_ref().is_some_and(|r| r.target.is_none()),
            recording_shortcut: self.recording.as_ref().and_then(|r| r.target.clone()),
            shortcut_keys: self.settings.shortcuts.iter().map(|(a, c)| (a.clone(), c.keys())).collect(),
            theme_over: self.theme_over.as_ref().map(|t| t.name.clone()),
            brightness_key_name: crate::system::hotkey::key_name(self.settings.brightness_key),
            activity: activity::recent(40),
        };
        on_tick(&s);
        if let Ok(mut g) = snap.lock() {
            *g = s;
        }
    }
}

fn refresh_processes(sys: &mut System) {
    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing().with_exe(UpdateKind::OnlyIfNotSet));
}

#[cfg(test)]
mod layer_tests {
    use super::*;

    #[test]
    fn lights_come_to_rest_on_their_own_colors() {
        let mut l = LightingSetting::default();
        l.colors.insert("a".into(), "#ff0000".into());
        l.effect.kind = crate::settings::EffectKind::Wave;
        let r = at_rest(&l);
        assert_eq!(r.effect.kind, crate::settings::EffectKind::Static);
        assert_eq!(r.colors, l.colors);
        assert_eq!(r.brightness, l.brightness);
    }
    use crate::settings::FanMode;
    use std::collections::BTreeMap;

    fn lit(b: u8) -> Option<LightingSetting> {
        Some(LightingSetting { brightness: b, ..Default::default() })
    }

    #[test]
    fn steps_the_lighting_in_use() {
        let mut s = settings();
        s.desktop.lighting.brightness = 10;
        s.games.insert(ALL_GAMES.into(), GameProfile { enabled: true, lighting: lit(20), ..Default::default() });
        s.games.insert("steam:own".into(), GameProfile { enabled: true, lighting: lit(30), ..Default::default() });
        s.games.insert("steam:off".into(), GameProfile { enabled: false, lighting: lit(40), ..Default::default() });
        assert_eq!(shown_lighting(&mut s, None).brightness, 10);
        assert_eq!(shown_lighting(&mut s, Some("steam:plain")).brightness, 20);
        assert_eq!(shown_lighting(&mut s, Some("steam:own")).brightness, 30);
        assert_eq!(shown_lighting(&mut s, Some("steam:off")).brightness, 20, "disabled profile falls through");
        s.games.get_mut(ALL_GAMES).unwrap().enabled = false;
        assert_eq!(shown_lighting(&mut s, Some("steam:plain")).brightness, 10);
    }

    #[test]
    fn recording_ends_after_a_while() {
        let t0 = Instant::now();
        assert!(recording_live(Some(t0), t0 + Duration::from_secs(5)));
        assert!(!recording_live(Some(t0), t0 + RECORD_WINDOW));
        assert!(!recording_live(None, t0));
    }

    fn manual() -> BTreeMap<String, FanSetting> {
        BTreeMap::from([("50".to_string(), FanSetting { mode: FanMode::Fixed, target: 25, ..Default::default() })])
    }

    fn settings() -> Settings {
        let mut s = Settings::default();
        s.desktop.fans = manual();
        s
    }

    #[test]
    fn battery_saver_calms_a_game_down() {
        let mut s = settings();
        s.desktop.lighting.colors.insert("a".into(), "#ff0000".into());
        s.desktop.lighting.effect.kind = crate::settings::EffectKind::Wave;
        s.games.insert(ALL_GAMES.into(), GameProfile { enabled: true, thermal: Some(0xA1), turbo: Some(Boost::Aggressive), ..Default::default() });
        let a = save_power(layer(&s, Some("steam:1")), &s.desktop, Some(0xA3));
        assert_eq!(a.over.preset, Some(0xA3));
        assert_eq!(a.boost, Boost::Off);
        assert!(a.over.saver && !a.over.turbo);
        assert_eq!(a.light.effect.kind, crate::settings::EffectKind::Static);
        assert_eq!(a.light.brightness, SAVER_BRIGHTNESS);
        assert_eq!(a.light.colors["a"], "#ff0000");
        assert_eq!(a.fans.len(), 1, "fans set by hand stay, a game's preset no longer frees them");
    }

    #[test]
    fn battery_saver_keeps_dim_lights_and_a_games_own_fans() {
        let mut s = settings();
        s.desktop.lighting.brightness = 20;
        s.games.insert("steam:2".into(), GameProfile { enabled: true, fans: Some(manual()), ..Default::default() });
        let a = save_power(layer(&s, Some("steam:2")), &s.desktop, None);
        assert_eq!(a.light.brightness, 20);
        assert!(a.over.fans);
        assert_eq!(a.over.preset, None, "no Quiet preset on this machine: leave the preset alone");
    }

    #[test]
    fn desktop_when_nothing_runs() {
        let mut s = settings();
        s.games.insert(ALL_GAMES.into(), GameProfile { enabled: true, thermal: Some(0xA1), ..Default::default() });
        let a = layer(&s, None);
        assert_eq!(a.who, "desktop");
        assert_eq!(a.over, Overrides::default());
        assert_eq!(a.fans.len(), 1);
    }

    #[test]
    fn all_games_preset_hands_fans_to_bios() {
        let mut s = settings();
        s.games.insert(ALL_GAMES.into(), GameProfile { enabled: true, thermal: Some(0xA1), ..Default::default() });
        let a = layer(&s, Some("steam:1"));
        assert_eq!(a.who, "steam:1");
        assert_eq!(a.over.preset, Some(0xA1));
        assert!(a.fans.is_empty());
    }

    #[test]
    fn game_profile_beats_all_games() {
        let mut s = settings();
        s.games.insert(ALL_GAMES.into(), GameProfile { enabled: true, thermal: Some(0xA1), turbo: Some(Boost::Aggressive), ..Default::default() });
        s.games.insert("steam:1".into(), GameProfile { enabled: true, thermal: Some(0xA4), ..Default::default() });
        s.games.insert("steam:2".into(), GameProfile { enabled: true, fans: Some(manual()), ..Default::default() });
        let a = layer(&s, Some("steam:1"));
        assert_eq!(a.over.preset, Some(0xA4));
        assert!(a.boost == Boost::Aggressive && a.over.turbo);
        let b = layer(&s, Some("steam:2"));
        assert_eq!(b.over.preset, None);
        assert!(b.over.fans);
    }

    #[test]
    fn disabled_profiles_are_skipped() {
        let mut s = settings();
        s.games.insert(ALL_GAMES.into(), GameProfile { enabled: false, thermal: Some(0xA1), ..Default::default() });
        let a = layer(&s, Some("steam:1"));
        assert_eq!(a.who, "desktop");
        assert_eq!(a.over.preset, None);
    }
}
