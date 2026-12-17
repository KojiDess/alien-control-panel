//! What the engine does with key presses: recording a key, running shortcuts, themes.

use super::*;
use crate::shortcuts::{self, Action, Chord, KeyAction};

/// Waiting for a key. The command that started it is answered when the key arrives, so a
/// refused key shows up in the UI like any other error.
pub(super) struct Recording {
    /// Shortcut action id, or None for the brightness key
    pub target: Option<String>,
    pub since: Instant,
    pub reply: Reply,
}

impl Recording {
    fn unchanged(&self) -> String {
        match &self.target {
            None => "brightness key unchanged".into(),
            Some(a) => format!("shortcut for {} unchanged", shortcuts::label(a)),
        }
    }
}

impl Engine {
    pub(super) fn start_recording(&mut self, target: Option<String>, reply: Reply) {
        self.stop_recording();
        if let Some(a) = &target {
            let profiles = self.thermal.as_ref().map(|t| t.ctl.profiles.as_slice()).unwrap_or_default();
            if let Err(e) = shortcuts::check_action(&self.settings, profiles, a) {
                let _ = reply.send(Err(e));
                return;
            }
        }
        self.recording = Some(Recording { target, since: Instant::now(), reply });
    }

    pub(super) fn stop_recording(&mut self) {
        if let Some(r) = self.recording.take() {
            let _ = r.reply.send(Ok(()));
        }
    }

    /// The window lost the focus or went to the tray: the next keys are meant for something
    /// else. Returns true if a recording ended.
    pub(super) fn leave_window(&mut self) -> bool {
        let Some(r) = &self.recording else { return false };
        activity::push(format!("Recording cancelled, {}", r.unchanged()));
        self.stop_recording();
        true
    }

    /// What "All fans to BIOS" did, for the activity log.
    pub(super) fn bios_message(&self) -> String {
        if self.thermal.as_ref().is_some_and(|t| t.ctl.gmode_held) {
            return "All fans set to BIOS control, but G-Mode runs them until its shortcut is pressed again".into();
        }
        if self.active().over.fans {
            let name = self.games.iter().find(|g| Some(&g.id) == self.running_game.as_ref()).map_or("the running game", |g| &g.name);
            return format!("All fans set to BIOS control for Desktop, but {name} sets them until it closes");
        }
        "All fans set to BIOS control".into()
    }

    /// Called every second.
    pub(super) fn expire_recording(&mut self) {
        let Some(r) = self.recording.as_ref().filter(|r| !recording_live(Some(r.since), Instant::now())) else { return };
        activity::push(format!("No key pressed, {}", r.unchanged()));
        self.stop_recording();
    }

    /// Returns true if anything changed. Every key on the machine comes through here: nothing
    /// about a press may be kept, logged or published unless it is recorded or runs something.
    pub(super) fn key_pressed(&mut self, c: Chord) -> bool {
        let recording = recording_live(self.recording.as_ref().map(|r| r.since), Instant::now());
        match shortcuts::on_key(recording, &self.settings, &c) {
            KeyAction::Ignore => return false,
            KeyAction::Cancel => {
                if let Some(r) = &self.recording {
                    activity::push(format!("Recording cancelled, {}", r.unchanged()));
                }
                self.stop_recording();
            }
            KeyAction::Record => {
                let Some(r) = self.recording.take() else { return false };
                let result = match r.target {
                    None => self.set_brightness_key(c),
                    Some(a) => self.set_shortcut(a, c),
                };
                let _ = r.reply.send(result);
            }
            KeyAction::Cycle => return self.change_brightness(|b, _| crate::lighting::next_brightness(b)),
            KeyAction::Run(a) => return self.run_action(a),
        }
        true
    }

    pub(super) fn set_brightness_key(&mut self, c: Chord) -> Result<(), String> {
        shortcuts::check_brightness_key(&self.settings, &c)?;
        self.settings.brightness_key = c.vk;
        self.save();
        activity::push(format!("Brightness key set to {}", crate::system::hotkey::key_name(c.vk)));
        Ok(())
    }

