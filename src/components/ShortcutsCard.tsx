import { useEffect } from "react";
import type { Snapshot } from "../types";
import { api } from "../api";
import { actionLabel, selectablePresets, themeAction } from "../shortcuts";
import { useAct } from "./controls";

function Row({ snap, id, hint }: { snap: Snapshot; id: string; hint?: string }) {
  const act = useAct();
  const label = actionLabel(id, snap.thermal_profiles);
  const keys = snap.shortcut_keys[id];
  const recording = snap.recording_shortcut === id;
  return (
    <div className="shortcut-row">
      <div className="text">
        <div className="name">{label}</div>
        {hint && <div className="hint">{hint}</div>}
      </div>
      <div className="keys" role="status">
        {recording ? <span className="secondary">Press the keys you want, or Esc to cancel</span> : keys?.map((k, i) => <kbd key={i} className="keycap">{k}</kbd>)}
      </div>
      <div className="inline">
        {keys && !recording && (
          <button className="btn small ghost" aria-label={`Clear the shortcut for ${label}`} onClick={() => act(api.clearShortcut(id))}>Clear</button>
        )}
        {/* One button for both states, so it keeps the focus */}
        <button
          className="btn small" aria-label={recording ? undefined : `${keys ? "Change" : "Set"} the shortcut for ${label}`}
          onClick={() => act(api.recordShortcut(recording ? null : id))}
        >
          {recording ? "Cancel" : keys ? "Change" : "Set"}
        </button>
      </div>
    </div>
  );
}

export function ShortcutsCard({ snap }: { snap: Snapshot }) {
  // The recorded keys must not also press a button or reload this window
  const recording = snap.recording_shortcut != null;
  useEffect(() => {
    if (!recording) return;
    const swallow = (e: KeyboardEvent) => { e.preventDefault(); e.stopPropagation(); };
    window.addEventListener("keydown", swallow, true);
    window.addEventListener("keyup", swallow, true);
    return () => {
      window.removeEventListener("keydown", swallow, true);
      window.removeEventListener("keyup", swallow, true);
    };
  }, [recording]);

  const gmodeHint = snap.gmode == null
    ? "This machine has no G-Mode"
    : "Full fan speed until you press it again. Alien Panel doesn't know your laptop's own G-Mode key, so press Set and then that key, or any other";
  return (
    <section className="card">
      <div className="card-head"><h2>Shortcuts</h2></div>
      <p className="hint" style={{ margin: "-8px 0 16px" }}>They work in every program, games included, and the program still gets the key. Letters, digits and other typing keys need Ctrl, Alt or Win</p>
      <h3 className="section-label">Fans and power</h3>
      <div className="shortcut-list">
        <Row snap={snap} id="gmode" hint={gmodeHint} />
        <Row snap={snap} id="preset_next" />
        {selectablePresets(snap.thermal_profiles).map((p) => <Row key={p.id} snap={snap} id={`preset:${p.id}`} />)}
        <Row snap={snap} id="fans_bios" />
        <Row snap={snap} id="turbo_toggle" />
      </div>
      <h3 className="section-label" style={{ marginTop: 20 }}>Lighting</h3>
      <div className="shortcut-list">
        <Row snap={snap} id="lights_toggle" />
        <Row snap={snap} id="brightness_up" />
        <Row snap={snap} id="brightness_down" />
        <Row snap={snap} id="theme_next" hint={snap.settings.themes.length ? undefined : "Save themes on the Lighting page first"} />
        {snap.settings.themes.map((t) => <Row key={t.name} snap={snap} id={themeAction(t.name)} />)}
      </div>
    </section>
  );
}
