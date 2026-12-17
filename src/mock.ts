// Browser-only stand-in for the Rust engine, so the UI can be developed and previewed
// without Tauri or Alienware hardware. Never used inside the app.
import type { Chord, FanSetting, FanState, LightingSetting, Snapshot, Boost } from "./types";
import { actionFor, actionLabel, brightnessProblem, cancelsRecording, chordProblem, isBrightness, isModifier, nextTheme, sameLook, selectablePresets, themeAction } from "./shortcuts";
import { editMeta, mappedDevice, resolveDevice, saveSetup, unmappedDevice } from "./mock-lights";

const now = () => Date.now();

function curveAt(curve: [number, number][], t: number) {
  if (t <= curve[0][0]) return curve[0][1];
  for (let i = 1; i < curve.length; i++) {
    const [t0, v0] = curve[i - 1];
    const [t1, v1] = curve[i];
    if (t <= t1) return v0 + ((v1 - v0) * (t - t0)) / (t1 - t0);
  }
  return curve[curve.length - 1][1];
}

const fan = (id: number, label: string, max: number, rpm: number): FanState => ({
  id, label, max, rpm, boost: 0, goal: null, status: "bios", overrides: 0, history: Array.from({ length: 90 }, () => [rpm, null]),
});

/** ?unmapped in the URL simulates a model without a light map */
const UNMAPPED = new URLSearchParams(window.location.search).has("unmapped");
const LIGHTS = UNMAPPED ? unmappedDevice() : mappedDevice();

const s: Snapshot = {
  simulated: true,
  elevated: false,
  model: UNMAPPED ? "Alienware m17 R4" : "Alienware m15 R6",
  thermal_error: null,
  fans: [fan(0x32, "CPU fan", 4900, 2290), fan(0x33, "GPU fan", 5100, 2610)],
  sensors: [
    { id: 1, label: "CPU", celsius: 71 },
    { id: 6, label: "GPU", celsius: 58 },
  ],
  thermal_profiles: [
    { id: 0xa3, name: "Quiet" },
    { id: 0xa2, name: "Cool" },
    { id: 0xa0, name: "Balanced" },
    { id: 0xa1, name: "Performance" },
    { id: 0xa4, name: "Max" },
    { id: 0x00, name: "Custom" },
  ],
  thermal_profile: 0xa0,
  gmode: 0,
  gmode_held: false,
  failsafe: false,
  in_control: false,
  kill: { active: false, kills: 0, agents: ["AWCC.SCSubAgent.exe", "AWPerformance.UCSubAgent.exe"], services: ["DellTechHub"] },
  turbo: { off: false, mode: "normal", original: "Aggressive" },
  lighting: [], // see relight
  settings: {
    desktop: {
      fans: {},
      lighting: {
        brightness: 80,
        effect: { kind: "static", speed: "medium", color2: null },
        colors: {
          [`${LIGHTS.key}/0`]: "#1fd3e6", [`${LIGHTS.key}/1`]: "#1fd3e6", [`${LIGHTS.key}/2`]: "#e9fbfd", [`${LIGHTS.key}/3`]: "#1fd3e6",
          [`${LIGHTS.key}/4`]: "#0b8fa3", [`${LIGHTS.key}/5`]: "#1fd3e6", [`${LIGHTS.key}/6`]: "#1fd3e6", [`${LIGHTS.key}/7`]: "#0b8fa3",
        },
      },
      turbo_off: false,
      preset: null,
    },
    games: {
      "steam:1091500": { enabled: true, thermal: null, fans: { "50": { mode: "fixed", target: 80, curve: [], sensor: null } }, lighting: { brightness: 100, effect: { kind: "breathing", speed: "medium", color2: null }, colors: { [`${LIGHTS.key}/4`]: "#f2e14c", [`${LIGHTS.key}/5`]: "#f2e14c", [`${LIGHTS.key}/6`]: "#f2e14c", [`${LIGHTS.key}/7`]: "#f2e14c" } }, turbo: null },
      "*": { enabled: true, thermal: 0xa1, fans: null, lighting: null, turbo: "aggressive" },
    },
    manual_games: [],
    hidden_games: [],
    light_meta: {},
    extra_lights: {},
    light_setup_done: [],
    kill_awcc: false,
    close_to_tray: true,
    brightness_key: 0x81,
    shortcuts: {},
    themes: [],
    lit_before: {},
    start_with_windows: false,
    follow_battery_saver: true,
  },
  games: [
    { id: "steam:1091500", name: "Cyberpunk 2077", source: "Steam", dir: "D:\\SteamLibrary\\steamapps\\common\\Cyberpunk 2077", exe: null, has_image: false, art: null },
    { id: "steam:570", name: "Dota 2", source: "Steam", dir: "C:\\Program Files (x86)\\Steam\\steamapps\\common\\dota 2 beta", exe: null, has_image: false, art: null },
    { id: "epic:Fortnite", name: "Fortnite", source: "Epic Games", dir: "C:\\Program Files\\Epic Games\\Fortnite", exe: null, has_image: false, art: null },
    { id: "steam:1245620", name: "Elden Ring", source: "Steam", dir: "D:\\SteamLibrary\\steamapps\\common\\ELDEN RING", exe: null, has_image: false, art: null },
    { id: "xbox:forza horizon 5", name: "Forza Horizon 5", source: "Xbox", dir: "C:\\XboxGames\\Forza Horizon 5\\Content", exe: null, has_image: false, art: null },
    { id: "riot:valorant", name: "VALORANT", source: "Riot Games", dir: "C:\\Riot Games\\VALORANT", exe: null, has_image: false, art: null },
  ],
  running_game: null,
  active_profile: "desktop",
  overrides: { preset: null, fans: false, lighting: false, turbo: false, saver: false },
  recording_key: false,
  recording_shortcut: null,
  shortcut_keys: {},
  theme_over: null,
  brightness_key_name: "F18",
  activity: [],
};

