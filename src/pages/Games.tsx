import { useEffect, useMemo, useState } from "react";
import { EyeOff, FolderPlus, Layers, RefreshCw, Search } from "lucide-react";
import type { Game, GameProfile, Snapshot } from "../types";
import { ALL_GAMES, defaultFan } from "../types";
import { api } from "../api";
import { FanEditor } from "../components/FanEditor";
import { LightingEditor } from "../components/LightingEditor";
import { Segmented, Switch, useAct, useDraft } from "../components/controls";

const images = new Map<string, Promise<string | null>>();
function useImage(g: Game | undefined) {
  const [src, setSrc] = useState<string | null>(null);
  useEffect(() => {
    setSrc(null);
    if (!g?.has_image) return;
    if (!images.has(g.id)) images.set(g.id, api.gameImage(g.id).catch(() => null));
    let live = true;
    images.get(g.id)!.then((s) => live && setSrc(s));
    return () => { live = false; };
  }, [g?.id, g?.has_image]);
  return src;
}

const initials = (n: string) => n.split(/\s+/).filter(Boolean).slice(0, 2).map((w) => w[0]).join("").toUpperCase();

function Thumb({ game }: { game: Game }) {
  const src = useImage(game);
  return src ? <img className={`thumb${game.art === "logo" ? " logo" : ""}`} src={src} alt="" /> : <span className="thumb">{initials(game.name)}</span>;
}

const emptyProfile = (): GameProfile => ({ enabled: true, thermal: null, fans: null, lighting: null, turbo: null });

