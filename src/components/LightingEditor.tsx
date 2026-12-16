import { useEffect, useMemo, useState } from "react";
import { Crosshair, Info, Keyboard, Lightbulb, Plus } from "lucide-react";
import type { DeviceView, EffectKind, LightingSetting, Settings, Speed } from "../types";
import { animated, frameColors, lightOrder } from "../effects";
import { lightKey } from "../types";
import { flashView, isBackLight } from "../lights";
import { LaptopRender } from "./LaptopRender";
import { LightSetup, ShareLights } from "./LightSetup";
import { Segmented, Slider, Switch, useAct } from "./controls";
import { api } from "../api";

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

export function LightingEditor({ devices, value, onChange, settings, manage, model = "", simulated }: {
  devices: DeviceView[]; value: LightingSetting; onChange: (v: LightingSetting) => void; settings: Settings;
  /** The Lighting page: also rename, flash, add and set up lights */
  manage?: boolean;
  /** For the light setup */
  model?: string; simulated?: boolean;
}) {
  const act = useAct();
  const all = devices.flatMap((d) => d.lights.map((l) => ({ device: d, light: l, key: lightKey(d.key, l.id) })));
  const [picked, setSel] = useState<string | undefined>(all.find((x) => x.light.keyboard)?.key ?? all[0]?.key);
  // The picked light can go away: the light setup hides unused ones.
  const cur = all.find((x) => x.key === picked) ?? all[0];
  const sel = cur?.key;
  const [setupKey, setSetupKey] = useState<string | null>(null);
  const setupDevice = devices.find((d) => d.key === setupKey);
  const waiting = devices.filter((d) => d.needs_setup);
  const effectsOff = waiting.length > 0 && !lightOrder(devices).length;
  const color = sel ? value.colors[sel] : undefined;
  const [newId, setNewId] = useState("");
  const shown = useFrameColors(value, devices);
  const flash = flashView(devices);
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
  const backKeys = all.filter((x) => isBackLight(x.light)).map((x) => x.key);

  const steadyNote =
    effect.kind === "static" ? ""
    : waiting.length ? ". Lights that aren't set up yet keep their own color until the light setup is done"
    : all.some((x) => x.light.steady && !x.light.power) ? ". The power button and lights you haven't identified keep their own color"
    : all.some((x) => x.light.power) ? ". The power button keeps its own color"
    : "";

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
          <LaptopRender devices={flash?.devices ?? devices} colors={flash?.colors ?? shown} brightness={flash ? 100 : value.brightness} selected={flash ? undefined : sel} onSelect={setSel} />
        </div>
        {manage && devices.map((d) => d.needs_setup ? (
          <div key={d.key} className="banner" style={{ alignItems: "center" }}>
            <Info size={16} strokeWidth={1.5} />
            <div style={{ flex: 1 }}>
              <strong>The app doesn't know this model's lights yet{devices.length > 1 ? ` (${d.key})` : ""}</strong>
              <div>The light setup flashes each one and asks what it is. Effects stay off until it's done, because the power button glitches when it's animated</div>
            </div>
            <button className="btn primary" onClick={() => setSetupKey(d.key)}>Start light setup</button>
          </div>
        ) : (
          <div key={d.key} className="stack-sm">
            <div className="inline">
              <button className="btn small" onClick={() => setSetupKey(d.key)}>Run light setup</button>
              <span className="hint">Flashes each light and asks what it is{devices.length > 1 ? ` (${d.key})` : ""}</span>
            </div>
            {settings.light_setup_done.includes(d.key) && (
              <details>
                <summary className="secondary" style={{ fontSize: 13, cursor: "pointer" }}>Share your light list</summary>
                <div style={{ marginTop: 8 }}><ShareLights model={model} device={d} /></div>
              </details>
            )}
          </div>
        ))}
        {manage && setupDevice && <LightSetup key={setupDevice.key} device={setupDevice} model={model} simulated={simulated} onClose={() => setSetupKey(null)} />}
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
          <select className="select" aria-label="Effect" aria-describedby="effect-hint" disabled={effectsOff} value={effect.kind} onChange={(e) => setEffect({ kind: e.target.value as EffectKind })}>
            {EFFECTS.map((x) => <option key={x.value} value={x.value}>{x.label}</option>)}
          </select>
          <span id="effect-hint" className="secondary" style={{ fontSize: 13 }}>
            {effectsOff
              ? "Effects are off until the light setup is done. The power button glitches when it's animated, and the app doesn't know yet which light that is"
              : `${EFFECT_HINT[effect.kind]}${steadyNote}`}
          </span>
          {waiting.length > 0 && (manage ? (
            <div><button className="btn small" onClick={() => setSetupKey(waiting[0].key)}>Start light setup</button></div>
          ) : (
            <span className="hint">You can start it on the Lighting page</span>
          ))}
          {effect.kind !== "static" && !effectsOff && (
            <div className="inline" style={{ justifyContent: "space-between", marginTop: 4 }}>
              <span className="secondary" style={{ fontSize: 13 }}>Speed</span>
              <Segmented label="Speed" value={effect.speed} options={SPEEDS} onChange={(speed) => setEffect({ speed })} />
            </div>
          )}
          {effect.kind === "morph" && !effectsOff && (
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
                <button className="btn small" disabled={!backKeys.length} title={backKeys.length ? undefined : "No light is known as a back light or the alien head"} onClick={() => setColors(backKeys, color ?? null)}>
                  <Lightbulb size={14} strokeWidth={1.5} /> Whole back lighting
                </button>
                <button className="btn small" onClick={() => setColors(all.map((x) => x.key), color ?? null)}>Every light</button>
              </div>
            </div>
            {manage && cur.light.role !== "power" && (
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
