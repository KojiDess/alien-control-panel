// What each light is: its role, its name, and the result of the light setup. No UI in here.
import type { DeviceView, LightInfo, LightRole, SetupLight } from "./types";
import { lightKey } from "./types.ts";

export const ROLES: { value: LightRole; label: string }[] = [
  { value: "keyboard", label: "Keyboard" },
  { value: "back", label: "Back light" },
  { value: "head", label: "Alien head" },
  { value: "power", label: "Power button" },
  { value: "other", label: "Something else" },
  { value: "none", label: "Nothing" },
];

/** Back lighting: the rear lights plus the alien head on the lid, by role from the light setup,
 *  else by name ("Back …", "Rear …", "Alien head", "Logo", "Lid …") */
export const isBackLight = (l: LightInfo) =>
  l.role ? l.role === "back" || l.role === "head" : !l.keyboard && /\b(back|rear|lid|logo)\b|alien\s*head/i.test(l.name);

/** The role from the light setup, else what the map, the name and the keyboard flag suggest; null = unknown */
export function roleOf(l: LightInfo): LightRole | null {
  if (l.role) return l.role;
  if (l.power) return "power";
  if (l.keyboard) return "keyboard";
  if (/\blogo\b|alien\s*head/i.test(l.name)) return "head";
  return isBackLight(l) ? "back" : null;
}

export const isPowerName = (name: string) => name.toLowerCase().includes("power");

/** Why effects leave a light alone although the answer isn't "Power button": the model's map or
 *  the name calls it the power button, and animating the real one glitches */
export const steadyAnyway = (l: LightInfo, role: LightRole | null, name: string): "map" | "name" | null =>
  role === "power" || role === "none" ? null : l.map_power ? "map" : isPowerName(name) ? "name" : null;

/** Every light of a device by id, the ones hidden as unused included */
export const everyLight = (d: DeviceView): LightInfo[] => [...d.lights, ...d.hidden].sort((a, b) => a.id - b.id);

export type Side = "left" | "right" | null;
export interface Answer {
  role: LightRole | null;
  /** Back lights only; null = the middle or the whole back */
  side: Side;
}
export type Answers = Record<number, Answer>;

/** What is known before the setup starts, so a light can be skipped without losing it */
export const firstAnswers = (lights: LightInfo[]): Answers =>
  Object.fromEntries(lights.map((l) => [l.id, { role: roleOf(l), side: (/\b(left|right)\b/i.exec(l.name)?.[1].toLowerCase() ?? null) as Side }]));

/** Keyboard zones left to right: the order so far, then newly found zones by saved place or id */
export function zoneOrder(lights: LightInfo[], answers: Answers, prev: number[]): number[] {
  const zones = lights.filter((l) => answers[l.id]?.role === "keyboard").sort((a, b) => (a.position ?? 255) - (b.position ?? 255) || a.id - b.id);
  const kept = prev.filter((id) => zones.some((l) => l.id === id));
  return [...kept, ...zones.map((l) => l.id).filter((id) => !kept.includes(id))];
}

const ZONES: Record<number, string[]> = {
  1: ["Keyboard"],
  2: ["Keyboard left", "Keyboard right"],
  3: ["Keyboard left", "Keyboard center", "Keyboard right"],
  4: ["Keyboard left", "Keyboard center-left", "Keyboard center-right", "Keyboard right"],
};
const zoneName = (i: number, n: number) => ZONES[n]?.[i] ?? `Keyboard zone ${i + 1}`;

/** Names the app gives lights. Anything else was typed by the user and is kept */
export const isAutoName = (n: string) =>
  /^(light \d+|keyboard( (left|right|center|center-left|center-right|zone \d+))?( \d+)?|back (left|right|light)( \d+)?|power button( \d+)?|alien head( \d+)?)$/i.test(n.trim());

/** A name per light id from the answers */
export function suggestNames(lights: LightInfo[], answers: Answers, order: number[]): Record<number, string> {
  const out: Record<number, string> = {};
  const used = new Set<string>();
  const keep = (l: LightInfo) => !isAutoName(l.name) || !answers[l.id]?.role;
  for (const l of lights.filter(keep)) used.add((out[l.id] = l.name).toLowerCase());
  for (const l of lights.filter((x) => !keep(x))) {
    const { role, side } = answers[l.id];
    const base =
      role === "keyboard" ? zoneName(order.indexOf(l.id), order.length)
      : role === "back" ? `Back ${side ?? "light"}`
      : role === "head" ? "Alien head"
      : role === "power" ? "Power button"
      : `Light ${l.id + 1}`;
    let name = base;
    for (let n = 2; used.has(name.toLowerCase()); n++) name = `${base} ${n}`;
    used.add(name.toLowerCase());
    out[l.id] = name;
  }
  return out;
}

/** The finished setup as the engine stores it; a null name means unchanged */
export const setupResult = (lights: LightInfo[], answers: Answers, order: number[], names: Record<number, string>): SetupLight[] =>
  lights.map((l) => {
    const role = answers[l.id]?.role ?? null;
    const name = names[l.id] ?? l.name;
    return { id: l.id, role, name: role === "none" || name === l.name ? null : name, position: role === "keyboard" ? order.indexOf(l.id) : null };
  });

/** Plain text to share, so a model can get a built-in light map */
export function lightListText(model: string, d: DeviceView): string {
  const line = (l: LightInfo) => {
    const role = roleOf(l);
    const place = role === "keyboard" && l.position != null ? ` ${l.position + 1}` : "";
    return `${l.id}: ${role ?? "unknown"}${place}${role === "none" ? "" : `, ${l.name}`}`;
  };
  return [model, `${d.key}, AlienFX ${d.api.toLowerCase()}`, ...everyLight(d).map(line)].join("\n");
}

/** What the preview shows while a light flashes: that light white, the others dark. The browser
 *  simulator also knows where its numbered lights really are */
export function flashView(devices: DeviceView[]): { devices: DeviceView[]; colors: Record<string, string> } | null {
  const d = devices.find((x) => x.flashing != null);
  if (!d) return null;
  const lights = d.sim_lights ?? everyLight(d).map((l) => (l.role === "none" ? { ...l, role: "other" as const } : l));
  return {
    devices: devices.map((x) => (x === d ? { ...x, lights } : x)),
    colors: { [lightKey(d.key, d.flashing!)]: "#ffffff" },
  };
}
