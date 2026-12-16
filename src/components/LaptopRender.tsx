import type { DeviceView, LightInfo, LightRole } from "../types";
import { lightKey } from "../types";

export interface Placed {
  device: string;
  light: LightInfo;
}

const ROWS = [14, 14, 14, 13, 12, 9];

/** Where each light sits on the machine, by its role from the light setup, else guessed from its name. */
export function placeLights(devices: DeviceView[]) {
  const keyboard: Placed[] = [];
  const rear: { left?: Placed; right?: Placed; center: Placed[] } = { center: [] };
  let power: Placed | undefined;
  let logo: Placed | undefined;
  const other: Placed[] = [];
  for (const d of devices)
    for (const l of d.lights) {
      const p = { device: d.key, light: l };
      const n = l.name.toLowerCase();
      const is = (role: LightRole, names: RegExp) => (l.role ? l.role === role : names.test(n));
      if (l.keyboard) keyboard.push(p);
      else if (is("back", /back|rear|tron/)) {
        if (/left/.test(n) && !rear.left) rear.left = p;
        else if (/right/.test(n) && !rear.right) rear.right = p;
        else if (!rear.center.length) rear.center.push(p);
        else other.push(p);
      } else if (is("power", /power/) && !power) power = p;
      else if (is("head", /head|logo|alien/) && !logo) logo = p;
      else other.push(p);
    }
  keyboard.sort((a, b) => (a.light.position ?? 255) - (b.light.position ?? 255));
  return { keyboard, rear, power, logo, other };
}

const dim = (hex: string | undefined, b: number) => (hex && hex !== "#000000" ? { color: hex, o: 0.25 + 0.75 * (b / 100) } : null);

