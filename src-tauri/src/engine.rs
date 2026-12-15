//! The engine thread owns all hardware (COM/WMI must stay on one thread). The UI talks to it
//! through commands; it publishes a snapshot every second.

use crate::activity;
use crate::games::{self, Game};
use crate::lighting::{DeviceView, Lighting};
use crate::settings::{fan_map, FanSetting, GameProfile, LightMeta, LightingSetting, ManualGame, Settings, Store};
use crate::system::{autostart, killswitch::KillSwitch, turbo::Turbo};
use crate::thermal::controller::{Controller, FanState, SensorState};
use crate::thermal::{self, discover, profile_name, sim::SimBackend, ThermalBackend};
use serde::Serialize;
use std::collections::HashMap;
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
    SetGameProfile(String, GameProfile),
    AddGame(String),
    HideGame(String, bool),
    Rescan,
    SetAppOptions { close_to_tray: bool, start_with_windows: bool },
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
    pub original: Option<String>,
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
            let ctl = Controller::new(dev.as_mut(), &inv);
            Thermal { dev, ctl }
        });
        let store = Store::new(simulated);
        let settings = store.load();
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
        }
    }

    /// Desktop profile, with the running game's overrides on top.
    fn active(&self) -> (HashMap<u8, FanSetting>, LightingSetting, bool, String) {
        let d = &self.settings.desktop;
        let (mut fans, mut light, mut turbo, mut who) = (fan_map(&d.fans), d.lighting.clone(), d.turbo_off, "desktop".to_string());
        if let Some(id) = &self.running_game {
            if let Some(g) = self.settings.games.get(id).filter(|g| g.enabled) {
                if let Some(f) = &g.fans {
                    fans = fan_map(f);
                }
                if let Some(l) = &g.lighting {
                    light = l.clone();
                }
                if let Some(t) = g.turbo_off {
                    turbo = t;
                }
                who = id.clone();
            }
        }
        (fans, light, turbo, who)
    }

    fn run(mut self, rx: Receiver<(Cmd, Reply)>, snap: Arc<Mutex<Snapshot>>, on_tick: impl Fn(&Snapshot)) {
        if self.settings.kill_awcc {
            self.kill.enable(&mut self.sys);
        }
        let mut next = Instant::now();
        let mut slow = Instant::now();
        loop {
            let wait = next.saturating_duration_since(Instant::now());
            match rx.recv_timeout(wait) {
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
            next = Instant::now() + Duration::from_secs(1);
            if slow.elapsed() >= Duration::from_secs(3) {
                slow = Instant::now();
                refresh_processes(&mut self.sys);
                self.watch_games();
                self.kill.tick(&mut self.sys);
                self.turbo.tick();
            }
            let (fans, light, turbo_off, _) = self.active();
            if let Some(t) = self.thermal.as_mut() {
                t.ctl.tick(t.dev.as_mut(), &fans);
            }
            self.lighting.apply(&light, &self.settings, false);
            self.turbo.set_off(turbo_off);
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
                    let has = self.settings.games.get(id).is_some_and(|g| g.enabled);
                    activity::push(if has { format!("{n} started: its profile is active") } else { format!("{n} started (no profile, Desktop stays active)") });
                }
                _ => {
                    if let Some(n) = name(&self.running_game) {
                        activity::push(format!("{n} closed: back to the Desktop profile"));
                    }
                }
            }
            self.running_game = now;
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
                let fans = self.active().0;
                let t = self.thermal.as_mut().ok_or("No thermal interface")?;
                t.ctl.set_profile(t.dev.as_mut(), p, &fans).map_err(|e| e.to_string())?;
            }
            Cmd::RestoreBios => {
                for s in self.settings.desktop.fans.values_mut() {
                    s.mode = crate::settings::FanMode::Bios;
                }
                self.save();
                self.tick_fans();
                activity::push("All fans set to BIOS control");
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
                let t = self.active().2;
                self.turbo.set_off(t);
            }
            Cmd::SetLighting(l) => {
                self.settings.desktop.lighting = l;
                self.save();
                let light = self.active().1;
                self.lighting.apply(&light, &self.settings, false);
            }
            Cmd::SetLightMeta(key, meta) => {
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
                self.lighting.identify(&dev, id, &self.settings).map_err(|e| e.to_string())?;
            }
            Cmd::SetGameProfile(id, p) => {
                self.settings.games.insert(id, p);
                self.save();
                self.tick_fans();
                let (_, light, turbo, _) = self.active();
                self.lighting.apply(&light, &self.settings, false);
                self.turbo.set_off(turbo);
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
            Cmd::Shutdown => unreachable!(),
        }
        Ok(())
    }

    fn tick_fans(&mut self) {
        let fans = self.active().0;
        if let Some(t) = self.thermal.as_mut() {
            t.ctl.tick(t.dev.as_mut(), &fans);
        }
    }

    fn shutdown(&mut self) {
        if let Some(t) = self.thermal.as_mut() {
            t.ctl.release(t.dev.as_mut());
        }
        self.kill.disable();
        self.turbo.set_off(false);
        self.save();
    }

    fn publish(&self, snap: &Arc<Mutex<Snapshot>>, on_tick: &impl Fn(&Snapshot)) {
        let (.., who) = self.active();
        let (fans, sensors, profiles, profile, gmode, failsafe, in_control) = match &self.thermal {
            Some(t) => (
                t.ctl.fans.clone(),
                t.ctl.sensors.clone(),
                t.ctl.profiles.iter().map(|&id| ProfileInfo { id, name: profile_name(id) }).collect(),
                t.ctl.profile,
                t.ctl.gmode,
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
            failsafe,
            in_control,
            kill: KillView {
                active: self.kill.active,
                kills: self.kill.kills,
                agents: crate::system::killswitch::running_agents(&self.sys),
                services: KillSwitch::installed_services().iter().map(|s| s.to_string()).collect(),
            },
            turbo: TurboView { off: self.turbo.off, original: self.turbo.original.clone() },
            lighting: self.lighting.views(&self.settings),
            settings: self.settings.clone(),
            games: self.games.clone(),
            running_game: self.running_game.clone(),
            active_profile: who,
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
