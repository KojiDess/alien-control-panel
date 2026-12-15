import { useRef, useState } from "react";

const T0 = 30, T1 = 100;

/** Drag points to shape fan speed (%) against temperature (°C). */
export function CurveEditor({ points, onChange, temp, disabled }: { points: [number, number][]; onChange: (p: [number, number][]) => void; temp?: number; disabled?: boolean }) {
  const w = 560, h = 200;
  const pad = { l: 36, r: 12, t: 10, b: 24 };
  const ref = useRef<SVGSVGElement>(null);
  const [drag, setDrag] = useState<number | null>(null);
  const x = (t: number) => pad.l + ((t - T0) / (T1 - T0)) * (w - pad.l - pad.r);
  const y = (p: number) => pad.t + (1 - p / 100) * (h - pad.t - pad.b);
  const sorted = [...points].sort((a, b) => a[0] - b[0]);
  const path = sorted.map(([t, p], i) => `${i ? "L" : "M"}${x(t)},${y(p)}`).join("") + `L${x(T1)},${y(sorted[sorted.length - 1][1])}`;

  const move = (e: React.PointerEvent) => {
    if (drag == null || !ref.current) return;
    const r = ref.current.getBoundingClientRect();
    const sx = ((e.clientX - r.left) / r.width) * w;
    const sy = ((e.clientY - r.top) / r.height) * h;
    const lo = drag > 0 ? sorted[drag - 1][0] + 1 : T0;
    const hi = drag < sorted.length - 1 ? sorted[drag + 1][0] - 1 : T1;
    const t = Math.round(Math.min(hi, Math.max(lo, T0 + ((sx - pad.l) / (w - pad.l - pad.r)) * (T1 - T0))));
    const p = Math.round(Math.min(100, Math.max(0, (1 - (sy - pad.t) / (h - pad.t - pad.b)) * 100)));
    const next = sorted.map((q, i) => (i === drag ? ([t, p] as [number, number]) : q));
    onChange(next);
  };

  return (
    <svg
      ref={ref} viewBox={`0 0 ${w} ${h}`} width="100%" style={{ touchAction: "none", opacity: disabled ? 0.5 : 1 }}
      onPointerMove={move} onPointerUp={() => setDrag(null)} onPointerLeave={() => setDrag(null)}
      role="img" aria-label="Fan curve"
    >
      {[0, 25, 50, 75, 100].map((p) => (
        <g key={p}>
          <line x1={pad.l} x2={w - pad.r} y1={y(p)} y2={y(p)} stroke="var(--line)" />
          <text x={pad.l - 8} y={y(p) + 4} textAnchor="end" fill="var(--muted)" fontSize="11" fontFamily="var(--mono)">{p}%</text>
        </g>
      ))}
      {[40, 60, 80, 100].map((t) => (
        <text key={t} x={x(t)} y={h - 6} textAnchor="middle" fill="var(--muted)" fontSize="11" fontFamily="var(--mono)">{t}°</text>
      ))}
      {temp != null && temp >= T0 && (
        <g>
          <line x1={x(Math.min(T1, temp))} x2={x(Math.min(T1, temp))} y1={pad.t} y2={h - pad.b} stroke="var(--text-2)" strokeDasharray="3 3" />
          <text x={x(Math.min(T1, temp)) + 6} y={pad.t + 10} fill="var(--text-2)" fontSize="11" fontFamily="var(--mono)">{temp}°</text>
        </g>
      )}
      <path d={path} fill="none" stroke="var(--accent)" strokeWidth="1.5" />
      {sorted.map(([t, p], i) => (
        <g key={i} style={{ cursor: disabled ? "default" : "grab" }} onPointerDown={(e) => { if (disabled) return; (e.target as Element).setPointerCapture?.(e.pointerId); setDrag(i); }}>
          <circle cx={x(t)} cy={y(p)} r="12" fill="transparent" />
          <circle cx={x(t)} cy={y(p)} r={drag === i ? 6 : 5} fill="var(--bg-deep)" stroke="var(--accent)" strokeWidth="1.5" />
          {drag === i && <text x={x(t)} y={y(p) - 12} textAnchor="middle" fill="var(--text)" fontSize="11" fontFamily="var(--mono)">{t}° · {p}%</text>}
        </g>
      ))}
    </svg>
  );
}