export function LaptopRender({ devices, colors, brightness, selected, onSelect }: {
  devices: DeviceView[]; colors: Record<string, string>; brightness: number; selected?: string; onSelect?: (key: string) => void;
}) {
  const pl = placeLights(devices);
  const col = (p?: Placed) => (p ? dim(colors[lightKey(p.device, p.light.id)], brightness) : null);
  const isSel = (p?: Placed) => !!p && selected === lightKey(p.device, p.light.id);
  const pick = (p?: Placed) => p && onSelect?.(lightKey(p.device, p.light.id));

  const kb = { x: 92, y: 104, w: 616, h: 232 };
  const zones = Math.max(1, pl.keyboard.length);
  const zoneOf = (cx: number) => Math.min(zones - 1, Math.floor(((cx - kb.x) / kb.w) * zones));
  const keys: { x: number; y: number; w: number; h: number; z: number }[] = [];
  const gap = 6;
  const rowH = (kb.h - gap * (ROWS.length - 1)) / ROWS.length;
  ROWS.forEach((count, r) => {
    const unit = (kb.w - gap * 13) / 14;
    const widths = Array.from({ length: count }, () => unit);
    let extra = kb.w - (unit * count + gap * (count - 1));
    if (r === ROWS.length - 1) { widths[3] += extra; extra = 0; } // space bar
    else { widths[0] += extra / 2; widths[count - 1] += extra / 2; }
    let x = kb.x;
    widths.forEach((w) => {
      keys.push({ x, y: kb.y + r * (rowH + gap), w, h: rowH, z: zoneOf(x + w / 2) });
      x += w + gap;
    });
  });

  const rearStrip = (p: Placed | undefined, x: number, w: number) => {
    const c = col(p);
    return (
      <g className={p ? "zone" : undefined} onClick={() => pick(p)}>
        {c && <rect x={x} y={22} width={w} height={14} rx={7} fill={c.color} opacity={c.o * 0.55} filter="url(#bloom)" />}
        <rect x={x} y={26} width={w} height={6} rx={3} fill={c ? c.color : "#2a2a2d"} opacity={c ? c.o : 1} />
        {isSel(p) && <rect x={x - 4} y={20} width={w + 8} height={18} rx={9} fill="none" stroke="var(--text)" strokeWidth={1.5} />}
      </g>
    );
  };

  const pc = col(pl.power);
  const lc = col(pl.logo);
  return (
    <svg viewBox="0 0 800 470" role="img" aria-label="Laptop lighting preview">
      <defs>
        <filter id="bloom" x="-50%" y="-50%" width="200%" height="200%"><feGaussianBlur stdDeviation="8" /></filter>
        <filter id="under" x="-20%" y="-20%" width="140%" height="140%"><feGaussianBlur stdDeviation="14" /></filter>
        <linearGradient id="deck" x1="0" y1="0" x2="0" y2="1">
          <stop offset="0" stopColor="#222225" />
          <stop offset="1" stopColor="#19191b" />
        </linearGradient>
      </defs>
      {/* rear lights sit behind the hinge */}
      {rearStrip(pl.rear.left, 64, 220)}
      {rearStrip(pl.rear.right, 516, 220)}
      {pl.rear.center.length > 0 && rearStrip(pl.rear.center[0], 300, 200)}
      {/* body */}
      <rect x={40} y={40} width={720} height={410} rx={22} fill="url(#deck)" stroke="rgba(237,237,237,0.10)" />
      <rect x={40} y={40} width={720} height={36} rx={18} fill="#141416" />
      <line x1={60} x2={740} y1={76} y2={76} stroke="rgba(237,237,237,0.06)" />
      {/* logo on the hinge */}
      <g className={pl.logo ? "zone" : undefined} onClick={() => pick(pl.logo)}>
        {lc && <ellipse cx={400} cy={58} rx={22} ry={12} fill={lc.color} opacity={lc.o * 0.5} filter="url(#bloom)" />}
        <path d="M400 47c-8 0-13 5-13 11 0 6 6 11 13 11s13-5 13-11c0-6-5-11-13-11zm-6 12l-4-3h5l3 3zm12 0h-4l3-3h5z" fill={lc ? lc.color : "#2f2f33"} opacity={lc ? lc.o : 1} />
        {isSel(pl.logo) && <rect x={380} y={42} width={40} height={32} rx={8} fill="none" stroke="var(--text)" strokeWidth={1.5} />}
      </g>
      {/* light bleeding under the keys */}
      {pl.keyboard.map((p, z) => {
        const c = col(p);
        if (!c) return null;
        const zw = kb.w / zones;
        return <rect key={z} x={kb.x + z * zw + 8} y={kb.y + 8} width={zw - 16} height={kb.h - 16} rx={20} fill={c.color} opacity={c.o * 0.32} filter="url(#under)" />;
      })}
      {keys.map((k, i) => {
        const p = pl.keyboard[k.z];
        const c = col(p);
        return (
          <g key={i} className={p ? "zone" : undefined} onClick={() => pick(p)}>
            <rect x={k.x} y={k.y} width={k.w} height={k.h} rx={5} fill="#101012" stroke={c ? c.color : "rgba(237,237,237,0.08)"} strokeOpacity={c ? c.o * 0.9 : 1} />
            {c && <rect x={k.x + k.w / 2 - 4} y={k.y + k.h / 2 - 1} width={8} height={2} rx={1} fill={c.color} opacity={c.o} />}
          </g>
        );
      })}
      {pl.keyboard.map((p, z) =>
        isSel(p) ? <rect key={z} x={kb.x + (z * kb.w) / zones - 4} y={kb.y - 4} width={kb.w / zones + 8} height={kb.h + 8} rx={8} fill="none" stroke="var(--text)" strokeWidth={1.5} /> : null,
      )}
      {/* power button, top right */}
      <g className={pl.power ? "zone" : undefined} onClick={() => pick(pl.power)}>
        {pc && <circle cx={690} cy={90} r={10} fill={pc.color} opacity={pc.o * 0.6} filter="url(#bloom)" />}
        <rect x={676} y={84} width={28} height={12} rx={6} fill="#101012" stroke={pc ? pc.color : "rgba(237,237,237,0.12)"} strokeOpacity={pc ? pc.o : 1} />
        {isSel(pl.power) && <rect x={670} y={78} width={40} height={24} rx={10} fill="none" stroke="var(--text)" strokeWidth={1.5} />}
      </g>
      {/* touchpad */}
      <rect x={300} y={356} width={200} height={78} rx={10} fill="#1c1c1f" stroke="rgba(237,237,237,0.08)" />
      {/* lights whose place is unknown: numbered dots on both sides of the touchpad */}
      {pl.other.slice(0, 32).map((p, i) => {
        const c = col(p);
        const cx = (i % 16 < 8 ? 78 : 540) + (i % 8) * 26;
        const cy = 374 + Math.floor(i / 16) * 36;
        return (
          <g key={lightKey(p.device, p.light.id)} className="zone" onClick={() => pick(p)}>
            <title>{p.light.name}</title>
            {c && <circle cx={cx} cy={cy} r={9} fill={c.color} opacity={c.o * 0.6} filter="url(#bloom)" />}
            <circle cx={cx} cy={cy} r={7} fill={c ? c.color : "#101012"} fillOpacity={c ? c.o : 1} stroke="rgba(237,237,237,0.2)" />
            <text x={cx} y={cy + 19} textAnchor="middle" fontSize={9} fill="var(--muted)">{p.light.id}</text>
            {isSel(p) && <circle cx={cx} cy={cy} r={11} fill="none" stroke="var(--text)" strokeWidth={1.5} />}
          </g>
        );
      })}
    </svg>
  );
}
