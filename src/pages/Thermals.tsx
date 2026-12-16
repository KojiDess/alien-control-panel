import { AlertTriangle, BatteryLow, Gamepad2, Power, RotateCcw, Zap } from "lucide-react";
import type { FanSetting, FanState, Snapshot } from "../types";
import { defaultFan } from "../types";
import { api } from "../api";
import { FanEditor } from "../components/FanEditor";
import { RpmTrace } from "../components/RpmTrace";
import { Switch, fmt, useAct, useDraft } from "../components/controls";

const STATUS: Record<FanState["status"], { text: string; dot: string }> = {
  bios: { text: "BIOS control", dot: "" },
  locked: { text: "On target", dot: "live" },
  tracking: { text: "Adjusting", dot: "accent" },
  floor: { text: "BIOS is holding it higher", dot: "warn" },
  ceiling: { text: "At full speed", dot: "warn" },
  minimum: { text: "At its lowest speed", dot: "" },
};

/** Where the fan is, with a tick where you told it to be. */
function Gauge({ fan }: { fan: FanState }) {
  const pct = (v: number) => `${Math.min(100, (v / fan.max) * 100)}%`;
  return (
    <div style={{ position: "relative", height: 16, marginTop: 16 }} aria-hidden>
      <div style={{ position: "absolute", top: 6, left: 0, right: 0, height: 4, borderRadius: 2, background: "var(--raised-2)" }} />
      <div style={{ position: "absolute", top: 6, left: 0, width: pct(fan.rpm), height: 4, borderRadius: 2, background: "var(--text-2)", transition: "width 600ms var(--ease)" }} />
      {fan.goal != null && <div style={{ position: "absolute", top: 0, left: pct(fan.goal), width: 2, height: 16, marginLeft: -1, borderRadius: 1, background: "var(--accent)", transition: "left 300ms var(--ease)" }} />}
    </div>
  );
}

function FanCard({ fan, snap }: { fan: FanState; snap: Snapshot }) {
  const act = useAct();
  const saved = snap.settings.desktop.fans[String(fan.id)] ?? defaultFan();
  const [draft, setDraft] = useDraft<FanSetting>(saved, (v) => act(api.setFan(fan.id, v)));
  const st = STATUS[fan.status];
  return (
    <section className="card">
      <div className="fan-top">
        <div>
          <div className="secondary">{fan.label}</div>
          <div className="fan-rpm" style={{ marginTop: 4 }}>{fmt(fan.rpm)}<small>rpm</small></div>
          <div className="fan-meta">
            <span className="status"><span className={`dot ${st.dot}`} />{st.text}</span>
            {fan.goal != null && <span className="num">Target {fmt(fan.goal)}</span>}
            <span className="num muted">{Math.round((fan.rpm / fan.max) * 100)}% of {fmt(fan.max)}</span>
          </div>
        </div>
      </div>
      <Gauge fan={fan} />
      <RpmTrace fan={fan} />
      <div className="fan-controls">
        <FanEditor fan={fan} value={draft} onChange={setDraft} sensors={snap.sensors} />
        {fan.status === "floor" && (
          <p className="hint" style={{ margin: 0 }}>
            The BIOS keeps this fan above your target at this temperature. Turning Turbo Boost off lowers heat and usually lets it settle
          </p>
        )}
      </div>
    </section>
  );
}

