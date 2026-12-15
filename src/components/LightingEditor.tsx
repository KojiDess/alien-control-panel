import { useEffect, useMemo, useState } from "react";
import { Crosshair, Keyboard, Lightbulb, Plus } from "lucide-react";
import type { DeviceView, EffectKind, LightingSetting, Settings, Speed } from "../types";
import { animated, frameColors, lightOrder } from "../effects";
import { lightKey } from "../types";
import { LaptopRender } from "./LaptopRender";
import { Segmented, Slider, Switch, useAct } from "./controls";
import { api } from "../api";

/** Back lighting: the rear lights plus the alien head on the lid, by name ("Back …", "Rear …",
 *  "Alien head", "Logo", "Lid …") in the light maps, or as the user named them on unmapped models */
const isBackLight = (name: string, keyboard: boolean) => !keyboard && /\b(back|rear|lid|logo)\b|alien\s*head/i.test(name);

const EFFECTS: { value: EffectKind; label: string }[] = [
  { value: "static", label: "Static" },
  { value: "breathing", label: "Breathing" },
  { value: "cycle", label: "Color cycle" },
  { value: "morph", label: "Morph" },
  { value: "wave", label: "Rainbow wave" },
];
const SPEEDS: { value: Speed; label: string }[] = [
  { value: "slow", label: "Slow" },
  { value: "medium", label: "Medium" },
  { value: "fast", label: "Fast" },
];
const EFFECT_HINT: Record<EffectKind, string> = {
  static: "Each light keeps its color",
  breathing: "Each light fades in and out in its own color",
  cycle: "Every light moves through the rainbow together, whatever its color",
  morph: "Each light blends between its color and the second color",
  wave: "The rainbow sweeps across the keyboard, then the other lights",
};

/** Colors for the preview: the effect's current frame, redrawn every animation frame */
function useFrameColors(value: LightingSetting, devices: DeviceView[]) {
  const order = useMemo(() => lightOrder(devices), [devices]);
  const [t, setT] = useState(0);
  const moving = animated(value);
  useEffect(() => {
    if (!moving) return;
    let raf = 0;
    const tick = (now: number) => { setT(now); raf = requestAnimationFrame(tick); };
    raf = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(raf);
  }, [moving]);
  return moving ? frameColors(value, order, t) : value.colors;
}

const PALETTE = ["#1fd3e6", "#ffffff", "#ff3b30", "#ff9f0a", "#f2e14c", "#30d158", "#2f6bff", "#bf5af2"];