    fn set_shortcut(&mut self, action: String, c: Chord) -> Result<(), String> {
        shortcuts::check_chord(&self.settings, &action, &c)?;
        activity::push(format!("Shortcut for {} set to {}", shortcuts::label(&action), c.name()));
        self.settings.shortcuts.insert(action, c);
        self.save();
        Ok(())
    }

    pub(super) fn clear_shortcut(&mut self, action: &str) {
        if self.settings.shortcuts.remove(action).is_none() {
            return;
        }
        self.save();
        activity::push(format!("Shortcut for {} removed", shortcuts::label(action)));
        // Without its key nothing could turn a held G-Mode off again
        if action == "gmode" && self.thermal.as_ref().is_some_and(|t| t.ctl.gmode_held) {
            self.run_action(Action::GMode);
        }
    }

    /// Returns true if anything changed.
    pub(super) fn run_action(&mut self, a: Action) -> bool {
        let result = match a {
            Action::GMode => {
                match self.thermal.as_mut() {
                    Some(t) => t.ctl.press_gmode(t.dev.as_mut()),
                    None => activity::push("No thermal interface, so no G-Mode"),
                }
                self.tick_fans();
                Ok(())
            }
            Action::PresetNext => {
                let next = self.thermal.as_ref().and_then(|t| shortcuts::next_preset(&t.ctl.profiles, t.ctl.profile));
                next.ok_or_else(|| "No presets on this machine".to_string()).and_then(|p| self.handle(Cmd::SetThermalProfile(p)))
            }
            Action::Preset(p) => self.handle(Cmd::SetThermalProfile(p)),
            Action::FansBios => self.handle(Cmd::RestoreBios),
            Action::TurboToggle => {
                let off = !self.settings.desktop.turbo_off;
                let r = self.handle(Cmd::SetTurboOff(off));
                if self.active().over.turbo {
                    activity::push(format!("Turbo Boost {} for Desktop, after this game", if off { "off" } else { "on" }));
                }
                r
            }
            Action::LightsToggle => {
                return self.change_brightness(|b, before| if b > 0 { 0 } else { before.filter(|b| *b > 0).unwrap_or(100) })
            }
            Action::BrightnessUp => return self.change_brightness(|b, _| b.saturating_add(25).min(100)),
            Action::BrightnessDown => return self.change_brightness(|b, _| b.saturating_sub(25)),
            Action::ThemeNext => {
                let shown = self.active().light;
                let next = shortcuts::next_theme(&self.settings.themes, &shown, self.theme_last.as_deref()).map(|t| t.name.clone());
                next.ok_or_else(|| "No lighting themes saved yet".to_string()).and_then(|n| self.apply_theme(&n))
            }
            Action::Theme(n) => self.apply_theme(&n),
        };
        if let Err(e) = result {
            activity::push(format!("Shortcut did nothing. {e}"));
        }
        true
    }

    /// Change the brightness of the lighting in use: `f(now, before it was turned off)`.
    fn change_brightness(&mut self, f: impl Fn(u8, Option<u8>) -> u8) -> bool {
        let running = self.running_game.clone();
        let key = shown_key(&self.settings, running.as_deref()).unwrap_or("desktop".into());
        let before = self.settings.lit_before.get(&key).copied();
        let l = shown_lighting(&mut self.settings, running.as_deref());
        let (old, new) = (l.brightness, f(l.brightness, before));
        if old == new {
            return false;
        }
        l.brightness = new;
        if new == 0 {
            self.settings.lit_before.insert(key, old);
        }
        self.save();
        let light = self.active().light;
        self.show(&light);
        activity::push(format!("Lighting brightness {new}%"));
        true
    }

    /// Desktop's own colors and effect, under a name.
    pub(super) fn save_theme(&mut self, name: &str) -> Result<(), String> {
        let look = self.settings.desktop.lighting.clone();
        let name = shortcuts::save_theme(&mut self.settings.themes, name, look)?;
        self.save();
        activity::push(format!("Lighting theme {name} saved"));
        self.theme_last = Some(name);
        Ok(())
    }