const log = (m: string) => {
  s.activity = [[now(), m] as [number, string], ...s.activity].slice(0, 40);
};
log("Simulator: 2 fans, 2 sensors, 6 thermal profiles");
log("Game library: 6 games found");

let flashing: number | null = null;
let flashTimer: number | undefined;
const relight = () => { s.lighting = [resolveDevice(LIGHTS, s.settings, flashing)]; };
relight();

const listeners = new Set<(s: Snapshot) => void>();
const emit = () => {
  const copy = structuredClone(s);
  listeners.forEach((f) => f(copy));
};

const KEY_NAMES: Record<number, string> = {
  0x08: "Backspace", 0x09: "Tab", 0x0d: "Enter", 0x13: "Pause", 0x20: "Space", 0x21: "Page Up", 0x22: "Page Down", 0x23: "End", 0x24: "Home",
  0x25: "Left", 0x26: "Up", 0x27: "Right", 0x28: "Down", 0x2c: "Print Screen", 0x2d: "Insert", 0x2e: "Delete", 0xad: "Mute", 0xae: "Volume down", 0xaf: "Volume up",
};
const keyName = (vk: number) =>
  KEY_NAMES[vk] ? KEY_NAMES[vk] : vk >= 0x70 && vk <= 0x87 ? `F${vk - 0x6f}` : (vk >= 0x30 && vk <= 0x39) || (vk >= 0x41 && vk <= 0x5a) ? String.fromCharCode(vk) : vk === 0x1b ? "Esc" : `Key 0x${vk.toString(16).toUpperCase().padStart(2, "0")}`;

const sensorFor = (id: number) => (id === 0x33 ? 6 : 1);