/** Editor for one game's profile, or for the All games profile when `game` is undefined. */
function Detail({ game, snap }: { game?: Game; snap: Snapshot }) {
  const act = useAct();
  const src = useImage(game);
  const id = game?.id ?? ALL_GAMES;
  const saved = snap.settings.games[id] ?? { ...emptyProfile(), enabled: false };
  const [p, setP] = useDraft<GameProfile>(saved, (v) => act(api.setGameProfile(id, v)), 160);
  const running = game ? snap.running_game === game.id : snap.running_game != null;
  const desk = snap.settings.desktop;
  const allOn = !!game && !!snap.settings.games[ALL_GAMES]?.enabled;
  const below = allOn ? "All games" : "Desktop";

  const presets = snap.thermal_profiles.filter((t) => t.id !== 0);
  const presetName = (pid: number) => snap.thermal_profiles.find((t) => t.id === pid)?.name ?? `Preset ${pid}`;
  const thermal = p.fans != null ? "fans" : p.thermal != null ? String(p.thermal) : "same";
  const setThermal = (v: string) => {
    if (v === "same") setP({ ...p, thermal: null, fans: null });
    else if (v === "fans")
      setP({ ...p, thermal: null, fans: Object.fromEntries(snap.fans.map((f) => [String(f.id), structuredClone(desk.fans[String(f.id)] ?? defaultFan())])) });
    else setP({ ...p, thermal: Number(v), fans: null });
  };
  const thermalHint =
    thermal === "fans" ? "Its own fan settings, on the Custom preset"
    : thermal !== "same" ? `Switches to ${presetName(p.thermal!)} when ${game ? "the game" : "a game"} starts and back to your preset when it closes. The BIOS runs the fans on it`
    : `Same as ${below}`;
  const lightOn = p.lighting != null;

  return (
    <section className="card">
      {src && game?.art !== "logo" && <div className="game-hero"><img src={src} alt="" /></div>}
      <div className="game-title">
        <div>
          <h2>{game ? game.name : "All games"}</h2>
          <div className="inline" style={{ marginTop: 6 }}>
            <span className="secondary">{game ? game.source : "Every game in your library"}</span>
            {running && <span className="running"><span className="dot live" />{game ? "Running" : "A game is running"}</span>}
          </div>
          {game && <div className="mono muted" style={{ marginTop: 6, wordBreak: "break-all" }}>{game.exe ?? game.dir}</div>}
        </div>
        {game && (
          <button className="btn small ghost" onClick={() => act(api.hideGame(game.id, true))}>
            <EyeOff size={14} strokeWidth={1.5} /> {game.id.startsWith("manual:") ? "Remove" : "Hide"}
          </button>
        )}
      </div>

      <div className="override">
        <div className="override-head">
          <div className="text">
            <div style={{ fontWeight: 500 }}>{game ? "Use a profile for this game" : "Use a profile for all games"}</div>
            <div className="hint">
              {game
                ? `Applied while the game runs, then Desktop comes back. Anything left on As ${below} follows the ${below} profile`
                : "Applied while any library game runs, then Desktop comes back. A game's own profile overrides it"}
            </div>
          </div>
          <Switch label={game ? "Use a profile for this game" : "Use a profile for all games"} checked={p.enabled} onChange={(enabled) => setP({ ...p, enabled })} />
        </div>
      </div>

      {p.enabled && (
        <>
          <div className="override">
            <div className="override-head">
              <div className="text">
                <div style={{ fontWeight: 500 }}>Thermals</div>
                <div className="hint">{thermalHint}</div>
              </div>
              <select className="select" aria-label="Thermals" value={thermal} onChange={(e) => setThermal(e.target.value)} disabled={!snap.thermal_profiles.length && !snap.fans.length}>
                <option value="same">As {below}</option>
                {presets.length > 0 && (
                  <optgroup label="Preset">
                    {presets.map((t) => <option key={t.id} value={t.id}>{t.name}</option>)}
                  </optgroup>
                )}
                {snap.fans.length > 0 && <option value="fans">Own fan settings</option>}
              </select>
            </div>
            {p.fans != null && (
              <div className="override-body fans-2">
                {snap.fans.map((f) => (
                  <div key={f.id} className="subcard stack-sm">
                    <span className="secondary">{f.label}</span>
                    <FanEditor
                      fan={f} sensors={snap.sensors}
                      value={p.fans![String(f.id)] ?? defaultFan()}
                      onChange={(v) => setP({ ...p, fans: { ...p.fans!, [String(f.id)]: v } })}
                    />
                  </div>
                ))}
              </div>
            )}
          </div>

          <div className="override">
            <div className="override-head">
              <div className="text">
                <div style={{ fontWeight: 500 }}>Keyboard and lights</div>
                <div className="hint">{lightOn ? "Its own colors" : `Same as ${below}`}</div>
              </div>
              <Switch label="Own lighting" checked={lightOn} onChange={(on) => setP({ ...p, lighting: on ? structuredClone(snap.settings.games[ALL_GAMES]?.lighting ?? desk.lighting) : null })} />
            </div>
            {lightOn && (
              <div className="override-body">
                <LightingEditor devices={snap.lighting} value={p.lighting!} onChange={(lighting) => setP({ ...p, lighting })} settings={snap.settings} />
              </div>
            )}
          </div>

          <div className="override">
            <div className="override-head">
              <div className="text">
                <div style={{ fontWeight: 500 }}>Turbo Boost</div>
                <div className="hint">Aggressive boosts the CPU harder for games. Off keeps it cooler and the fans quieter, at some speed cost</div>
              </div>
              <Segmented
                label="Turbo Boost"
                value={p.turbo ?? "same"}
                options={[{ value: "same", label: `As ${below}` }, { value: "normal", label: "Normal" }, { value: "aggressive", label: "Aggressive" }, { value: "off", label: "Off" }]}
                onChange={(v) => setP({ ...p, turbo: v === "same" ? null : v })}
              />
            </div>
          </div>
        </>
      )}
    </section>
  );
}

