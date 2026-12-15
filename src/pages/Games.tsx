import { useEffect, useMemo, useState } from "react";
import { EyeOff, FolderPlus, RefreshCw, Search } from "lucide-react";
import type { Game, GameProfile, Snapshot } from "../types";
import { defaultFan } from "../types";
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
  return src ? <img className="thumb" src={src} alt="" /> : <span className="thumb">{initials(game.name)}</span>;
}

const emptyProfile = (): GameProfile => ({ enabled: true, fans: null, lighting: null, turbo_off: null });

function Detail({ game, snap }: { game: Game; snap: Snapshot }) {
  const act = useAct();
  const src = useImage(game);
  const saved = snap.settings.games[game.id] ?? { ...emptyProfile(), enabled: false };
  const [p, setP] = useDraft<GameProfile>(saved, (v) => act(api.setGameProfile(game.id, v)), 160);
  const running = snap.running_game === game.id;
  const desk = snap.settings.desktop;

  const fansOn = p.fans != null;
  const lightOn = p.lighting != null;
  return (
    <section className="card">
      {src && <div className="game-hero"><img src={src} alt="" /></div>}
      <div className="game-title">
        <div>
          <h2>{game.name}</h2>
          <div className="inline" style={{ marginTop: 6 }}>
            <span className="secondary">{game.source}</span>
            {running && <span className="running"><span className="dot live" />Running</span>}
          </div>
          <div className="mono muted" style={{ marginTop: 6, wordBreak: "break-all" }}>{game.exe ?? game.dir}</div>
        </div>
        <button className="btn small ghost" onClick={() => act(api.hideGame(game.id, true))}>
          <EyeOff size={14} strokeWidth={1.5} /> {game.id.startsWith("manual:") ? "Remove" : "Hide"}
        </button>
      </div>

      <div className="override">
        <div className="override-head">
          <div className="text">
            <div style={{ fontWeight: 500 }}>Use a profile for this game</div>
            <div className="hint">Applied while the game runs, then Desktop comes back. Anything left off follows Desktop</div>
          </div>
          <Switch label="Use a profile for this game" checked={p.enabled} onChange={(enabled) => setP({ ...p, enabled })} />
        </div>
      </div>

      {p.enabled && (
        <>
          <div className="override">
            <div className="override-head">
              <div className="text">
                <div style={{ fontWeight: 500 }}>Keyboard and lights</div>
                <div className="hint">{lightOn ? "Its own colors" : "Same as Desktop"}</div>
              </div>
              <Switch label="Own lighting" checked={lightOn} onChange={(on) => setP({ ...p, lighting: on ? structuredClone(desk.lighting) : null })} />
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
                <div style={{ fontWeight: 500 }}>Fans</div>
                <div className="hint">{fansOn ? "Its own fan settings" : "Same as Desktop"}</div>
              </div>
              <Switch
                label="Own fan settings" checked={fansOn} disabled={!snap.fans.length}
                onChange={(on) => setP({ ...p, fans: on ? Object.fromEntries(snap.fans.map((f) => [String(f.id), structuredClone(desk.fans[String(f.id)] ?? defaultFan())])) : null })}
              />
            </div>
            {fansOn && (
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
                <div style={{ fontWeight: 500 }}>Turbo Boost</div>
                <div className="hint">Off keeps the CPU cooler and the fans quieter, at some speed cost</div>
              </div>
              <Segmented
                label="Turbo Boost"
                value={p.turbo_off == null ? "same" : p.turbo_off ? "off" : "on"}
                options={[{ value: "same", label: "As Desktop" }, { value: "on", label: "On" }, { value: "off", label: "Off" }]}
                onChange={(v) => setP({ ...p, turbo_off: v === "same" ? null : v === "off" })}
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
  const game = snap.games.find((g) => g.id === sel) ?? list.find((g) => g.id === snap.running_game) ?? list[0];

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
        {game ? (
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
