import { useEffect, useState } from "react";
import { Fan, Gamepad2, Lightbulb, Settings as Cog } from "lucide-react";
import { Logo } from "./components/Logo";
import type { Snapshot } from "./types";
import { subscribe } from "./api";
import { ToastHost } from "./components/controls";
import { UpdateHost } from "./components/UpdateDialog";
import { Thermals } from "./pages/Thermals";
import { Lighting } from "./pages/Lighting";
import { Games } from "./pages/Games";
import { SettingsPage } from "./pages/Settings";

type Page = "thermals" | "lighting" | "games" | "settings";
const NAV: { id: Page; label: string; icon: typeof Fan }[] = [
  { id: "thermals", label: "Thermals", icon: Fan },
  { id: "lighting", label: "Lighting", icon: Lightbulb },
  { id: "games", label: "Games", icon: Gamepad2 },
  { id: "settings", label: "Settings", icon: Cog },
];

export default function App() {
  const [snap, setSnap] = useState<Snapshot | null>(null);
  const [page, setPage] = useState<Page>("thermals");
  useEffect(() => subscribe(setSnap), []);

  const game = snap && snap.active_profile !== "desktop" ? snap.games.find((g) => g.id === snap.active_profile) : undefined;
  const cpu = snap?.sensors[0];
  return (
    <ToastHost>
      <UpdateHost>
      <div className="shell">
        <aside className="sidebar">
          <div className="wordmark"><Logo />Alien Panel</div>
          <nav className="nav">
            {NAV.map(({ id, label, icon: Icon }) => (
              <button key={id} aria-current={page === id ? "page" : undefined} onClick={() => setPage(id)}>
                <Icon size={16} strokeWidth={1.5} />
                {label}
                {id === "thermals" && cpu && <span className="count mono muted">{cpu.celsius}°</span>}
              </button>
            ))}
          </nav>
          {snap && (
            <div className="side-foot">
              <div className="row secondary" style={{ fontSize: 13 }}>
                <span className={`dot ${game ? "live" : snap.in_control ? "accent" : ""}`} />
                {game ? game.name : "Desktop profile"}
              </div>
              <div className="mono muted">{snap.simulated ? "Simulator" : snap.model}</div>
              <div className="muted" style={{ fontSize: 12, lineHeight: "16px" }}>Unofficial, not made by Dell</div>
            </div>
          )}
        </aside>
        <main className="main">
          {!snap ? (
            <div className="page"><p className="hint">Connecting to the hardware…</p></div>
          ) : page === "thermals" ? (
            <Thermals snap={snap} />
          ) : page === "lighting" ? (
            <Lighting snap={snap} />
          ) : page === "games" ? (
            <Games snap={snap} />
          ) : (
            <SettingsPage snap={snap} />
          )}
        </main>
      </div>
      </UpdateHost>
    </ToastHost>
  );
}
