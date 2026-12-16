import { useState, type FormEvent } from "react";
import { X } from "lucide-react";
import type { LightingSetting, Settings, Theme } from "../types";
import { api } from "../api";
import { sameLook } from "../shortcuts";
import { useAct } from "./controls";

/** A few of the theme's colors, as hard-edged stripes */
function stripes(t: Theme) {
  const c = [...new Set(Object.values(t.lighting.colors))].slice(0, 4);
  if (!c.length) return undefined;
  return `linear-gradient(135deg, ${c.map((x, i) => `${x} ${(i / c.length) * 100}% ${((i + 1) / c.length) * 100}%`).join(", ")})`;
}

/**
 * Saved lighting themes. `value` is the Desktop look being edited; while a game shows its own
 * colors (`game`), a theme is only lent to the lights until it closes.
 */
export function ThemesBar({ settings, value, game, themeOver, onPicked }: {
  settings: Settings; value: LightingSetting; game?: string; themeOver: string | null; onPicked: (t: Theme) => void;
}) {
  const act = useAct();
  const [name, setName] = useState("");
  const trimmed = name.trim();
  const replaces = settings.themes.some((t) => t.name.toLowerCase() === trimmed.toLowerCase());
  const on = (t: Theme) => (game ? t.name === themeOver : sameLook(t.lighting, value));
  const pick = (t: Theme) => act(api.applyTheme(t.name).then(() => onPicked(t)));
  const save = (e: FormEvent) => {
    e.preventDefault();
    if (trimmed) act(api.saveTheme(trimmed).then(() => setName("")));
  };
  return (
    <section className="card themes-bar">
      <div className="themes">
        <h2>Themes</h2>
        {settings.themes.map((t) => (
          <div key={t.name} className="theme-chip" data-on={on(t)}>
            <button type="button" aria-pressed={on(t)} onClick={() => pick(t)}>
              <span className={`swatch${stripes(t) ? "" : " off"}`} style={{ background: stripes(t) }} />
              <span className="name">{t.name}</span>
            </button>
            <button type="button" className="remove" aria-label={`Delete the theme ${t.name}`} title="Delete theme" onClick={() => act(api.deleteTheme(t.name))}>
              <X size={14} strokeWidth={1.5} />
            </button>
          </div>
        ))}
        {!settings.themes.length && <span className="hint">Save the colors and effect below to switch back to them later, also with a shortcut</span>}
      </div>
      <form className="inline" onSubmit={save}>
        <input className="input" value={name} maxLength={40} placeholder="Theme name" aria-label="Theme name" onChange={(e) => setName(e.target.value)} />
        <button className="btn" type="submit" disabled={!trimmed}>{trimmed && replaces ? "Replace theme" : "Save theme"}</button>
      </form>
      {game && <p className="hint">{game} shows its own colors, so a theme lasts until it closes and changes neither its colors nor these</p>}
    </section>
  );
}