export function Games({ snap }: { snap: Snapshot }) {
  const act = useAct();
  const [q, setQ] = useState("");
  const [showHidden, setShowHidden] = useState(false);
  const hidden = new Set(snap.settings.hidden_games);
  const list = useMemo(
    () => snap.games.filter((g) => (showHidden ? hidden.has(g.id) : !hidden.has(g.id)) && g.name.toLowerCase().includes(q.toLowerCase())),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [snap.games, snap.settings.hidden_games, q, showHidden],
  );
  const [sel, setSel] = useState<string | undefined>();
  const allSel = sel === ALL_GAMES;
  const game = allSel ? undefined : snap.games.find((g) => g.id === sel) ?? list.find((g) => g.id === snap.running_game) ?? list[0];
  const allOn = !!snap.settings.games[ALL_GAMES]?.enabled;

  const add = async () => {
    const exe = await api.pickExe();
    if (exe) act(api.addGame(exe));
  };

  return (
    <div className="page">
      <div className="page-head">
        <div>
          <h1>Games</h1>
          <p>{snap.games.length - hidden.size} games from Steam, Epic, Xbox, GOG, Ubisoft and Riot. Alien Panel notices when one starts</p>
        </div>
        <div className="inline">
          <button className="btn" onClick={() => act(api.rescanGames())}><RefreshCw size={16} strokeWidth={1.5} /> Scan again</button>
          <button className="btn primary" onClick={add}><FolderPlus size={16} strokeWidth={1.5} /> Add a game</button>
        </div>
      </div>

      <div className="games-layout">
        <div className="card" style={{ padding: 0 }}>
          <div style={{ padding: 12, borderBottom: "1px solid var(--line)", position: "relative" }}>
            <Search size={16} strokeWidth={1.5} className="muted" style={{ position: "absolute", left: 22, top: 20 }} />
            <input className="input" style={{ width: "100%", paddingLeft: 32 }} placeholder="Search" value={q} onChange={(e) => setQ(e.target.value)} aria-label="Search games" />
          </div>
          <div className="game-list" role="listbox" aria-label="Games">
            {!showHidden && !q && (
              <button className="game-row" role="option" aria-selected={allSel} onClick={() => setSel(ALL_GAMES)}>
                <span className="thumb"><Layers size={16} strokeWidth={1.5} /></span>
                <span style={{ minWidth: 0 }}>
                  <div className="name">All games</div>
                  <div className="src">{allOn ? "Profile on" : "No profile"}</div>
                </span>
                {allOn ? <span className="dot accent" title="Has a profile" /> : <span />}
              </button>
            )}
            {list.map((g) => {
              const prof = snap.settings.games[g.id]?.enabled;
              return (
                <button key={g.id} className="game-row" role="option" aria-selected={g.id === game?.id} onClick={() => setSel(g.id)}>
                  <Thumb game={g} />
                  <span style={{ minWidth: 0 }}>
                    <div className="name">{g.name}</div>
                    <div className="src">{g.source}{prof ? " · profile" : ""}</div>
                  </span>
                  {snap.running_game === g.id ? <span className="dot live" title="Running" /> : prof ? <span className="dot accent" title="Has a profile" /> : <span />}
                </button>
              );
            })}
            {!list.length && <div className="empty" style={{ padding: 24 }}>{q ? "No game matches" : showHidden ? "No hidden games" : "No games found. Add one by its .exe"}</div>}
          </div>
          {hidden.size > 0 && (
            <div style={{ padding: 8, borderTop: "1px solid var(--line)" }}>
              <button className="btn small ghost" style={{ width: "100%" }} onClick={() => setShowHidden(!showHidden)}>
                {showHidden ? "Back to library" : `${hidden.size} hidden`}
              </button>
            </div>
          )}
        </div>
        {allSel ? (
          <Detail key={ALL_GAMES} snap={snap} />
        ) : game ? (
          showHidden && hidden.has(game.id) ? (
            <section className="card empty">
              <h3>{game.name} is hidden</h3>
              <button className="btn" style={{ marginTop: 12 }} onClick={() => act(api.hideGame(game.id, false))}>Show it again</button>
            </section>
          ) : (
            <Detail key={game.id} game={game} snap={snap} />
          )
        ) : (
          <section className="card empty"><h3>No game selected</h3></section>
        )}
      </div>
    </div>
  );
}
