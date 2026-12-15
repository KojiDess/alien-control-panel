import type { FanState } from "../types";
import { fmt } from "./controls";

/** Last 90 seconds of one fan: actual RPM as a line, the target as a dashed step. */
export function RpmTrace({ fan, height = 120 }: { fan: FanState; height?: number }) {
  const w = 600;
  const h = height;
  const pad = { t: 8, b: 18, l: 0, r: 44 };
  const n = fan.history.length;
  const max = fan.max || 1;
  const x = (i: number) => pad.l + (i / Math.max(1, n - 1)) * (w - pad.l - pad.r);
  const y = (rpm: number) => pad.t + (1 - Math.min(rpm, max) / max) * (h - pad.t - pad.b);
  const line = fan.history.map(([r], i) => `${i ? "L" : "M"}${x(i).toFixed(1)},${y(r).toFixed(1)}`).join("");
  const area = `${line}L${x(n - 1)},${y(0)}L${x(0)},${y(0)}Z`;
  let goal = "";
  fan.history.forEach(([, g], i) => {
    if (g == null) return;
    const prev = i > 0 ? fan.history[i - 1][1] : null;
    goal += `${prev == null ? "M" : "L"}${x(i).toFixed(1)},${y(g).toFixed(1)}`;
  });
  const ticks = [0, 0.5, 1].map((f) => Math.round(max * f));
  const last = fan.history[n - 1]?.[0] ?? 0;
  const gid = `trace-${fan.id}`;
  return (
    <svg className="trace" viewBox={`0 0 ${w} ${h}`} width="100%" role="img" aria-label={`${fan.label} speed over the last ${n} seconds`}>
      <defs>
        <linearGradient id={gid} x1="0" x2="0" y1="0" y2="1">
          <stop offset="0" stopColor="var(--accent)" stopOpacity="0.16" />
          <stop offset="1" stopColor="var(--accent)" stopOpacity="0" />
        </linearGradient>
      </defs>
      {ticks.map((t) => (
        <g key={t}>
          <line x1={0} x2={w - pad.r} y1={y(t)} y2={y(t)} stroke="var(--line)" />
          <text x={w - pad.r + 8} y={y(t) + 4} fill="var(--muted)" fontSize="11" fontFamily="var(--mono)">{t >= 1000 ? `${(t / 1000).toFixed(1)}k` : t}</text>
        </g>
      ))}
      <path d={area} fill={`url(#${gid})`} />
      {goal && <path d={goal} fill="none" stroke="var(--text-2)" strokeWidth="1" strokeDasharray="3 3" />}
      <path d={line} fill="none" stroke="var(--accent)" strokeWidth="1.5" strokeLinejoin="round" />
      <circle cx={x(n - 1)} cy={y(last)} r="3" fill="var(--accent)" />
      <text x={0} y={h - 2} fill="var(--muted)" fontSize="11" fontFamily="var(--mono)">−{n}s</text>
      <text x={w - pad.r} y={h - 2} fill="var(--muted)" fontSize="11" fontFamily="var(--mono)" textAnchor="end">now · {fmt(last)}</text>
    </svg>
  );
}
