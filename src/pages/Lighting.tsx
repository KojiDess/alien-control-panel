import { BatteryLow } from "lucide-react";
import type { LightingSetting, Snapshot } from "../types";
import { api } from "../api";
import { LightingEditor } from "../components/LightingEditor";
import { ThemesBar } from "../components/ThemesBar";
import { useAct, useDraft } from "../components/controls";

export function Lighting({ snap }: { snap: Snapshot }) {
  const act = useAct();
  const [draft, setDraft] = useDraft<LightingSetting>(snap.settings.desktop.lighting, (v) => act(api.setLighting(v)), 120);
  const game = snap.active_profile !== "desktop" ? snap.games.find((g) => g.id === snap.active_profile) : undefined;
  const gameLight = game && snap.overrides.lighting;
  return (
    <div className="page">
      <div className="page-head">
        <div>
          <h1>Lighting</h1>
          <p>{gameLight ? `${game!.name} is running with its own colors. These are the Desktop colors, used when it closes` : "Desktop colors, used when no game profile changes them"}</p>
        </div>
      </div>
      {snap.overrides.saver && (
        <div className="banner">
          <BatteryLow size={16} strokeWidth={1.5} />
          <div><strong>Battery saver is on,</strong> so effects are paused and the lights stay at 50% or less. What you change here is saved for when it turns off</div>
        </div>
      )}
      {snap.lighting.length > 0 && (
        <ThemesBar
          settings={snap.settings} value={draft} game={gameLight ? game!.name : undefined} themeOver={snap.theme_over}
          onPicked={(t) => { if (!gameLight) setDraft({ ...draft, colors: t.lighting.colors, effect: t.lighting.effect }); }}
        />
      )}
      <LightingEditor devices={snap.lighting} value={draft} onChange={setDraft} settings={snap.settings} manage model={snap.model} simulated={snap.simulated} />
    </div>
  );
}
