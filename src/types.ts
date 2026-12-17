export type FanMode = "bios" | "fixed" | "curve";
export type FanStatus = "bios" | "locked" | "tracking" | "floor" | "ceiling" | "minimum";

export interface FanSetting {
  mode: FanMode;
  target: number;
  curve: [number, number][];
  sensor: number | null;
}

export interface FanState {
  id: number;
  label: string;
  max: number;
  rpm: number;
  boost: number;
  goal: number | null;
  status: FanStatus;
  overrides: number;
  history: [number, number | null][];
}

export interface SensorState {
  id: number;
  label: string;
  celsius: number;
}

export type EffectKind = "static" | "breathing" | "cycle" | "morph" | "wave";
export type Speed = "slow" | "medium" | "fast";

export interface Effect {
  kind: EffectKind;
  speed: Speed;
  /** Morph target; white when null */
  color2: string | null;
}

export interface LightingSetting {
  brightness: number;
  colors: Record<string, string>;
  effect: Effect;
}

export interface Profile {
  fans: Record<string, FanSetting>;
  lighting: LightingSetting;
  turbo_off: boolean;
  /** Thermal preset the user picked, set again at every start */
  preset: number | null;
}

export type Boost = "normal" | "off" | "aggressive";

export interface GameProfile {
  enabled: boolean;
  /** Thermal preset id used while the game runs; null = as the layer below */
  thermal: number | null;
  fans: Record<string, FanSetting> | null;
  lighting: LightingSetting | null;
  /** Turbo Boost mode while the game runs; null = as the layer below */
  turbo: Boost | null;
}

/** What a light is, as answered in the light setup; "none" = nothing lit up, so it is hidden */
export type LightRole = "keyboard" | "back" | "head" | "power" | "other" | "none";

export interface LightMeta {
  name: string | null;
  keyboard: boolean | null;
  /** Set by the light setup only */
  role?: LightRole | null;
  position?: number | null;
}

/** One light of a finished light setup */
export interface SetupLight {
  id: number;
  /** null = skipped */
  role: LightRole | null;
  /** null = unchanged */
  name: string | null;
  /** Keyboard zones: place from the left, 0 first */
  position: number | null;
}

/** A key with the modifiers held, as the engine records it */
export interface Chord {
  vk: number;
  ctrl: boolean;
  alt: boolean;
  shift: boolean;
  win: boolean;
}

/** Saved colors and effect; its brightness is never applied */
export interface Theme {
  name: string;
  lighting: LightingSetting;
}

export interface Settings {
  desktop: Profile;
  games: Record<string, GameProfile>;
  manual_games: { id: string; name: string; exe: string }[];
  hidden_games: string[];
  light_meta: Record<string, LightMeta>;
  extra_lights: Record<string, number[]>;
  /** Device keys whose light setup is finished */
  light_setup_done: string[];
  kill_awcc: boolean;
  close_to_tray: boolean;
  start_with_windows: boolean;
  follow_battery_saver: boolean;
  /** Virtual key that steps the lighting brightness; 0x81 (F18) is Fn+F7 on Alienware */
  brightness_key: number;
  /** Action id → key combination */
  shortcuts: Record<string, Chord>;
  themes: Theme[];
  /** Brightness from before the lights were turned off, per profile */
  lit_before: Record<string, number>;
}

export interface Game {
  id: string;
  name: string;
  source: string;
  dir: string;
  exe: string | null;
  has_image: boolean;
  /** cover = wide artwork; logo = square icon, shown fitted and not used as a banner */
  art: "cover" | "logo" | null;
}

export interface LightInfo {
  id: number;
  name: string;
  keyboard: boolean;
  /** The power button: always a steady color, effects leave it alone */
  power?: boolean;
  /** The model's own light map calls it the power button */
  map_power?: boolean;
  /** From the light setup; null = going by map, name and keyboard flag */
  role?: LightRole | null;
  /** Keyboard zones: place from the left, when the light setup recorded it */
  position?: number | null;
  /** Effects leave it on its own color: the power button, or a light that may be it */
  steady?: boolean;
}

export interface DeviceView {
  key: string;
  name: string;
  api: "V4" | "V5" | "V6";
  mapped: boolean;
  lights: LightInfo[];
  /** Lights that lit nothing in the light setup; only a new setup shows them */
  hidden: LightInfo[];
  /** Effects are off here until the light setup is done */
  needs_setup: boolean;
  /** Id of the light flashing right now */
  flashing: number | null;
  /** Browser simulator only: where its numbered lights really are */
  sim_lights?: LightInfo[];
}

export interface Snapshot {
  simulated: boolean;
  elevated: boolean;
  model: string;
  thermal_error: string | null;
  fans: FanState[];
  sensors: SensorState[];
  thermal_profiles: { id: number; name: string }[];
  thermal_profile: number | null;
  gmode: number | null;
  /** G-Mode is on from its shortcut and holds the fans */
  gmode_held: boolean;
  failsafe: boolean;
  in_control: boolean;
  kill: { active: boolean; kills: number; agents: string[]; services: string[] };
  turbo: { off: boolean; mode: Boost; original: string | null };
  lighting: DeviceView[];
  settings: Settings;
  games: Game[];
  running_game: string | null;
  active_profile: string;
  /** What the running game's profiles change right now */
  overrides: { preset: number | null; fans: boolean; lighting: boolean; turbo: boolean; /** Windows battery saver is on and in charge */ saver: boolean };
  recording_key: boolean;
  /** Action whose keys are being recorded */
  recording_shortcut: string | null;
  /** Action id → its keys, one name per keycap */
  shortcut_keys: Record<string, string[]>;
  /** Theme shown over the running game's own lighting */
  theme_over: string | null;
  brightness_key_name: string;
  activity: [number, string][];
}

export const DEFAULT_CURVE: [number, number][] = [
  [40, 25],
  [55, 35],
  [70, 55],
  [80, 75],
  [90, 100],
];

export const defaultFan = (): FanSetting => ({ mode: "bios", target: 50, curve: DEFAULT_CURVE.map((p) => [...p] as [number, number]), sensor: null });

export const lightKey = (device: string, id: number) => `${device}/${id}`;

/** Profile key applied to every library game, like AWCC's Global game profile */
export const ALL_GAMES = "*";

/** F18, what Fn+F7 sends on Alienware laptops */
export const DEFAULT_BRIGHTNESS_KEY = 0x81;
