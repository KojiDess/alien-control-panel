import type { FanSetting, GameProfile, LightingSetting, LightMeta, SetupLight, Snapshot } from "./types";
import { mock } from "./mock";

const inTauri = "__TAURI_INTERNALS__" in window;

async function call<T = void>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (!inTauri) return mock.invoke(cmd, args) as T;
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke<T>(cmd, args);
}

export function subscribe(fn: (s: Snapshot) => void): () => void {
  let stop = () => {};
  call<Snapshot>("snapshot").then(fn);
  if (!inTauri) return mock.subscribe(fn);
  import("@tauri-apps/api/event").then(({ listen }) => {
    listen<Snapshot>("snapshot", (e) => fn(e.payload)).then((un) => (stop = un));
  });
  return () => stop();
}

export const api = {
  setFan: (id: number, setting: FanSetting) => call("set_fan", { id, setting }),
  setThermalProfile: (id: number) => call("set_thermal_profile", { id }),
  restoreBios: () => call("restore_bios"),
  setKillSwitch: (on: boolean) => call("set_kill_switch", { on }),
  setTurboOff: (off: boolean) => call("set_turbo_off", { off }),
  recordKey: (on: boolean) => call("record_key", { on }),
  followBatterySaver: (on: boolean) => call("follow_battery_saver", { on }),
  setBrightnessKey: (vk: number) => call("set_brightness_key", { vk }),
  /** Settles once the keys are in, refused or recording ends; null cancels */
  recordShortcut: (action: string | null) => call("record_shortcut", { action }),
  clearShortcut: (action: string) => call("clear_shortcut", { action }),
  saveTheme: (name: string) => call("save_theme", { name }),
  deleteTheme: (name: string) => call("delete_theme", { name }),
  applyTheme: (name: string) => call("apply_theme", { name }),
  setLighting: (setting: LightingSetting) => call("set_lighting", { setting }),
  setLightMeta: (key: string, meta: LightMeta) => call("set_light_meta", { key, meta }),
  addLight: (device: string, id: number) => call("add_light", { device, id }),
  identifyLight: (device: string, id: number) => call("identify_light", { device, id }),
  saveLightSetup: (device: string, lights: SetupLight[]) => call("save_light_setup", { device, lights }),
  setGameProfile: (id: string, profile: GameProfile) => call("set_game_profile", { id, profile }),
  addGame: (exe: string) => call("add_game", { exe }),
  hideGame: (id: string, hide: boolean) => call("hide_game", { id, hide }),
  rescanGames: () => call("rescan_games"),
  setAppOptions: (closeToTray: boolean, startWithWindows: boolean) => call("set_app_options", { closeToTray, startWithWindows }),
  gameImage: (id: string) => call<string | null>("game_image", { id }),
  pickExe: async (): Promise<string | null> => {
    if (!inTauri) return "C:\\Games\\Hollow Reach\\HollowReach.exe";
    const { open } = await import("@tauri-apps/plugin-dialog");
    const r = await open({ multiple: false, filters: [{ name: "Game", extensions: ["exe"] }] });
    return typeof r === "string" ? r : null;
  },
};
