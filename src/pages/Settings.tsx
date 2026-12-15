import type { Snapshot } from "../types";
import { api } from "../api";
import { Switch, useAct } from "../components/controls";

export function SettingsPage({ snap }: { snap: Snapshot }) {
  const act = useAct();
  const s = snap.settings;
  return (
    <div className="page" style={{ maxWidth: 880 }}>
      <div className="page-head"><div><h1>Settings</h1></div></div>
      <section className="card">
        <div className="option">
          <div className="text">
            <div className="title">Start with Windows</div>
            <div className="desc">Opens in the tray when you sign in, so your fan and lighting settings are back right away</div>
          </div>
          <Switch label="Start with Windows" checked={s.start_with_windows} onChange={(v) => act(api.setAppOptions(s.close_to_tray, v))} />
        </div>
        <div className="option">
          <div className="text">
            <div className="title">Keep running when the window closes</div>
            <div className="desc">Alien Panel has to run for your fan settings to hold. Quit from the tray icon to hand the fans back to the BIOS</div>
          </div>
          <Switch label="Keep running when the window closes" checked={s.close_to_tray} onChange={(v) => act(api.setAppOptions(v, s.start_with_windows))} />
        </div>
      </section>
      <section className="card">
        <div className="card-head"><h2>This machine</h2></div>
        <dl style={{ display: "grid", gridTemplateColumns: "180px 1fr", rowGap: 8, margin: 0 }}>
          <dt className="secondary">Model</dt><dd style={{ margin: 0 }}>{snap.model}</dd>
          <dt className="secondary">Fans</dt><dd style={{ margin: 0 }} className="num">{snap.fans.map((f) => `${f.label} (max ${f.max.toLocaleString("en-US")} rpm)`).join(", ") || "None found"}</dd>
          <dt className="secondary">Lighting</dt><dd style={{ margin: 0 }}>{snap.lighting.map((d) => `${d.name} ${d.key}, AlienFX ${d.api.toLowerCase()}, ${d.lights.length} lights`).join("; ") || "None found"}</dd>
          <dt className="secondary">Mode</dt><dd style={{ margin: 0 }}>{snap.simulated ? "Simulator, no hardware is touched" : snap.elevated ? "Administrator" : "Limited, run as administrator"}</dd>
        </dl>
      </section>
      <p className="hint" style={{ margin: 0 }}>
        Alien Control Panel 0.1.0 · Open source, MIT license · Not affiliated with Dell or Alienware. Fan and lighting control use the same interfaces as Alienware Command Center, at your own risk
      </p>
    </div>
  );
}
