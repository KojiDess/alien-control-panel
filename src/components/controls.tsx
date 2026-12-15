import { createContext, useCallback, useContext, useEffect, useRef, useState, type ReactNode } from "react";

export function Switch({ checked, onChange, disabled, label }: { checked: boolean; onChange: (v: boolean) => void; disabled?: boolean; label: string }) {
  return <button type="button" role="switch" aria-checked={checked} aria-label={label} className="switch" disabled={disabled} onClick={() => onChange(!checked)} />;
}

export function Segmented<T extends string>({ value, options, onChange, label }: { value: T; options: { value: T; label: string }[]; onChange: (v: T) => void; label: string }) {
  return (
    <div className="seg" role="group" aria-label={label}>
      {options.map((o) => (
        <button key={o.value} type="button" aria-pressed={o.value === value} onClick={() => onChange(o.value)}>
          {o.label}
        </button>
      ))}
    </div>
  );
}

export function Slider({ value, min = 0, max = 100, step = 1, onChange, disabled, label }: { value: number; min?: number; max?: number; step?: number; onChange: (v: number) => void; disabled?: boolean; label: string }) {
  const fill = ((value - min) / (max - min)) * 100;
  return (
    <input
      type="range" aria-label={label} min={min} max={max} step={step} value={value} disabled={disabled}
      style={{ ["--fill" as string]: `${fill}%` }}
      onChange={(e) => onChange(Number(e.target.value))}
    />
  );
}

/**
 * Local copy of a value the engine owns. Edits show instantly and are sent after a short
 * pause; incoming snapshots don't overwrite the draft while the user is still editing.
 */
export function useDraft<T>(value: T, commit: (v: T) => unknown, delay = 220): [T, (v: T) => void] {
  const [draft, setDraft] = useState(value);
  const editing = useRef(0);
  const timer = useRef<number | undefined>(undefined);
  const key = JSON.stringify(value);
  useEffect(() => {
    if (Date.now() - editing.current > 1500) setDraft(value);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key]);
  const update = useCallback(
    (v: T) => {
      editing.current = Date.now();
      setDraft(v);
      window.clearTimeout(timer.current);
      timer.current = window.setTimeout(() => commit(v), delay);
    },
    [commit, delay],
  );
  return [draft, update];
}

const ToastCtx = createContext<(msg: string) => void>(() => {});
export const useToast = () => useContext(ToastCtx);

export function ToastHost({ children }: { children: ReactNode }) {
  const [msg, setMsg] = useState<string | null>(null);
  const t = useRef<number | undefined>(undefined);
  const show = useCallback((m: string) => {
    setMsg(m);
    window.clearTimeout(t.current);
    t.current = window.setTimeout(() => setMsg(null), 4000);
  }, []);
  return (
    <ToastCtx.Provider value={show}>
      {children}
      {msg && <div className="toast" role="status">{msg}</div>}
    </ToastCtx.Provider>
  );
}

/** Run an engine call and surface its error, if any. */
export function useAct() {
  const toast = useToast();
  return useCallback(
    async (p: Promise<unknown>) => {
      try {
        await p;
      } catch (e) {
        toast(String(e));
      }
    },
    [toast],
  );
}

export const fmt = (n: number) => Math.round(n).toLocaleString("en-US");