/** Desktop, then All games, then the running game's own profile (same as the engine). */
let saverOn = false;
function layer() {
  const a = gameLayer();
  if (saverOn && s.settings.follow_battery_saver) {
    if (a.over.preset != null) a.fans = s.settings.desktop.fans;
    a.over.preset = 0xa3; a.over.turbo = false; a.over.saver = true; a.boost = "off";
  }
  return a;
}
function gameLayer() {
  const d = s.settings.desktop;
  const a = { fans: d.fans, boost: (d.turbo_off ? "off" : "normal") as Boost, who: "desktop", over: { preset: null as number | null, fans: false, lighting: false, turbo: false, saver: false } };
  if (!s.running_game) return a;
  for (const key of ["*", s.running_game]) {
    const g = s.settings.games[key];
    if (!g?.enabled) continue;
    if (g.fans) { a.fans = g.fans; a.over.fans = true; a.over.preset = null; }
    else if (g.thermal != null) { a.fans = {}; a.over.fans = false; a.over.preset = g.thermal; }
    if (g.lighting) a.over.lighting = true;
    if (g.turbo != null) { a.boost = g.turbo; a.over.turbo = true; }
    a.who = s.running_game;
  }
  return a;
}

function settingFor(id: number): FanSetting | undefined {
  return layer().fans[String(id)];
}

let presetSaved: number | null = null;
let presetApplied: string | null = null;
function syncPreset() {
  const a = layer();
  s.active_profile = a.who;
  s.overrides = a.over;
  if (s.turbo.mode !== a.boost) log(a.boost === "aggressive" ? "Turbo Boost set to Aggressive" : a.boost === "off" ? "Turbo Boost off" : "Turbo Boost back to normal");
  s.turbo = { ...s.turbo, mode: a.boost, off: a.boost === "off" };
  const want = a.over.preset;
  if (want == null) {
    presetApplied = null;
    if (presetSaved != null) { s.thermal_profile = presetSaved; log(`Thermal preset back to ${s.thermal_profiles.find((p) => p.id === presetSaved)?.name}`); presetSaved = null; }
    return;
  }
  const owner = a.over.saver ? "Battery saver" : s.games.find((g) => g.id === a.who)?.name;
  const key = `${owner}/${want}`;
  if (presetApplied === key || s.gmode_held) return;
  presetSaved ??= s.thermal_profile === 0 ? 0xa0 : s.thermal_profile; // the engine releases Custom first
  presetApplied = key;
  s.thermal_profile = want;
  log(`${owner}: thermal preset ${s.thermal_profiles.find((p) => p.id === want)?.name}`);
}

/** Who holds the fans: G-Mode from its shortcut, then manual fans, then the BIOS */
function syncFans() {
  const manual = !s.gmode_held && s.fans.some((f) => (settingFor(f.id)?.mode ?? "bios") !== "bios");
  s.in_control = manual;
  if (manual) s.thermal_profile = 0;
  else if (s.thermal_profile === 0) s.thermal_profile = 0xa0;
}

const label = (id: string) => actionLabel(id, s.thermal_profiles);
const chordKeys = (c: Chord) => [c.ctrl && "Ctrl", c.alt && "Alt", c.shift && "Shift", c.win && "Win", keyName(c.vk)].filter((k): k is string => !!k);

// Recording: the command settles when the key is in, as in the engine
let recorder: { done: () => void; fail: (e: string) => void; timer: number } | null = null;
function stopRecording() {
  if (recorder) window.clearTimeout(recorder.timer);
  recorder?.done();
  recorder = null;
  s.recording_key = false;
  s.recording_shortcut = null;
}
const unchanged = () => (s.recording_shortcut ? `shortcut for ${label(s.recording_shortcut)} unchanged` : "brightness key unchanged");
function startRecording(action: string | null): Promise<void> {
  stopRecording();
  return new Promise((done, fail) => {
    s.recording_key = action == null;
    s.recording_shortcut = action;
    recorder = { done, fail, timer: window.setTimeout(() => { log(`No key pressed, ${unchanged()}`); stopRecording(); emit(); }, 15000) };
  });
}
/** Returns why it was refused, if it was */
function setBrightnessKey(c: Chord): string | null {
  const problem = brightnessProblem(s.settings, c, chordKeys(c).join("+"), label);
  if (problem) return problem;
  const { vk } = c;
  s.settings.brightness_key = vk;
  s.brightness_key_name = keyName(vk);
  log(`Brightness key set to ${keyName(vk)}`);
  return null;
}
function recordKeys(c: Chord) {
  const action = s.recording_shortcut;
  const name = chordKeys(c).join("+");
  const problem = action == null ? setBrightnessKey(c) : chordProblem(s.settings, action, c, name, label);
  if (action != null && !problem) {
    s.settings.shortcuts[action] = c;
    s.shortcut_keys[action] = chordKeys(c);
    log(`Shortcut for ${label(action)} set to ${name}`);
  }
  if (problem) recorder?.fail(problem);
  stopRecording();
}