export function LightingEditor({ devices, value, onChange, settings, manage }: {
  devices: DeviceView[]; value: LightingSetting; onChange: (v: LightingSetting) => void; settings: Settings; manage?: boolean;
}) {
  const act = useAct();
  const all = devices.flatMap((d) => d.lights.map((l) => ({ device: d, light: l, key: lightKey(d.key, l.id) })));
  const [sel, setSel] = useState<string | undefined>(all.find((x) => x.light.keyboard)?.key ?? all[0]?.key);
  const cur = all.find((x) => x.key === sel);
  const color = sel ? value.colors[sel] : undefined;
  const [newId, setNewId] = useState("");
  const shown = useFrameColors(value, devices);
  const effect = value.effect ?? { kind: "static", speed: "medium", color2: null };
  const setEffect = (e: Partial<typeof effect>) => onChange({ ...value, effect: { ...effect, ...e } });

  const setColors = (keys: string[], c: string | null) => {
    const colors = { ...value.colors };
    for (const k of keys) {
      if (c) colors[k] = c;
      else delete colors[k];
    }
    onChange({ ...value, colors });
  };
  const keyboardKeys = all.filter((x) => x.light.keyboard).map((x) => x.key);
  const backKeys = all.filter((x) => isBackLight(x.light.name, x.light.keyboard)).map((x) => x.key);

  if (!devices.length)
    return (
      <div className="card empty">
        <h3>No lighting controller found</h3>
        <p style={{ margin: 0 }}>Alien Panel looks for AlienFX devices (USB vendor 187C, or a Darfon RGB keyboard). Older models with 9 or 12-byte reports are not supported yet</p>
      </div>
    );

  return (
    <div className={`light-layout${manage ? "" : " stacked"}`}>
      <div className="stack">
        <div className="render">
          <LaptopRender devices={devices} colors={shown} brightness={value.brightness} selected={sel} onSelect={setSel} />
        </div>
        {devices.some((d) => !d.mapped) && (
          <p className="hint" style={{ margin: 0 }}>
            This model has no light map yet, so lights are numbered. Use Identify to find each one, then rename it and mark keyboard zones. Name rear lights Back or Rear, and the lid logo Alien head, to use Whole back lighting
          </p>
        )}
      </div>
      <div className="card stack">
        <div className="stack-sm">
          <div className="inline" style={{ justifyContent: "space-between" }}>
            <span className="section-label" style={{ margin: 0 }}>Brightness</span>
            <span className="num secondary">{value.brightness}%</span>
          </div>
          <Slider label="Brightness" value={value.brightness} onChange={(brightness) => onChange({ ...value, brightness })} />
        </div>

        <div className="stack-sm" style={{ borderTop: "1px solid var(--line)", paddingTop: 16 }}>
          <span className="section-label" style={{ margin: 0 }}>Effect</span>
          <select className="select" aria-label="Effect" value={effect.kind} onChange={(e) => setEffect({ kind: e.target.value as EffectKind })}>
            {EFFECTS.map((x) => <option key={x.value} value={x.value}>{x.label}</option>)}
          </select>
          <span className="secondary" style={{ fontSize: 13 }}>{EFFECT_HINT[effect.kind]}{effect.kind !== "static" && all.some((x) => x.light.power) ? ". The power button keeps its own color" : ""}</span>
          {effect.kind !== "static" && (
            <div className="inline" style={{ justifyContent: "space-between", marginTop: 4 }}>
              <span className="secondary" style={{ fontSize: 13 }}>Speed</span>
              <Segmented label="Speed" value={effect.speed} options={SPEEDS} onChange={(speed) => setEffect({ speed })} />
            </div>
          )}
          {effect.kind === "morph" && (
            <div className="stack-sm" style={{ marginTop: 4 }}>
              <span className="secondary" style={{ fontSize: 13 }}>Second color</span>
              <div className="palette">
                {PALETTE.map((c) => (
                  <button key={c} aria-label={`Second color ${c}`} aria-pressed={(effect.color2 ?? "#ffffff").toLowerCase() === c} style={{ background: c }} onClick={() => setEffect({ color2: c })} />
                ))}
              </div>
              <div className="color-input">
                <input type="color" aria-label="Custom second color" value={effect.color2 ?? "#ffffff"} onChange={(e) => setEffect({ color2: e.target.value })} />
                <span className="mono secondary" style={{ flex: 1 }}>{effect.color2 ?? "#ffffff"}</span>
              </div>
            </div>
          )}
        </div>

        {cur && (
          <div className="stack-sm" style={{ borderTop: "1px solid var(--line)", paddingTop: 16 }}>
            <div className="inline" style={{ justifyContent: "space-between" }}>
              {manage ? (
                <input
                  className="input" aria-label="Light name" defaultValue={cur.light.name} key={cur.key} style={{ flex: 1 }}
                  onBlur={(e) => e.target.value !== cur.light.name && act(api.setLightMeta(cur.key, { name: e.target.value, keyboard: cur.light.keyboard }))}
                />
              ) : (
                <span style={{ fontWeight: 500 }}>{cur.light.name}</span>
              )}
              {manage && (
                <button className="btn small" onClick={() => act(api.identifyLight(cur.device.key, cur.light.id))} title="Flash this light">
                  <Crosshair size={14} strokeWidth={1.5} /> Identify
                </button>
              )}
            </div>
            <div className="palette" style={{ marginTop: 8 }}>
              {PALETTE.map((c) => (
                <button key={c} aria-label={c} aria-pressed={color?.toLowerCase() === c} style={{ background: c }} onClick={() => setColors([cur.key], c)} />
              ))}
            </div>
            <div className="color-input" style={{ marginTop: 8 }}>
              <input type="color" aria-label="Custom color" value={color ?? "#000000"} onChange={(e) => setColors([cur.key], e.target.value)} />
              <span className="mono secondary" style={{ flex: 1 }}>{color ?? "off"}</span>
              <button className="btn small ghost" onClick={() => setColors([cur.key], null)}>Turn off</button>
            </div>
            <div className="stack-sm" style={{ marginTop: 8 }}>
              <span className="secondary" style={{ fontSize: 13 }}>{color ? "Use this color on" : "Turn off"}</span>
              <div className="inline" style={{ flexWrap: "wrap" }}>
                <button className="btn small" disabled={!keyboardKeys.length} title={keyboardKeys.length ? undefined : "No light is marked as part of the keyboard"} onClick={() => setColors(keyboardKeys, color ?? null)}>
                  <Keyboard size={14} strokeWidth={1.5} /> Whole keyboard
                </button>
                <button className="btn small" disabled={!backKeys.length} title={backKeys.length ? undefined : "No light is named Back, Rear or Alien head"} onClick={() => setColors(backKeys, color ?? null)}>
                  <Lightbulb size={14} strokeWidth={1.5} /> Whole back lighting
                </button>
                <button className="btn small" onClick={() => setColors(all.map((x) => x.key), color ?? null)}>Every light</button>
              </div>
            </div>
            {manage && (
              <div className="inline" style={{ justifyContent: "space-between", marginTop: 8 }}>
                <span className="secondary" style={{ fontSize: 13 }}>Part of the keyboard</span>
                <Switch label="Part of the keyboard" checked={cur.light.keyboard} onChange={(k) => act(api.setLightMeta(cur.key, { name: settings.light_meta[cur.key]?.name ?? null, keyboard: k }))} />
              </div>
            )}
          </div>
        )}

        <div style={{ borderTop: "1px solid var(--line)", paddingTop: 16 }}>
          <p className="section-label">Lights</p>
          <div className="light-list" role="listbox" aria-label="Lights">
            {all.map((x) => {
              const c = value.colors[x.key];
              return (
                <div key={x.key} className="light-row" role="option" aria-selected={x.key === sel} onClick={() => setSel(x.key)}>
                  <span className={`swatch${c ? "" : " off"}`} style={c ? { background: c } : undefined} />
                  <span>{x.light.name}</span>
                  <span className="mono muted">{devices.length > 1 ? `${x.device.key} · ` : ""}#{x.light.id}</span>
                </div>
              );
            })}
          </div>
          {manage && (
            <form className="inline" style={{ marginTop: 12 }} onSubmit={(e) => {
              e.preventDefault();
              const id = Number(newId);
              if (Number.isInteger(id) && id >= 0 && id < 256) { act(api.addLight(devices[0].key, id)); setNewId(""); }
            }}>
              <input className="input" style={{ width: 96 }} placeholder="Light ID" inputMode="numeric" value={newId} onChange={(e) => setNewId(e.target.value.replace(/\D/g, ""))} aria-label="Light ID to add" />
              <button className="btn small" type="submit" disabled={!newId}><Plus size={14} strokeWidth={1.5} /> Add light</button>
            </form>
          )}
        </div>
      </div>
    </div>
  );
}