export function Thermals({ snap }: { snap: Snapshot }) {
  const act = useAct();
  const game = snap.active_profile !== "desktop" ? snap.games.find((g) => g.id === snap.active_profile) : undefined;
  const gameFans = game && snap.overrides.fans;
  const gamePreset = game && !snap.overrides.saver ? snap.overrides.preset : null;
  const cpu = snap.sensors.find((s) => s.label === "CPU") ?? snap.sensors[0];
  const gpu = snap.sensors.find((s) => s.label === "GPU");
  const profileName = snap.thermal_profiles.find((p) => p.id === snap.thermal_profile)?.name ?? (snap.thermal_profile === 0 ? "Custom" : "Unknown");

  if (!snap.fans.length)
    return (
      <div className="page">
        <div className="page-head"><div><h1>Thermals</h1></div></div>
        <div className="banner">
          <AlertTriangle size={16} strokeWidth={1.5} />
          <div>
            <strong>Fan control is unavailable.</strong> {snap.thermal_error ?? "The AWCC thermal interface was not found."} Alien Panel needs an Alienware or Dell G-series laptop and has to run as administrator.
          </div>
        </div>
      </div>
    );

  return (
    <div className="page">
      <div className="page-head">
        <div>
          <h1>Thermals</h1>
          <p>{snap.model}</p>
        </div>
        <button className="btn" onClick={() => act(api.restoreBios())} disabled={!snap.in_control}>
          <RotateCcw size={16} strokeWidth={1.5} /> All fans to BIOS
        </button>
      </div>

      {snap.gmode_held && (
        <div className="banner">
          <Zap size={16} strokeWidth={1.5} />
          <div><strong>G-Mode is on</strong> and runs the fans at full speed. Press its shortcut again to go back to your fan settings{snap.shortcut_keys.gmode ? ` (${snap.shortcut_keys.gmode.join("+")})` : ""}</div>
        </div>
      )}
      {gameFans && (
        <div className="banner">
          <AlertTriangle size={16} strokeWidth={1.5} />
          <div><strong>{game!.name} is running</strong> and its profile sets the fans. Changes here are saved to the Desktop profile and apply when the game closes.</div>
        </div>
      )}
      {gamePreset != null && (
        <div className="banner">
          <Gamepad2 size={16} strokeWidth={1.5} />
          <div><strong>{game!.name} is running</strong> on the {snap.thermal_profiles.find((p) => p.id === gamePreset)?.name ?? "game"} preset, so the BIOS runs the fans. Your preset comes back when it closes. Fan changes here are saved to the Desktop profile.</div>
        </div>
      )}
      {snap.overrides.saver && (
        <div className="banner">
          <BatteryLow size={16} strokeWidth={1.5} />
          <div><strong>Battery saver is on,</strong> so Turbo is off and the preset is Quiet, in games too. Your settings come back when it turns off. You can change this in Settings</div>
        </div>
      )}
      {snap.failsafe && (
        <div className="banner">
          <AlertTriangle size={16} strokeWidth={1.5} style={{ color: "var(--negative)" }} />
          <div><strong>Failsafe:</strong> a sensor passed 95°C, so the fans run at full speed until it is back under 85°C.</div>
        </div>
      )}

      <div className="grid-stats">
        <div className="card stat">
          <div className="label">CPU</div>
          <div className="figure" style={cpu && cpu.celsius >= 90 ? { color: "var(--negative)" } : undefined}>{cpu?.celsius ?? "–"}<small>°C</small></div>
        </div>
        <div className="card stat">
          <div className="label">GPU</div>
          <div className="figure">{gpu?.celsius ?? "–"}<small>°C</small></div>
          {gpu && gpu.celsius === 0 && <div className="sub">GPU idle or asleep</div>}
        </div>
        <div className="card stat">
          <div className="label">Thermal profile</div>
          <select
            className="select" style={{ marginTop: 8, width: "100%" }} aria-label="Thermal profile"
            value={String(snap.in_control ? 0 : snap.thermal_profile ?? "")}
            disabled={snap.in_control || snap.gmode_held}
            onChange={(e) => act(api.setThermalProfile(Number(e.target.value)))}
          >
            {snap.thermal_profile != null && !snap.thermal_profiles.some((p) => p.id === snap.thermal_profile) && <option value={snap.thermal_profile}>{profileName}</option>}
            {snap.thermal_profiles.map((p) => <option key={p.id} value={p.id}>{p.id === 0 && snap.in_control ? "Custom (Alien Panel)" : p.name}</option>)}
          </select>
          <div className="sub">{snap.gmode_held ? "Turn G-Mode off to choose one" : snap.in_control ? "Set fans to BIOS to choose one" : "Used while every fan is on BIOS"}</div>
        </div>
        <div className="card stat">
          <div className="label">Profile in use</div>
          <div className="figure" style={{ fontSize: 20, lineHeight: "32px", whiteSpace: "nowrap", overflow: "hidden", textOverflow: "ellipsis" }}>{game ? game.name : "Desktop"}</div>
          <div className="sub">{game ? "Game profile" : snap.running_game ? "Game running without a profile" : "No game running"}</div>
        </div>
      </div>

      <div className="thermal-grid">
        {snap.fans.map((f) => <FanCard key={f.id} fan={f} snap={snap} />)}
      </div>

      <div className="lower-grid">
        <section className="card">
          <div className="card-head"><h2>System</h2></div>
          <div className="option">
            <Power size={18} strokeWidth={1.5} className="muted" />
            <div className="text">
              <div className="title">Stop Alienware Command Center</div>
              <div className="desc">Stops {snap.kill.services.join(" and ") || "AWCC"} and closes its agents while Alien Panel runs, so nothing overrides your fans. Restored when you quit</div>
              <div className="desc">{snap.kill.active ? `Blocked · ${snap.kill.kills} agent${snap.kill.kills === 1 ? "" : "s"} closed` : snap.kill.agents.length ? `Running: ${snap.kill.agents.join(", ")}` : "Not running"}</div>
            </div>
            <Switch label="Stop Alienware Command Center" checked={snap.kill.active} onChange={(on) => act(api.setKillSwitch(on))} />
          </div>
          <div className="option">
            <Zap size={18} strokeWidth={1.5} className="muted" />
            <div className="text">
              <div className="title">Turbo Boost off</div>
              <div className="desc">Keeps the CPU at its base clock. Much less heat, so the fans can stay low. Applies to the active power plan</div>
              <div className="desc">{snap.overrides.saver ? "Off while battery saver is on" : snap.turbo.mode === "off" ? "Off now" : snap.turbo.mode === "aggressive" ? "Aggressive now" : `On · ${snap.turbo.original ?? "Windows default"}`}{game && snap.overrides.turbo ? ` · set by ${game.name}` : ""}</div>
            </div>
            <Switch label="Turbo Boost off" checked={snap.settings.desktop.turbo_off} onChange={(off) => act(api.setTurboOff(off))} />
          </div>
        </section>
        <section className="card">
          <div className="card-head"><h2>Activity</h2></div>
          <div className="activity">
            {snap.activity.map(([t, m], i) => (
              <div key={`${t}-${i}`}>
                <time>{new Date(t).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", hour12: false })}</time>
                <span>{m}</span>
              </div>
            ))}
            {!snap.activity.length && <span className="hint">Nothing yet</span>}
          </div>
        </section>
      </div>
    </div>
  );
}