let themeOver: LightingSetting | null = null;
let themeLast: string | null = null;
/** Lighting in use: the running game's own, else All games', else Desktop */
function shownLighting(): { key: string; l: LightingSetting } {
  const key = s.running_game ? [s.running_game, "*"].find((k) => s.settings.games[k]?.enabled && s.settings.games[k].lighting) : undefined;
  return key ? { key, l: s.settings.games[key].lighting! } : { key: "desktop", l: s.settings.desktop.lighting };
}
function setBrightness(f: (now: number, before: number | undefined) => number) {
  const { key, l } = shownLighting();
  const next = f(l.brightness, s.settings.lit_before[key]);
  if (next === l.brightness) return;
  if (next === 0) s.settings.lit_before[key] = l.brightness;
  l.brightness = next;
  log(`Lighting brightness ${next}%`);
}
function endThemeOver() {
  themeOver = null;
  s.theme_over = null;
}
function applyTheme(name: string) {
  const t = s.settings.themes.find((x) => x.name === name);
  if (!t) throw "That theme no longer exists";
  const look = structuredClone(t.lighting);
  if (shownLighting().key !== "desktop") {
    themeOver = look;
    s.theme_over = name;
  } else {
    s.settings.desktop.lighting = { ...look, brightness: s.settings.desktop.lighting.brightness };
  }
  themeLast = name;
  log(`Lighting theme ${name}`);
}

function toggleGmode() {
  if (s.gmode == null) return log("This machine has no G-Mode, so its shortcut does nothing");
  s.gmode_held = !s.gmode_held;
  s.gmode = s.gmode_held ? 1 : 0;
  log(s.gmode_held ? "G-Mode on, until its shortcut is pressed again" : "G-Mode off");
  syncPreset();
  syncFans();
}

function runAction(id: string) {
  if (id === "gmode") toggleGmode();
  else if (id === "preset_next") {
    const list = selectablePresets(s.thermal_profiles);
    const next = list[(list.findIndex((p) => p.id === s.thermal_profile) + 1) % list.length];
    mock.invoke("set_thermal_profile", { id: next.id });
  } else if (id.startsWith("preset:")) mock.invoke("set_thermal_profile", { id: Number(id.slice(7)) });
  else if (id === "fans_bios") mock.invoke("restore_bios");
  else if (id === "turbo_toggle") mock.invoke("set_turbo_off", { off: !s.settings.desktop.turbo_off });
  else if (id === "lights_toggle") setBrightness((b, before) => (b > 0 ? 0 : before || 100));
  else if (id === "brightness_up") setBrightness((b) => Math.min(100, b + 25));
  else if (id === "brightness_down") setBrightness((b) => Math.max(0, b - 25));
  else if (id === "theme_next") {
    const next = nextTheme(s.settings.themes, themeOver ?? shownLighting().l, themeLast);
    if (!next) throw "No lighting themes saved yet";
    applyTheme(next.name);
  } else if (id.startsWith("theme:")) applyTheme(id.slice(6));
}

let t = 0;
setInterval(() => {
  t++;
  s.sensors[0].celsius = Math.round(68 + 6 * Math.sin(t / 9) + Math.random() * 2);
  s.sensors[1].celsius = Math.round(56 + 4 * Math.sin(t / 13) + Math.random() * 2);
  syncPreset();
  syncFans();
  for (const f of s.fans) {
    const set = s.gmode_held ? undefined : settingFor(f.id);
    const temp = s.sensors.find((x) => x.id === (set?.sensor ?? sensorFor(f.id)))!.celsius;
    const bios = s.gmode === 1 ? f.max : temp > 60 ? f.max * 0.47 : 1500;
    let goal: number | null = null;
    if (set && set.mode !== "bios") {
      const pct = set.mode === "fixed" ? set.target : curveAt(set.curve, temp);
      goal = Math.round((f.max * pct) / 100);
    }
    const aim = goal ?? bios;
    f.rpm = Math.round(f.rpm + (aim - f.rpm) * 0.35 + (Math.random() - 0.5) * 30);
    f.goal = goal;
    f.boost = goal ? Math.max(0, Math.min(255, Math.round(((goal - 1500) / (f.max - 1500)) * 255))) : 0;
    f.status = goal == null ? "bios" : Math.abs(f.rpm - goal) / f.max < 0.04 ? "locked" : "tracking";
    f.history = [...f.history.slice(1), [f.rpm, goal]];
  }
  emit();
}, 1000);

