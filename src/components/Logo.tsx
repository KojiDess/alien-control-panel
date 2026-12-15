/** Alien Panel mark: a delta craft seen from above. Original artwork, not Dell's alien head. */
export function Logo({ size = 20 }: { size?: number }) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" aria-hidden>
      <path d="M12 2.5 22 19.5 15.2 16.8 12 21.5 8.8 16.8 2 19.5Z" fill="var(--accent)" />
      <path d="M12 8.5 14.6 14.2 12 13.2 9.4 14.2Z" fill="var(--bg-deep)" />
    </svg>
  );
}
