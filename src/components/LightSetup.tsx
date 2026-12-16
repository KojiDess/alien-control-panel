import { useEffect, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { ArrowDown, ArrowUp, Check, Copy, Zap } from "lucide-react";
import type { DeviceView, LightRole } from "../types";
import { api } from "../api";
import { ROLES, everyLight, firstAnswers, flashView, lightListText, setupResult, steadyAnyway, suggestNames, zoneOrder, type Answers, type Side } from "../lights";
import { LaptopRender } from "./LaptopRender";

const ISSUES = "https://github.com/KojiDess/alien-control-panel/issues";

/** The light list as text with a copy button. The app never sends it anywhere itself */
export function ShareLights({ model, device }: { model: string; device: DeviceView }) {
  const text = lightListText(model, device);
  const [note, setNote] = useState("");
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(text);
      setNote("Copied");
    } catch {
      setNote("Couldn't copy, select the text instead");
    }
  };
  return (
    <div className="stack-sm">
      <pre className="light-text mono" tabIndex={0} aria-label="Light list">{text}</pre>
      <div className="inline">
        <button className="btn small" onClick={copy}><Copy size={14} strokeWidth={1.5} /> Copy light list</button>
        <span className="secondary" role="status" style={{ fontSize: 13 }}>{note}</span>
      </div>
      <p className="hint" style={{ margin: 0 }}>
        The list includes the names you typed, so check it before you post it
      </p>
      <p className="hint" style={{ margin: 0 }}>
        You can post it as an issue at <span className="selectable">{ISSUES}</span> so this model can be built in. The app itself never sends it
      </p>
    </div>
  );
}

type Step =
  | { at: "intro" | "order" | "review" | "done" }
  /** `only`: changing one answer from the review, which comes back afterwards */
  | { at: "light" | "side"; i: number; only?: boolean };

const SIDES: { value: Side; label: string }[] = [
  { value: "left", label: "Left" },
  { value: "right", label: "Right" },
  { value: null, label: "Middle or all of it" },
];
const roleLabel = (r: LightRole | null) =>
  r === "none" ? "Not used, will be hidden" : (ROLES.find((x) => x.value === r)?.label ?? "Skipped, effects leave it alone");

