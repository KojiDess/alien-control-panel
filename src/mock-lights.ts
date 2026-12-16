// The lights of the browser simulator: what src-tauri/src/lighting does, for src/mock.ts.
// Open the page with ?unmapped for a model without a light map.
import type { DeviceView, LightInfo, LightMeta, Settings, SetupLight } from "./types";
import { lightKey } from "./types.ts";

const light = (id: number, name: string, more: Partial<LightInfo> = {}): LightInfo => ({ id, name, keyboard: false, ...more });
const device = (key: string, mapped: boolean, lights: LightInfo[]): DeviceView => ({
  key, name: "Lighting controller", api: "V4", mapped, lights, hidden: [], needs_setup: false, flashing: null,
});

export const mappedDevice = () =>
  device("187c:0550", true, [
    light(0, "Back right"),
    light(1, "Back left"),
    light(2, "Power button"),
    light(3, "Alien head"),
    light(4, "Keyboard left", { keyboard: true }),
    light(5, "Keyboard center-left", { keyboard: true }),
    light(6, "Keyboard center-right", { keyboard: true }),
    light(7, "Keyboard right", { keyboard: true }),
  ]);

/** Eight numbered lights; `sim_lights` is where they really are. Id 3 lights up nothing */
export const unmappedDevice = (): DeviceView => ({
  ...device("187c:0551", false, Array.from({ length: 8 }, (_, i) => light(i, `Light ${i + 1}`))),
  sim_lights: [
    light(0, "Alien head"),
    light(1, "Keyboard right", { keyboard: true, position: 2 }),
    light(2, "Power button"),
    light(4, "Keyboard left", { keyboard: true, position: 0 }),
    light(5, "Keyboard center", { keyboard: true, position: 1 }),
    light(6, "Back left"),
    light(7, "Back right"),
  ],
});

/** The device as the engine publishes it: user names, roles and the effects gate applied */
export function resolveDevice(base: DeviceView, s: Settings, flashing: number | null): DeviceView {
  const extra = (s.extra_lights[base.key] ?? []).filter((id) => !base.lights.some((l) => l.id === id)).map((id) => light(id, `Light ${id + 1}`));
  const mayHidePower = !base.mapped && base.api !== "V5";
  const needs_setup = mayHidePower && !s.light_setup_done.includes(base.key);
  const isPower = (n: string) => n.toLowerCase().includes("power");
  const all = [...base.lights, ...extra]
    .map((b) => {
      const m: LightMeta | undefined = s.light_meta[lightKey(base.key, b.id)];
      const l: LightInfo = { ...b, name: m?.name?.trim() ? m.name : b.name, keyboard: m?.keyboard ?? b.keyboard, role: m?.role ?? null };
      l.power = isPower(b.name) || isPower(l.name);
      if (l.role) {
        l.keyboard = l.role === "keyboard";
        l.power = l.role === "power";
      }
      l.position = l.keyboard ? (m?.position ?? null) : null;
      l.steady = l.power || needs_setup || (mayHidePower && !l.role && !l.keyboard);
      return l;
    })
    .sort((a, b) => a.id - b.id);
  return { ...base, lights: all.filter((l) => l.role !== "none"), hidden: all.filter((l) => l.role === "none"), needs_setup, flashing };
}

export function saveSetup(s: Settings, key: string, lights: SetupLight[]) {
  if (!lights.some((l) => l.role && l.role !== "none")) throw "No light was identified, so there is nothing to save";
  for (const l of lights) {
    const old = s.light_meta[lightKey(key, l.id)];
    s.light_meta[lightKey(key, l.id)] = {
      name: l.name == null ? (old?.name ?? null) : l.name.trim() || null,
      keyboard: l.role ? l.role === "keyboard" : (old?.keyboard ?? null),
      role: l.role,
      position: l.position,
    };
  }
  if (!s.light_setup_done.includes(key)) s.light_setup_done.push(key);
}

/** A rename or keyboard switch keeps the role, unless the switch contradicts it */
export function editMeta(old: LightMeta | undefined, m: LightMeta): LightMeta {
  let role = old?.role ?? null;
  let position = old?.position ?? null;
  if (role === "keyboard" && m.keyboard === false) {
    role = "other";
    position = null;
  } else if (role && role !== "power" && m.keyboard) role = "keyboard";
  return { name: m.name, keyboard: m.keyboard, role, position };
}
