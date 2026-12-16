// Shortcut actions and themes. The rules are the ones in src-tauri/src/shortcuts.rs; the
// browser mock uses them in place of the engine.
import type { Chord, LightingSetting, Settings, Snapshot, Theme } from "./types";
import { DEFAULT_BRIGHTNESS_KEY } from "./types.ts";

const FIXED: Record<string, string> = {
  gmode: "G-Mode",
  preset_next: "Next preset",
  fans_bios: "All fans to BIOS",
  turbo_toggle: "Turbo Boost on or off",
  lights_toggle: "Lights on or off",
  brightness_up: "Brightness up",
  brightness_down: "Brightness down",
  theme_next: "Next theme",
};

export const themeAction = (name: string) => `theme:${name}`;

export function actionLabel(id: string, presets: Snapshot["thermal_profiles"]) {
  if (id.startsWith("preset:")) return `${presets.find((p) => String(p.id) === id.slice(7))?.name ?? id.slice(7)} preset`;
  if (id.startsWith("theme:")) return `${id.slice(6)} theme`;
  return FIXED[id] ?? id;
}

/** Presets a shortcut can pick: all but Custom and G-Mode, in the app's order */
export const selectablePresets = (presets: Snapshot["thermal_profiles"]) => presets.filter((p) => p.id !== 0 && p.id !== 0xab);

/** Same colors and effect; brightness is not part of a theme */
export function sameLook(a: LightingSetting, b: LightingSetting) {
  const key = (l: LightingSetting) =>
    JSON.stringify([Object.entries(l.colors).sort(([x], [y]) => (x < y ? -1 : 1)), l.effect.kind, l.effect.speed, l.effect.color2 ?? null]);
  return key(a) === key(b);
}

const sameChord = (a: Chord, b: Chord) => a.vk === b.vk && a.ctrl === b.ctrl && a.alt === b.alt && a.shift === b.shift && a.win === b.win;
const guarded = (c: Chord) => c.ctrl || c.alt || c.win;
const within = (vk: number, ranges: [number, number][]) => ranges.some(([from, to]) => vk >= from && vk <= to);

export const isModifier = (vk: number) => within(vk, [[0x10, 0x12], [0xa0, 0xa5], [0x5b, 0x5c], [0xff, 0xff]]);

const typesText = (vk: number) =>
  within(vk, [
    [0x08, 0x09], [0x0d, 0x0d], [0x14, 0x1a], [0x1c, 0x28], [0x2d, 0x2e], [0x30, 0x39], [0x41, 0x5a], [0x60, 0x6f],
    [0x90, 0x90], [0xba, 0xc2], [0xdb, 0xdf], [0xe2, 0xe2], [0xe5, 0xe5], [0xe7, 0xe7],
  ]);

/** Keys Windows or nearly every program already acts on */
function reserved(c: Chord) {
  const ctrlOnly = c.ctrl && !c.alt && !c.shift && !c.win;
  const altOnly = c.alt && !c.ctrl && !c.win;
  if (c.vk === 0x09) return c.alt || c.win;
  if (c.vk === 0x1b) return altOnly || (c.ctrl && !c.alt && !c.win);
  if (c.vk === 0x73 || within(c.vk, [[0x60, 0x6f]])) return altOnly;
  if (c.vk === 0x44 || c.vk === 0x4c) return c.win && !c.ctrl && !c.alt && !c.shift;
  return ctrlOnly && "ACSVXYZ".includes(String.fromCharCode(c.vk));
}
const reservedText = (name: string) => `${name} already does something in Windows or most programs, pick another`;

/** Esc by itself ends a recording */
export const cancelsRecording = (c: Chord) => c.vk === 0x1b && !guarded(c);

export const isBrightness = (s: Settings, c: Chord) => c.vk === s.brightness_key && (c.vk === DEFAULT_BRIGHTNESS_KEY || !guarded(c));

export const actionFor = (s: Settings, c: Chord) => Object.keys(s.shortcuts).find((id) => sameChord(s.shortcuts[id], c));

/** Why `c` can't run `action`, or null when it can */
export function chordProblem(s: Settings, action: string, c: Chord, name: string, label: (id: string) => string): string | null {
  if (reserved(c)) return reservedText(name);
  if (typesText(c.vk) && !guarded(c)) return "Hold Ctrl, Alt or Win with that key, or it would fire while you type";
  if (isBrightness(s, c)) return `${name} is already the brightness key`;
  const other = Object.keys(s.shortcuts).find((id) => id !== action && sameChord(s.shortcuts[id], c));
  return other ? `${name} is already used by ${label(other)}` : null;
}

/** Why `c` can't be the brightness key, or null when it can. It is stored without its modifiers */
export function brightnessProblem(s: Settings, c: Chord, name: string, label: (id: string) => string): string | null {
  if (reserved(c)) return reservedText(name);
  if (typesText(c.vk) || c.vk === 0x1b) return "That key would change the lights while you type, pick a function key or a special key";
  const other = Object.keys(s.shortcuts).find((id) => s.shortcuts[id].vk === c.vk && (c.vk === DEFAULT_BRIGHTNESS_KEY || !guarded(s.shortcuts[id])));
  return other ? `${name} is already used by ${label(other)}` : null;
}

/** The theme after the one on show: the last one picked if it still shows, else the first that matches */
export function nextTheme(themes: Theme[], shown: LightingSetting, last: string | null): Theme | undefined {
  let at = themes.findIndex((t) => t.name === last && sameLook(t.lighting, shown));
  if (at < 0) at = themes.findIndex((t) => sameLook(t.lighting, shown));
  return themes[(at + 1) % themes.length];
}