/** Flashes every light of a device in turn and asks what it is. Saves nothing until the end */
export function LightSetup({ device, model, simulated, onClose }: { device: DeviceView; model: string; simulated?: boolean; onClose: () => void }) {
  const [lights] = useState(() => everyLight(device)); // stays put while snapshots come in
  const [answers, setAnswers] = useState<Answers>(() => firstAnswers(lights));
  const [order, setOrder] = useState<number[]>([]);
  const [typed, setTyped] = useState<Record<number, string>>({});
  const [step, setStep] = useState<Step>({ at: "intro" });
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [moved, setMoved] = useState<{ id: number; by: number; text: string } | null>(null);
  const dialog = useRef<HTMLDivElement>(null);
  const title = useRef<HTMLHeadingElement>(null);

  // The page behind can't be reached while this is open; focus returns to the opener.
  useEffect(() => {
    const opener = document.activeElement as HTMLElement | null;
    const root = document.getElementById("root");
    if (root) root.inert = true;
    return () => {
      if (root) root.inert = false;
      // the notice's button is gone once the setup is saved
      (opener?.isConnected ? opener : document.querySelector<HTMLElement>(".nav [aria-current]"))?.focus();
    };
  }, []);
  // Each question starts at its title, so a second press of Enter can't answer the next one.
  const stepKey = "i" in step ? `${step.at}${step.i}` : step.at;
  useEffect(() => title.current?.focus(), [stepKey]);
  // Moving a row in the DOM can drop its focus.
  useEffect(() => {
    if (moved) dialog.current?.querySelector<HTMLElement>(`[data-move="${moved.id}/${moved.by}"]`)?.focus();
  }, [moved]);

  const onKeyDown = (e: KeyboardEvent) => {
    if (e.key === "Escape" && !busy) return onClose();
    if (e.key !== "Tab") return;
    const items = [...(dialog.current?.querySelectorAll<HTMLElement>("button:not(:disabled), input, [tabindex='0']") ?? [])];
    const at = document.activeElement;
    if (e.shiftKey ? at === items[0] || at === title.current : at === items[items.length - 1]) {
      e.preventDefault();
      items[e.shiftKey ? items.length - 1 : 0]?.focus();
    }
  };

  const flash = (id: number) => {
    setError(null);
    api.identifyLight(device.key, id).catch((e) => setError(`Couldn't flash this light: ${e}`));
  };
  const toLight = (i: number, only?: boolean) => {
    setStep({ at: "light", i, only });
    flash(lights[i].id);
  };
  /** After the last light, or after a single change: place the zones if there is something to place */
  const toEnd = (a: Answers, only?: boolean) => {
    const next = zoneOrder(lights, a, order);
    const same = next.length === order.length && next.every((id) => order.includes(id));
    setOrder(next);
    setMoved(null);
    setStep({ at: next.length > 1 && !(only && same) ? "order" : "review" });
  };
  const after = (i: number, a: Answers, only?: boolean) => (only || i + 1 >= lights.length ? toEnd(a, only) : toLight(i + 1));
  const answer = (i: number, role: LightRole, side: Side | undefined, only?: boolean) => {
    const id = lights[i].id;
    const a = { ...answers, [id]: { role, side: side === undefined ? answers[id].side : side } };
    setAnswers(a);
    if (role === "back" && side === undefined) setStep({ at: "side", i, only });
    else after(i, a, only);
  };
  const back = () => {
    if (step.at === "side") setStep({ ...step, at: "light" });
    else if (step.at === "light" && step.only) toEnd(answers, true);
    else if (step.at === "light") step.i > 0 ? toLight(step.i - 1) : setStep({ at: "intro" });
    else if (step.at === "review" && order.length > 1) setStep({ at: "order" });
    else toLight(lights.length - 1);
  };
  const move = (id: number, by: number) => {
    const from = order.indexOf(id);
    const to = from + by;
    if (to < 0 || to >= order.length) return;
    const next = [...order];
    [next[from], next[to]] = [next[to], next[from]];
    setOrder(next);
    setMoved({ id, by, text: `Light ${id + 1} is now ${to + 1} of ${order.length}` });
  };

  const names = { ...suggestNames(lights, answers, order), ...typed };
  const roles = lights.map((l) => answers[l.id].role);
  const identified = roles.some((r) => r && r !== "none");
  const noPower = device.api !== "V5" && !roles.includes("power") && !lights.some((l) => l.map_power);
  const save = async () => {
    setBusy(true);
    setError(null);
    try {
      await api.saveLightSetup(device.key, setupResult(lights, answers, order, names));
      setStep({ at: "done" });
    } catch (e) {
      setError(`Couldn't save: ${e}`);
    } finally {
      setBusy(false);
    }
  };

  // The simulator has no laptop to look at, so it shows one.
  const flashed = flashView([device]);
  const picture = simulated && (step.at === "light" || step.at === "side" || step.at === "order") && (
    <div className="setup-sim">
      <LaptopRender devices={flashed?.devices ?? [{ ...device, lights: device.sim_lights ?? device.lights }]} colors={flashed?.colors ?? {}} brightness={100} />
    </div>
  );

  let heading: string;
  let body: ReactNode;
  let actions: ReactNode;
  const cancel = <button className="btn ghost" onClick={onClose} disabled={busy}>Cancel</button>;
  const backButton = <button className="btn" onClick={back} disabled={busy}>Back</button>;
  if (step.at === "intro") {
    heading = "Set up the lights";
    body = (
      <p className="secondary" style={{ margin: "8px 0 0" }}>
        Each light turns white for 2 seconds while the others go dark, and you say what lit up. Watch the keyboard, the power button, the lid and the back of the laptop. Nothing changes until you save
      </p>
    );
    actions = <>{cancel}<button className="btn primary" onClick={() => toLight(0)}>Start</button></>;
  } else if (step.at === "light" || step.at === "side") {
    const { i, only } = step;
    const l = lights[i];
    const cur = answers[l.id];
    const side = step.at === "side";
    heading = side ? "Which side of the back?" : "What lit up?";
    body = (
      <>
        <div className="inline" style={{ justifyContent: "space-between", marginTop: 4 }}>
          <span className="secondary">Light {i + 1} of {lights.length}{device.flashing === l.id ? ", on now" : ""}</span>
          <button className="btn small" onClick={() => flash(l.id)}><Zap size={14} strokeWidth={1.5} /> Flash again</button>
        </div>
        <div className="setup-options">
          {side
            ? SIDES.map((x) => <button key={x.label} className="btn" onClick={() => answer(i, "back", x.value, only)}>{x.label}</button>)
            : ROLES.map((x) => <button key={x.value} className="btn" aria-pressed={cur.role === x.value} onClick={() => answer(i, x.value, undefined, only)}>{x.label}</button>)}
        </div>
      </>
    );
    actions = <>{cancel}{backButton}{!side && !only && <button className="btn" onClick={() => after(i, answers)}>Skip</button>}</>;
  } else if (step.at === "order") {
    heading = "Put the keyboard zones in order";
    body = (
      <>
        <p className="secondary" style={{ margin: "4px 0 0" }}>Flash each zone, then move it so the list runs from the left end of the keyboard to the right end</p>
        <ol className="setup-list">
          {order.map((id, k) => (
            <li key={id}>
              <span className="mono muted">{k === 0 ? "Left" : k === order.length - 1 ? "Right" : k + 1}</span>
              <span style={{ flex: 1 }}>Light {id + 1}{device.flashing === id ? ", on now" : ""}</span>
              <button className="btn small" onClick={() => flash(id)} aria-label={`Flash light ${id + 1}`}><Zap size={14} strokeWidth={1.5} /> Flash</button>
              <button className="btn small icon" data-move={`${id}/-1`} aria-disabled={k === 0} onClick={() => move(id, -1)} aria-label={`Move light ${id + 1} to the left`}><ArrowUp size={14} strokeWidth={1.5} /></button>
              <button className="btn small icon" data-move={`${id}/1`} aria-disabled={k === order.length - 1} onClick={() => move(id, 1)} aria-label={`Move light ${id + 1} to the right`}><ArrowDown size={14} strokeWidth={1.5} /></button>
            </li>
          ))}
        </ol>
        <span className="sr-only" role="status">{moved?.text}</span>
      </>
    );
    actions = <>{cancel}{backButton}<button className="btn primary" onClick={() => setStep({ at: "review" })}>Continue</button></>;
  } else if (step.at === "review") {
    heading = "Check the result";
    body = (
      <>
        <ul className="setup-list">
          {lights.map((l, i) => {
            const role = answers[l.id].role;
            const steady = steadyAnyway(l, role, names[l.id]);
            return (
              <li key={l.id}>
                <span className="mono muted">#{l.id}</span>
                <div style={{ flex: 1, minWidth: 0 }}>
                  {role !== "none" && (
                    <input className="input" aria-label={`Name of light ${l.id + 1}`} maxLength={40} value={names[l.id]} onChange={(e) => setTyped({ ...typed, [l.id]: e.target.value })} />
                  )}
                  <div className="secondary" style={{ fontSize: 13 }}>{roleLabel(role)}</div>
                  {steady && (
                    <div className="hint">
                      {steady === "map" ? "Stays steady during effects, because this model's power button is known to glitch" : "Stays steady during effects, because its name says power"}
                    </div>
                  )}
                </div>
                <button className="btn small" onClick={() => toLight(i, true)} aria-label={`Change light ${l.id + 1}`}>Change</button>
              </li>
            );
          })}
        </ul>
        {!identified ? (
          <p className="hint" style={{ margin: "12px 0 0" }}>No light was identified, so there is nothing to save</p>
        ) : noPower ? (
          <p className="hint" style={{ margin: "12px 0 0" }}>No light is marked as the power button. If yours lights up, find it before you save, because it glitches when effects animate it</p>
        ) : null}
      </>
    );
    actions = <>{cancel}{backButton}<button className="btn primary" onClick={save} disabled={busy || !identified}><Check size={16} strokeWidth={1.5} /> Save</button></>;
  } else {
    heading = "Your lights are set up";
    body = (
      <div className="stack-sm" style={{ marginTop: 4 }}>
        <p className="secondary" style={{ margin: 0 }}>
          You can rename lights or run the setup again at any time{device.mapped ? "" : ". This model isn't built in yet, and the list below would help to add it"}
        </p>
        <ShareLights model={model} device={device} />
      </div>
    );
    actions = <button className="btn primary" onClick={onClose}>Done</button>;
  }

  return createPortal(
    <div className="scrim" role="presentation">
      <div className="dialog light-setup" role="dialog" aria-modal="true" aria-labelledby="setup-title" ref={dialog} onKeyDown={onKeyDown}>
        <h2 id="setup-title" ref={title} tabIndex={-1}>{heading}</h2>
        {picture}
        {body}
        {error && <p role="alert" style={{ margin: "16px 0 0", color: "var(--negative)", fontSize: 13 }}>{error}</p>}
        <div className="dialog-actions">{actions}</div>
      </div>
    </div>,
    document.body,
  );
}
