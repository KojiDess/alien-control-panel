import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { createContext, useContext } from "react";
import { Download } from "lucide-react";
import { checkForUpdate, type Available } from "../updater";
import { useToast } from "./controls";

const SIX_HOURS = 6 * 60 * 60 * 1000;

type Ctx = { checkNow: () => Promise<void>; checking: boolean };
const UpdateCtx = createContext<Ctx>({ checkNow: async () => {}, checking: false });
export const useUpdates = () => useContext(UpdateCtx);

const mb = (n: number) => (n / 1_048_576).toFixed(1);

export function UpdateHost({ children }: { children: ReactNode }) {
  const toast = useToast();
  const [update, setUpdate] = useState<Available | null>(null);
  const [checking, setChecking] = useState(false);
  const [progress, setProgress] = useState<{ done: number; total: number | null } | null>(null);
  const [error, setError] = useState<string | null>(null);
  const dismissed = useRef<string | null>(null);

  const run = useCallback(async (manual: boolean) => {
    setChecking(true);
    try {
      const u = await checkForUpdate();
      if (u && (manual || dismissed.current !== u.version)) {
        setError(null);
        setProgress(null);
        setUpdate(u);
      } else if (!u && manual) toast("You have the latest version");
    } catch (e) {
      if (manual) toast(`Couldn't check for updates: ${e}`);
    } finally {
      setChecking(false);
    }
  }, [toast]);

  useEffect(() => {
    const first = window.setTimeout(() => run(false), 5000);
    const every = window.setInterval(() => run(false), SIX_HOURS);
    return () => { window.clearTimeout(first); window.clearInterval(every); };
  }, [run]);

  const later = () => {
    if (update) dismissed.current = update.version;
    setUpdate(null);
  };
  const install = async () => {
    if (!update) return;
    setError(null);
    setProgress({ done: 0, total: null });
    try {
      await update.install((done, total) => setProgress({ done, total }));
    } catch (e) {
      setProgress(null);
      setError(String(e));
    }
  };

  const busy = progress != null;
  const pct = progress?.total ? Math.min(100, (progress.done / progress.total) * 100) : null;
  return (
    <UpdateCtx.Provider value={{ checkNow: () => run(true), checking }}>
      {children}
      {update && (
        <div className="scrim" role="presentation" onClick={() => !busy && later()}>
          <div className="dialog" role="dialog" aria-modal="true" aria-labelledby="upd-title" onClick={(e) => e.stopPropagation()}>
            <h2 id="upd-title">Version {update.version} is available</h2>
            <p className="secondary" style={{ margin: "4px 0 0" }}>You have {update.current}</p>
            {update.notes && <div className="notes">{update.notes}</div>}
            <p className="hint" style={{ margin: "16px 0 0" }}>
              The fans go back to BIOS control while it installs, and the app reopens when it's done
            </p>
            {busy && (
              <div style={{ marginTop: 16 }}>
                <div className="bar"><div style={{ width: pct == null ? "30%" : `${pct}%` }} /></div>
                <div className="mono muted" style={{ marginTop: 6 }}>
                  {progress.total ? `${mb(progress.done)} of ${mb(progress.total)} MB` : `${mb(progress.done)} MB`}
                  {pct === 100 ? " · installing" : ""}
                </div>
              </div>
            )}
            {error && <p style={{ margin: "16px 0 0", color: "var(--negative)", fontSize: 13 }}>Update failed: {error}</p>}
            <div className="dialog-actions">
              <button className="btn" onClick={later} disabled={busy}>Later</button>
              <button className="btn primary" onClick={install} disabled={busy} autoFocus>
                <Download size={16} strokeWidth={1.5} /> {error ? "Try again" : "Update now"}
              </button>
            </div>
          </div>
        </div>
      )}
    </UpdateCtx.Provider>
  );
}
