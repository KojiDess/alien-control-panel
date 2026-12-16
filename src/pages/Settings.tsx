import type { Snapshot } from "../types";
import { DEFAULT_BRIGHTNESS_KEY } from "../types";
import { api } from "../api";
import { useEffect, useState } from "react";
import { RefreshCw } from "lucide-react";
import { Switch, useAct } from "../components/controls";
import { ShortcutsCard } from "../components/ShortcutsCard";
import { useUpdates } from "../components/UpdateDialog";
import { appVersion } from "../updater";

export function SettingsPage({ snap }: { snap: Snapshot }) {
  const act = useAct();
  const s = snap.settings;
  const { checkNow, checking } = useUpdates();
  const [version, setVersion] = useState("");
  useEffect(() => { appVersion().then(setVersion); }, []);
  // Leaving the page stops a key recording, so a later keystroke elsewhere can't become the brightness key or a shortcut
  useEffect(() => () => { api.recordKey(false).catch(() => {}); }, []);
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
        <div className="option">
          <div className="text">
            <div className="title">Follow battery saver</div>
            <div className="desc">While Windows battery saver is on: Turbo off, the Quiet preset, no lighting effects and at most 50% brightness, in games too. Fans you set by hand stay as they are</div>
          </div>
          <Switch label="Follow battery saver" checked={s.follow_battery_saver} onChange={(v) => act(api.followBatterySaver(v))} />
        </div>
        <div className="option">
          <div className="text">
            <div className="title">Brightness key</div>
            <div className="desc">
              {snap.recording_key
                ? "Press the key you want, or Esc to cancel"
                : <><kbd className="keycap">{snap.brightness_key_name}</kbd> Each press goes off, 50%, 100%. On most Alienware laptops this is Fn+F7</>}
            </div>
          </div>
          <div className="inline">
            {snap.recording_key ? (
              <button className="btn" onClick={() => act(api.recordKey(false))}>Cancel</button>
            ) : (
              <>
                {s.brightness_key !== DEFAULT_BRIGHTNESS_KEY && <button className="btn ghost" onClick={() => act(api.setBrightnessKey(DEFAULT_BRIGHTNESS_KEY))}>Reset</button>}
                <button className="btn" onClick={() => act(api.recordKey(true))}>Change</button>
              </>
            )}
          </div>
        </div>
      </section>
      <ShortcutsCard snap={snap} />
      <section className="card">
        <div className="option">
          <div className="text">
            <div className="title">Updates</div>
            <div className="desc">Version {version}. Checks GitHub at launch and every 6 hours, and asks before installing anything</div>
          </div>
          <button className="btn" onClick={checkNow} disabled={checking}>
            <RefreshCw size={16} strokeWidth={1.5} /> {checking ? "Checking" : "Check for updates"}
          </button>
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
        Alien Control Panel {version} · Open source, MIT license · Not affiliated with Dell or Alienware. Fan and lighting control use the same interfaces as Alienware Command Center, at your own risk
      </p>
    </div>
  );
}