    pub(super) fn delete_theme(&mut self, name: &str) -> Result<(), String> {
        shortcuts::delete_theme(&mut self.settings, name)?;
        self.save();
        if self.recording.as_ref().is_some_and(|r| r.target == Some(shortcuts::theme_action(name))) {
            self.stop_recording();
        }
        activity::push(format!("Lighting theme {name} deleted"));
        Ok(())
    }

    /// Sets Desktop's colors, unless a running game shows its own: then only the lights
    /// change, until the game closes, and neither profile does.
    pub(super) fn apply_theme(&mut self, name: &str) -> Result<(), String> {
        let t = self.settings.themes.iter().find(|t| t.name == name).cloned().ok_or("That theme no longer exists")?;
        if self.active().over.lighting {
            self.theme_over = Some(t);
        } else {
            let d = &mut self.settings.desktop.lighting;
            *d = dressed(d, &t.lighting);
            self.save();
        }
        self.theme_last = Some(name.to_string());
        let light = self.active().light;
        self.show(&light);
        activity::push(format!("Lighting theme {name}"));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{FanMode, FN_F7};
    use crate::thermal::{GS_STATUS, OP_CUR_PROFILE};
    use std::sync::atomic::{AtomicU32, Ordering};

    const GAME: &str = "steam:1";

    /// An engine on the simulator, with its own settings file and no AWCC, power or games.
    struct Bench(Engine, std::path::PathBuf);

    impl Drop for Bench {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.1);
        }
    }
    impl std::ops::Deref for Bench {
        type Target = Engine;
        fn deref(&self) -> &Engine {
            &self.0
        }
    }
    impl std::ops::DerefMut for Bench {
        fn deref_mut(&mut self) -> &mut Engine {
            &mut self.0
        }
    }

    fn bench() -> Bench {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!("alien-panel-test-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&dir).unwrap();
        let mut dev: Box<dyn ThermalBackend> = Box::new(SimBackend::new());
        let inv = discover(dev.as_mut()).unwrap();
        let ctl = Controller::new(dev.as_mut(), &inv);
        let mut e = Engine {
            simulated: true,
            elevated: false,
            model: "test".into(),
            store: Store::at(dir.join("settings.json")),
            settings: Settings::default(),
            thermal: Some(Thermal { dev, ctl }),
            thermal_error: None,
            lighting: Lighting::discover(true, ""),
            kill: KillSwitch::new(true),
            turbo: Turbo::new(true),
            sys: System::new(),
            games: Vec::new(),
            running_game: None,
            preset_saved: None,
            preset_applied: None,
            recording: None,
            theme_over: None,
            theme_last: None,
            saver: false,
            own_preset_until: None,
            started: Instant::now(),
        };
        e.settings.desktop.lighting = look("#111111", 60);
        Bench(e, dir)
    }

    fn look(color: &str, brightness: u8) -> LightingSetting {
        LightingSetting { brightness, colors: [("a".to_string(), color.to_string())].into(), ..Default::default() }
    }
    fn key(vk: u16) -> Chord {
        Chord { vk, ..Default::default() }
    }
    fn ctrl_alt(vk: u16) -> Chord {
        Chord { vk, ctrl: true, alt: true, ..Default::default() }
    }
    /// What the run loop does for the fans every second.
    fn second(e: &mut Engine) {
        let a = e.active();
        e.restore_preset(a.over.preset);
        e.tick_fans();
        e.apply_preset(a.over.preset, Engine::preset_owner(&a));
    }
    /// (G-Mode, preset) as the machine reports them.
    fn machine(e: &mut Engine) -> (u32, u8) {
        let t = e.thermal.as_mut().unwrap();
        (t.dev.game_shift(GS_STATUS).unwrap(), t.dev.info(OP_CUR_PROFILE, 0).unwrap() as u8)
    }
    fn record(e: &mut Engine, action: &str, c: Chord) -> Result<(), String> {
        let (tx, rx) = channel();
        e.start_recording(Some(action.into()), tx);
        e.key_pressed(c);
        rx.try_recv().expect("answered")
    }

    #[test]
    fn records_a_shortcut_and_runs_it_from_the_next_press() {
        let mut e = bench();
        record(&mut e, "brightness_up", ctrl_alt(0x26)).unwrap();
        assert_eq!(e.settings.desktop.lighting.brightness, 60, "the recorded press does nothing else");
        assert_eq!(e.store.load().shortcuts["brightness_up"], ctrl_alt(0x26));
        assert!(e.key_pressed(ctrl_alt(0x26)));
        assert_eq!(e.settings.desktop.lighting.brightness, 85);
        assert!(!e.key_pressed(key(0x26)) && !e.key_pressed(key(0x41)), "other keys change nothing");
    }

    #[test]
    fn a_refused_key_is_reported_and_kept_out() {
        let mut e = bench();
        record(&mut e, "gmode", ctrl_alt(0x51)).unwrap();
        assert!(record(&mut e, "fans_bios", ctrl_alt(0x51)).unwrap_err().contains("G-Mode"));
        assert!(record(&mut e, "fans_bios", key(0x51)).is_err());
        assert!(record(&mut e, "fans_bios", key(FN_F7)).unwrap_err().contains("brightness key"));
        assert!(e.recording.is_none());
        assert_eq!(e.settings.shortcuts.len(), 1);
        assert_eq!(e.settings.desktop.lighting.brightness, 60);
        let (tx, rx) = channel();
        e.start_recording(Some("preset:7".into()), tx);
        assert!(rx.try_recv().unwrap().is_err() && e.recording.is_none());
    }

    #[test]
    fn recording_the_brightness_key_still_works() {
        let mut e = bench();
        let (tx, rx) = channel();
        e.start_recording(None, tx);
        assert!(!e.key_pressed(key(0x11)), "a modifier alone keeps waiting");
        assert!(e.key_pressed(key(0x7B)));
        assert_eq!((e.settings.brightness_key, rx.try_recv().unwrap()), (0x7B, Ok(())));
        assert!(e.key_pressed(key(0x7B)));
        assert_eq!(e.settings.desktop.lighting.brightness, 100);
        // Esc cancels
        let (tx, rx) = channel();
        e.start_recording(None, tx);
        assert!(e.key_pressed(key(0x1B)));
        assert_eq!((e.settings.brightness_key, rx.try_recv().unwrap()), (0x7B, Ok(())));
        // a shortcut's key is refused
        record(&mut e, "gmode", key(0x78)).unwrap();
        let (tx, rx) = channel();
        e.start_recording(None, tx);
        e.key_pressed(key(0x78));
        assert!(rx.try_recv().unwrap().unwrap_err().contains("G-Mode"));
        assert_eq!(e.settings.brightness_key, 0x7B);
        assert_eq!(machine(&mut e).0, 0);
    }

    #[test]
    fn recording_answers_when_it_is_replaced_or_times_out() {
        let mut e = bench();
        let (tx, first) = channel();
        e.start_recording(Some("gmode".into()), tx);
        let (tx, second) = channel();
        e.start_recording(Some("fans_bios".into()), tx);
        assert_eq!(first.try_recv().unwrap(), Ok(()));
        e.expire_recording();
        assert!(second.try_recv().is_err(), "still waiting");
        e.recording.as_mut().unwrap().since = Instant::now().checked_sub(RECORD_WINDOW).unwrap();
        e.expire_recording();
        assert_eq!(second.try_recv().unwrap(), Ok(()));
        assert!(e.recording.is_none() && e.settings.shortcuts.is_empty());
    }

    #[test]
    fn lights_toggle_returns_to_the_earlier_brightness() {
        let mut e = bench();
        e.run_action(Action::LightsToggle);
        assert_eq!(e.settings.desktop.lighting.brightness, 0);
        e.settings = e.store.load(); // also after a restart
        e.run_action(Action::LightsToggle);
        assert_eq!(e.settings.desktop.lighting.brightness, 60);
    }

    #[test]
    fn brightness_steps_by_a_quarter_and_stops_at_the_ends() {
        let mut e = bench();
        assert!(e.run_action(Action::BrightnessUp));
        assert!(e.run_action(Action::BrightnessUp));
        assert_eq!(e.settings.desktop.lighting.brightness, 100);
        assert!(!e.run_action(Action::BrightnessUp), "nothing to publish");
        for want in [75, 50, 25, 0, 0] {
            e.run_action(Action::BrightnessDown);
            assert_eq!(e.settings.desktop.lighting.brightness, want);
        }
    }

    #[test]
    fn theme_sets_and_saves_desktop() {
        let mut e = bench();
        e.save_theme("Night").unwrap();
        e.settings.desktop.lighting = look("#222222", 30);
        e.apply_theme("Night").unwrap();
        assert_eq!(e.store.load().desktop.lighting, look("#111111", 30), "its colors at the brightness in use");
        assert!(e.apply_theme("Day").is_err());
    }

    #[test]
    fn theme_over_a_game_with_its_own_lighting_is_temporary() {
        let mut e = bench();
        e.save_theme("Night").unwrap();
        e.settings.desktop.lighting = look("#222222", 30);
        e.settings.games.insert(GAME.into(), GameProfile { enabled: true, lighting: Some(look("#333333", 80)), ..Default::default() });
        e.running_game = Some(GAME.into());
        let saved = e.settings.clone();
        e.run_action(Action::Theme("Night".into()));
        assert_eq!(e.active().light, look("#111111", 80));
        assert_eq!(e.settings, saved, "neither the game nor Desktop changes");
        // brightness still belongs to the game
        e.run_action(Action::BrightnessDown);
        assert_eq!(e.active().light, look("#111111", 55));
        assert_eq!(e.settings.games[GAME].lighting, Some(look("#333333", 55)));
        // the library is empty, so this sees the game as closed
        e.watch_games();
        assert_eq!(e.active().light, look("#222222", 30));
        e.running_game = Some(GAME.into());
        assert_eq!(e.active().light, look("#333333", 55), "gone the next time it runs");
    }

    #[test]
    fn editing_the_games_lighting_ends_a_temporary_theme() {
        let mut e = bench();
        e.save_theme("Night").unwrap();
        let game = GameProfile { enabled: true, lighting: Some(look("#333333", 80)), ..Default::default() };
        e.settings.games.insert(GAME.into(), game.clone());
        e.running_game = Some(GAME.into());
        e.apply_theme("Night").unwrap();
        e.handle(Cmd::SetGameProfile(GAME.into(), GameProfile { turbo: Some(Boost::Off), ..game.clone() })).unwrap();
        assert!(e.theme_over.is_some());
        e.handle(Cmd::SetGameProfile(GAME.into(), GameProfile { lighting: Some(look("#444444", 80)), ..game })).unwrap();
        assert_eq!(e.active().light, look("#444444", 80));
    }

    #[test]
    fn editing_another_game_keeps_a_temporary_theme() {
        let mut e = bench();
        e.save_theme("Night").unwrap();
        let lit = |c| GameProfile { enabled: true, lighting: Some(look(c, 80)), ..Default::default() };
        e.settings.games.insert(GAME.into(), lit("#333333"));
        e.running_game = Some(GAME.into());
        e.apply_theme("Night").unwrap();
        e.handle(Cmd::SetGameProfile("steam:2".into(), lit("#444444"))).unwrap();
        e.handle(Cmd::SetGameProfile(ALL_GAMES.into(), lit("#555555"))).unwrap();
        assert_eq!(e.active().light, look("#111111", 80), "the running game's own lighting hides both");
    }

    #[test]
    fn leaving_the_window_ends_recording() {
        for target in [None, Some("gmode".to_string())] {
            let mut e = bench();
            assert!(!e.leave_window(), "nothing to publish");
            let (tx, rx) = channel();
            e.start_recording(target, tx);
            assert!(e.leave_window());
            assert_eq!(rx.try_recv().unwrap(), Ok(()));
            assert!(!e.key_pressed(key(0x78)));
            assert!(e.settings.shortcuts.is_empty() && e.settings.brightness_key == FN_F7);
        }
    }

    #[test]
    fn a_typing_key_never_becomes_the_brightness_key() {
        let mut e = bench();
        let (tx, rx) = channel();
        e.start_recording(None, tx);
        e.key_pressed(ctrl_alt(0x51));
        assert!(rx.try_recv().unwrap().unwrap_err().contains("type"));
        assert_eq!(e.settings.brightness_key, FN_F7);
    }

    #[test]
    fn fans_to_bios_says_what_still_runs_them() {
        let manual = FanSetting { mode: FanMode::Fixed, target: 80, ..Default::default() };
        let mut e = bench();
        assert_eq!(e.bios_message(), "All fans set to BIOS control");
        e.settings.games.insert(GAME.into(), GameProfile { enabled: true, fans: Some([("50".to_string(), manual)].into()), ..Default::default() });
        e.running_game = Some(GAME.into());
        assert!(e.bios_message().contains("until it closes"), "{}", e.bios_message());
        e.run_action(Action::GMode);
        assert!(e.bios_message().contains("G-Mode"), "{}", e.bios_message());
    }

    #[test]
    fn theme_with_a_game_that_has_no_lighting_sets_desktop() {
        let mut e = bench();
        e.save_theme("Night").unwrap();
        e.settings.desktop.lighting = look("#222222", 30);
        e.settings.games.insert(GAME.into(), GameProfile { enabled: true, ..Default::default() });
        e.running_game = Some(GAME.into());
        e.run_action(Action::ThemeNext);
        assert_eq!(e.settings.desktop.lighting, look("#111111", 30));
    }

    #[test]
    fn preset_shortcuts_step_and_respect_manual_fans() {
        let mut e = bench();
        e.run_action(Action::PresetNext); // from Balanced
        assert_eq!(machine(&mut e).1, 0xA1);
        e.run_action(Action::Preset(0xA3));
        assert_eq!(machine(&mut e).1, 0xA3);
        e.handle(Cmd::SetFan(0x32, FanSetting { mode: FanMode::Fixed, target: 80, ..Default::default() })).unwrap();
        e.run_action(Action::PresetNext);
        assert_eq!(machine(&mut e).1, 0, "manual fans keep Custom");
        e.run_action(Action::FansBios);
        assert_eq!(machine(&mut e).1, 0xA3);
    }

    #[test]
    fn gmode_outlasts_games_coming_and_going() {
        let mut e = bench();
        let manual = FanSetting { mode: FanMode::Fixed, target: 80, ..Default::default() };
        e.handle(Cmd::SetFan(0x32, manual)).unwrap();
        e.settings.games.insert(GAME.into(), GameProfile { enabled: true, thermal: Some(0xA1), ..Default::default() });
        e.run_action(Action::GMode);
        assert_eq!(machine(&mut e), (1, 0xA0));
        // a game starts and wants Performance: G-Mode stays
        e.running_game = Some(GAME.into());
        second(&mut e);
        second(&mut e);
        assert_eq!(machine(&mut e), (1, 0xA0));
        // off: the game gets its preset
        e.run_action(Action::GMode);
        second(&mut e);
        assert_eq!(machine(&mut e), (0, 0xA1));
        // on again, the game closes, off: the manual fans are back
        e.run_action(Action::GMode);
        e.running_game = None;
        second(&mut e);
        assert_eq!(machine(&mut e).0, 1);
        e.run_action(Action::GMode);
        assert_eq!(machine(&mut e), (0, 0));
        assert!(e.thermal.as_ref().unwrap().ctl.in_control());
        e.shutdown();
        assert_eq!(machine(&mut e), (0, 0xA0));
    }

    /// Something other than us (AWCC, the BIOS) changes the preset.
    fn outside(e: &mut Engine, p: u8) {
        e.thermal.as_mut().unwrap().dev.control(crate::thermal::OP_ACTIVATE_PROFILE, p, 0).unwrap();
        second(e);
    }

    #[test]
    fn the_chosen_preset_is_set_again_at_start() {
        let mut e = bench();
        e.settings.desktop.preset = Some(0xA3);
        outside(&mut e, 0);
        e.start_own_preset();
        assert_eq!(machine(&mut e).1, 0xA3);
        // AWCC's agents may still act while they are being stopped
        outside(&mut e, 0);
        e.keep_own_preset(Instant::now() + Duration::from_secs(3));
        assert_eq!(machine(&mut e).1, 0xA3);
        outside(&mut e, 0xA1);
        e.keep_own_preset(Instant::now() + START_WINDOW);
        assert_eq!(machine(&mut e).1, 0xA1, "later changes from outside are left alone");
    }

    #[test]
    fn a_preset_is_remembered_only_when_the_user_picks_it() {
        let mut e = bench();
        assert_eq!(e.settings.desktop.preset, None);
        e.start_own_preset();
        assert_eq!(machine(&mut e).1, 0xA0, "nothing picked yet: leave the machine's preset");
        e.run_action(Action::Preset(0xA2));
        assert_eq!(e.settings.desktop.preset, Some(0xA2));
        e.settings.games.insert(GAME.into(), GameProfile { enabled: true, thermal: Some(0xA1), ..Default::default() });
        e.running_game = Some(GAME.into());
        second(&mut e);
        assert_eq!(e.settings.desktop.preset, Some(0xA2), "a game's preset isn't the user's choice");
        e.handle(Cmd::SetThermalProfile(0xA4)).unwrap();
        assert_eq!(e.settings.desktop.preset, Some(0xA2), "nor is a change that only lasts for the game");
        e.running_game = None;
        second(&mut e);
        assert_eq!(machine(&mut e).1, 0xA2);
    }

    #[test]
    fn manual_fans_at_start_give_back_the_chosen_preset() {
        let mut e = bench();
        e.settings.desktop.preset = Some(0xA3);
        e.settings.desktop.fans.insert("50".into(), FanSetting { mode: FanMode::Fixed, target: 80, ..Default::default() });
        e.thermal.as_mut().unwrap().dev.control(crate::thermal::OP_ACTIVATE_PROFILE, 0, 0).unwrap(); // left by a crash
        e.start_own_preset();
        second(&mut e);
        assert_eq!(machine(&mut e).1, 0, "manual fans hold Custom");
        e.keep_own_preset(Instant::now());
        assert_eq!(machine(&mut e).1, 0);
        e.run_action(Action::FansBios);
        assert_eq!(machine(&mut e).1, 0xA3);
    }

    #[test]
    fn battery_saver_comes_and_goes_around_a_game() {
        let mut e = bench();
        second(&mut e);
        let own = machine(&mut e).1;
        assert_ne!(own, 0xA3);
        e.saver = true;
        second(&mut e);
        assert_eq!(machine(&mut e).1, 0xA3, "Quiet on battery saver");
        e.running_game = Some(GAME.into());
        e.settings.games.insert(ALL_GAMES.into(), GameProfile { enabled: true, thermal: Some(0xA1), ..Default::default() });
        second(&mut e);
        assert_eq!(machine(&mut e).1, 0xA3, "a game doesn't switch it to Performance");
        e.saver = false;
        second(&mut e);
        assert_eq!(machine(&mut e).1, 0xA1, "saver off: the game gets its preset");
        e.running_game = None;
        second(&mut e);
        assert_eq!(machine(&mut e).1, own, "and the user's own preset is back in the end");
    }

    #[test]
    fn quitting_in_gmode_during_a_game_restores_everything() {
        let mut e = bench();
        e.settings.games.insert(GAME.into(), GameProfile { enabled: true, thermal: Some(0xA1), ..Default::default() });
        e.running_game = Some(GAME.into());
        second(&mut e);
        e.run_action(Action::GMode);
        assert_eq!(machine(&mut e), (1, 0xA1));
        e.shutdown();
        assert_eq!(machine(&mut e), (0, 0xA0));
    }

    #[test]
    fn clearing_the_gmode_shortcut_ends_gmode() {
        let mut e = bench();
        record(&mut e, "gmode", key(0x78)).unwrap();
        e.key_pressed(key(0x78));
        assert_eq!(machine(&mut e).0, 1);
        e.clear_shortcut("gmode");
        assert_eq!(machine(&mut e).0, 0);
    }
}
