// Same maths as src-tauri/src/lighting/effects.rs, so the preview animates like the lights do.
import type { DeviceView, LightingSetting } from "./types";
import { lightKey } from "./types.ts"; // with extension: the tests run in Node

const PERIOD = { slow: 6000, medium: 3000, fast: 1500 } as const;

type Rgb = [number, number, number];
const parse = (h: string | null | undefined): Rgb | null =>
  h && /^#[0-9a-f]{6}$/i.test(h) ? [1, 3, 5].map((i) => parseInt(h.slice(i, i + 2), 16)) as Rgb : null;
const hex = (c: Rgb) => "#" + c.map((v) => Math.round(Math.min(255, Math.max(0, v))).toString(16).padStart(2, "0")).join("");
const hue = (h: number): Rgb => {
  const x6 = (((h % 1) + 1) % 1) * 6;
  const x = 1 - Math.abs((x6 % 2) - 1);
  const t: Rgb[] = [[1, x, 0], [x, 1, 0], [0, 1, x], [0, x, 1], [x, 0, 1], [1, 0, x]];
  return t[Math.min(5, Math.floor(x6))].map((v) => v * 255) as Rgb;
};

export const animated = (s: LightingSetting) => (s.effect?.kind ?? "static") !== "static";

/** Lights that effects animate, in travel order: keyboard zones left to right as placed in the light
 *  setup (else by id), then the rest by id, never a steady light. Same as `travel_order` in
 *  src-tauri/src/lighting/mod.rs; both are tested against tests/light-order.json */
export function lightOrder(devices: DeviceView[]): string[] {
  return devices
    .flatMap((d) => d.lights.filter((l) => !l.power && !l.steady).map((l) => ({ k: lightKey(d.key, l.id), kb: l.keyboard, pos: l.position ?? 255, id: l.id })))
    .sort((a, b) => Number(!a.kb) - Number(!b.kb) || a.pos - b.pos || a.id - b.id || (a.k < b.k ? -1 : 1))
    .map((x) => x.k);
}

/** Colors of an animated setting at time t (ms) */
export function frameColors(s: LightingSetting, order: string[], t: number): Record<string, string> {
  if (!animated(s)) return s.colors;
  const period = PERIOD[s.effect.speed] ?? PERIOD.medium;
  const p = (t % period) / period;
  const wave = (1 + Math.cos(2 * Math.PI * p)) / 2; // 1 → 0 → 1
  const out: Record<string, string> = { ...s.colors }; // lights outside the order keep their color
  order.forEach((key, i) => {
    const own = parse(s.colors[key]);
    let c: Rgb | null = null;
    switch (s.effect.kind) {
      case "breathing": c = own && (own.map((v) => v * (0.1 + 0.9 * wave)) as Rgb); break;
      case "morph": {
        const to = parse(s.effect.color2) ?? [255, 255, 255];
        c = own && (own.map((v, j) => v + (to[j] - v) * (1 - wave)) as Rgb);
        break;
      }
      case "cycle": c = hue(p); break;
      case "wave": c = hue(p - i / Math.max(1, order.length)); break;
    }
    if (c) out[key] = hex(c);
    else delete out[key];
  });
  return out;
}
