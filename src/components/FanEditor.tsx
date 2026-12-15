import type { FanSetting, FanState, SensorState } from "../types";
import { CurveEditor } from "./CurveEditor";
import { Segmented, Slider, fmt } from "./controls";

const MODES = [
  { value: "bios" as const, label: "BIOS" },
  { value: "fixed" as const, label: "Fixed" },
  { value: "curve" as const, label: "Curve" },
];

export function FanEditor({ fan, value, onChange, sensors }: { fan: FanState; value: FanSetting; onChange: (v: FanSetting) => void; sensors: SensorState[] }) {
  const sensorId = value.sensor ?? (fan.label.startsWith("GPU") ? sensors.find((s) => s.label === "GPU")?.id : sensors[0]?.id) ?? sensors[0]?.id;
  const temp = sensors.find((s) => s.id === sensorId)?.celsius;
  return (
    <div className="stack">
      <div className="row" style={{ display: "flex", justifyContent: "space-between", alignItems: "center", gap: 12 }}>
        <Segmented label={`${fan.label} mode`} value={value.mode} options={MODES} onChange={(mode) => onChange({ ...value, mode })} />
        {value.mode === "curve" && sensors.length > 1 && (
          <select className="select" aria-label="Curve follows" value={sensorId} onChange={(e) => onChange({ ...value, sensor: Number(e.target.value) })}>
            {sensors.map((s) => <option key={s.id} value={s.id}>Follows {s.label}</option>)}
          </select>
        )}
      </div>
      {value.mode === "bios" && <p className="hint" style={{ margin: 0 }}>The BIOS decides, as it would without Alien Panel</p>}
      {value.mode === "fixed" && (
        <div className="stack-sm">
          <div className="slider-row">
            <Slider label={`${fan.label} target`} value={value.target} onChange={(target) => onChange({ ...value, target })} />
            <span className="value">{value.target}%</span>
          </div>
          <span className="hint">≈ {fmt((fan.max * value.target) / 100)} rpm of {fmt(fan.max)}</span>
        </div>
      )}
      {value.mode === "curve" && <CurveEditor points={value.curve} onChange={(curve) => onChange({ ...value, curve })} temp={temp} />}
    </div>
  );
}
