/** The mark: a wind rotor seen from above, which is also an S. It turns while something is at work. */
export function Rotor({ size = 24, turning = false, className = "" }: { size?: number; turning?: boolean; className?: string }) {
  return (
    <svg viewBox="0 0 32 32" width={size} height={size} fill="none" strokeWidth={4.6} strokeLinecap="round" aria-hidden className={className}>
      <g className={turning ? "rotor turning" : "rotor"}>
        <path stroke="var(--accent)" d="M16 4.4a7.1 7.1 0 0 0 0 14.2" />
        <path stroke="currentColor" d="M16 27.6a7.1 7.1 0 0 0 0-14.2" />
      </g>
    </svg>
  );
}