export const mock = {
  subscribe(fn: (s: Snapshot) => void) {
    listeners.add(fn);
    return () => listeners.delete(fn);
  },
  invoke(cmd: string, a: Record<string, any> = {}): unknown {
    switch (cmd) {
      case "snapshot":
        return structuredClone(s);
      case "set_fan":
        s.settings.desktop.fans[String(a.id)] = a.setting;
        break;
      case "set_thermal_profile":
        if (s.gmode_held) throw "Turn G-Mode off with its shortcut first";
        if (s.in_control) throw "Set every fan back to BIOS before choosing a thermal profile";
        s.thermal_profile = a.id;
        log(`Thermal profile: ${s.thermal_profiles.find((p) => p.id === a.id)?.name}`);
        break;
      case "restore_bios":
        for (const k of Object.keys(s.settings.desktop.fans)) s.settings.desktop.fans[k].mode = "bios";
        log(s.gmode_held
          ? "All fans set to BIOS control, but G-Mode runs them until its shortcut is pressed again"
          : layer().over.fans
            ? `All fans set to BIOS control for Desktop, but ${s.games.find((g) => g.id === s.running_game)?.name ?? "the running game"} sets them until it closes`
            : "All fans set to BIOS control");
        break;
      case "set_kill_switch":
        s.kill.active = a.on;
        s.settings.kill_awcc = a.on;
        if (a.on) {
          s.kill.kills += s.kill.agents.length;
          s.kill.agents = [];
        } else s.kill.agents = ["AWCC.SCSubAgent.exe", "AWPerformance.UCSubAgent.exe"];
        log(a.on ? "Kill switch on: Alienware Command Center stopped and blocked" : "Kill switch off: Alienware Command Center restored");
        break;
      case "set_turbo_off":
        s.settings.desktop.turbo_off = a.off;
        syncPreset();
        log(a.off ? "Turbo Boost off: the CPU stays at its base clock" : "Turbo Boost back on (Aggressive)");
        break;
      case "set_lighting":
        s.settings.desktop.lighting = a.setting;
        break;
      case "set_light_meta":
        s.settings.light_meta[a.key] = editMeta(s.settings.light_meta[a.key], a.meta);
        relight();
        break;
      case "add_light": {
        const ids = (s.settings.extra_lights[a.device] ??= []);
        if (!ids.includes(a.id)) ids.push(a.id);
        relight();
        break;
      }
      case "identify_light":
        window.clearTimeout(flashTimer);
        flashing = a.id;
        relight();
        flashTimer = window.setTimeout(() => { flashing = null; relight(); emit(); }, 2000);
        break;
      case "save_light_setup":
        saveSetup(s.settings, a.device, a.lights);
        window.clearTimeout(flashTimer);
        flashing = null;
        relight();
        log(`Light setup saved for ${a.device}`);
        break;
      case "set_game_profile": {
        const was = shownLighting();
        s.settings.games[a.id] = a.profile;
        const is = shownLighting();
        if ((was.key === "desktop") !== (is.key === "desktop") || !sameLook(was.l, is.l) || was.l.brightness !== is.l.brightness) endThemeOver();
        break;
      }
      case "add_game": {
        const name = String(a.exe).split("\\").pop()!.replace(/\.exe$/i, "");
        s.games = [...s.games, { id: `manual:${a.exe}`, name, source: "Added by you", dir: String(a.exe).replace(/\\[^\\]+$/, ""), exe: a.exe, has_image: false, art: null }];
        break;
      }
      case "hide_game":
        s.settings.hidden_games = a.hide ? [...s.settings.hidden_games, a.id] : s.settings.hidden_games.filter((h) => h !== a.id);
        break;
      case "rescan_games":
        log(`Game library: ${s.games.length} games found`);
        break;
      case "record_key":
        if (a.on) {
          const p = startRecording(null);
          setTimeout(emit, 0);
          return p;
        }
        stopRecording();
        break;
      case "record_shortcut":
        if (a.action != null) {
          const p = startRecording(a.action);
          setTimeout(emit, 0);
          return p;
        }
        stopRecording();
        break;
      case "clear_shortcut":
        if (s.settings.shortcuts[a.action]) {
          delete s.settings.shortcuts[a.action];
          delete s.shortcut_keys[a.action];
          log(`Shortcut for ${label(a.action)} removed`);
          if (a.action === "gmode" && s.gmode_held) toggleGmode();
        }
        break;
      case "save_theme": {
        const name = String(a.name).trim();
        if (!name) throw "Give the theme a name";
        if ([...name].length > 40) throw "Theme names can have up to 40 characters";
        const lighting = structuredClone(s.settings.desktop.lighting);
        const old = s.settings.themes.find((x) => x.name.toLowerCase() === name.toLowerCase());
        if (old) old.lighting = lighting;
        else s.settings.themes.push({ name, lighting });
        themeLast = old?.name ?? name;
        log(`Lighting theme ${themeLast} saved`);
        break;
      }
      case "delete_theme": {
        const id = themeAction(a.name);
        if (!s.settings.themes.some((x) => x.name === a.name)) throw "That theme no longer exists";
        s.settings.themes = s.settings.themes.filter((x) => x.name !== a.name);
        delete s.settings.shortcuts[id];
        delete s.shortcut_keys[id];
        if (s.recording_shortcut === id) stopRecording();
        log(`Lighting theme ${a.name} deleted`);
        break;
      }
      case "apply_theme":
        applyTheme(a.name);
        break;
      case "follow_battery_saver":
        s.settings.follow_battery_saver = a.on;
        break;
      case "set_brightness_key": {
        stopRecording();
        const problem = setBrightnessKey({ vk: a.vk, ctrl: false, alt: false, shift: false, win: false });
        if (problem) throw problem;
        break;
      }
      case "set_app_options":
        s.settings.close_to_tray = a.closeToTray;
        s.settings.start_with_windows = a.startWithWindows;
        break;
      case "game_image":
        return null;
    }
    syncPreset();
    setTimeout(emit, 0);
    return undefined;
  },
  /** Dev helper: pretend a key was pressed (same rules as the engine), e.g. key(0x51, { ctrl: true, alt: true }) for Ctrl+Alt+Q. */
  key(vk: number, mods: Partial<Omit<Chord, "vk">> = {}) {
    const c: Chord = { vk, ctrl: false, alt: false, shift: false, win: false, ...mods };
    if (isModifier(vk)) return;
    if (recorder) {
      if (cancelsRecording(c)) { log(`Recording cancelled, ${unchanged()}`); stopRecording(); }
      else recordKeys(c);
    } else if (isBrightness(s.settings, c)) {
      setBrightness((b) => [50, 100].find((x) => x > b) ?? 0);
    } else {
      const id = actionFor(s.settings, c);
      if (!id) return;
      try { runAction(id); } catch (e) { log(`Shortcut did nothing. ${e}`); }
    }
    emit();
  },
  /** Dev helper: pretend the window lost the focus or went to the tray. */
  leave() {
    if (!recorder) return;
    log(`Recording cancelled, ${unchanged()}`);
    stopRecording();
    emit();
  },
  /** Dev helper: pretend Windows battery saver was switched. */
  saver(on: boolean) {
    saverOn = on;
    syncPreset();
    emit();
  },
  /** Dev helper: pretend a game started. */
  run(id: string | null) {
    if (id !== s.running_game) endThemeOver();
    s.running_game = id;
    syncPreset();
    emit();
  },
};

(window as any).__alienPanelMock = mock;
