import { cn } from "@/lib/utils";

interface RouteProps {
  /** Normalized route progress between 0 and 1. Defaults to 1 (complete). */
  progress?: number | null;
  reducedMotion?: boolean;
  label?: string;
  className?: string;
}

export function Route({
  progress = 1,
  reducedMotion = false,
  label,
  className,
}: RouteProps) {
  const clamped = Math.max(0, Math.min(1, progress ?? 0));

  // Quadratic curve representing the 1° tilted trajectory from start dot to goal ring.
  const startX = 18;
  const startY = 44;
  const ctrlX = 140;
  const ctrlY = 12;
  const endX = 262;
  const endY = 24;

  const oneMinusT = 1 - clamped;
  const planeX =
    oneMinusT * oneMinusT * startX +
    2 * oneMinusT * clamped * ctrlX +
    clamped * clamped * endX;
  const planeY =
    oneMinusT * oneMinusT * startY +
    2 * oneMinusT * clamped * ctrlY +
    clamped * clamped * endY;

  // Tangent angle so the plane silhouette banks gently along the 1° climb.
  const dx = 2 * oneMinusT * (ctrlX - startX) + 2 * clamped * (endX - ctrlX);
  const dy = 2 * oneMinusT * (ctrlY - startY) + 2 * clamped * (endY - ctrlY);
  const angleDeg = (Math.atan2(dy, dx) * 180) / Math.PI;

  const accessibleProps = label
    ? ({ role: "img", "aria-label": label } as const)
    : ({ "aria-hidden": true } as const);

  return (
    <svg
      viewBox="0 0 280 56"
      fill="none"
      xmlns="http://www.w3.org/2000/svg"
      className={cn("w-full h-14 overflow-visible", className)}
      data-testid="route-svg"
      {...accessibleProps}
    >
      {/* Dashed flat baseline ("0° drift") */}
      <path
        d={`M ${startX} ${startY} L ${endX} ${startY}`}
        stroke="var(--border-subtle, #273045)"
        strokeWidth="2"
        strokeDasharray="4 4"
        strokeLinecap="round"
      />

      {/* Dashed full planned 1° tilted guide path */}
      <path
        d={`M ${startX} ${startY} Q ${ctrlX} ${ctrlY} ${endX} ${endY}`}
        stroke="var(--border-subtle, #273045)"
        strokeWidth="2.5"
        strokeDasharray="4 4"
        strokeLinecap="round"
      />

      {/* Solid achieved portion of the slightly tilted 1° route */}
      <path
        d={`M ${startX} ${startY} Q ${ctrlX} ${ctrlY} ${endX} ${endY}`}
        stroke="var(--accent-course, #34D399)"
        strokeWidth="3"
        strokeLinecap="round"
        pathLength={100}
        strokeDasharray="100"
        strokeDashoffset={100 - clamped * 100}
        style={{
          transition: reducedMotion ? "none" : "stroke-dashoffset 500ms ease-out",
        }}
      />

      {/* Start dot */}
      <circle cx={startX} cy={startY} r="4" fill="var(--text-muted, #94A3B8)" />

      {/* Goal ring */}
      <circle
        cx={endX}
        cy={endY}
        r="6.5"
        stroke={clamped >= 1 ? "#F5B942" : "var(--border-subtle, #475569)"}
        strokeWidth="2"
        fill={clamped >= 1 ? "rgba(245, 185, 66, 0.16)" : "none"}
      />
      <circle
        cx={endX}
        cy={endY}
        r="2.5"
        fill={clamped >= 1 ? "#F5B942" : "var(--text-muted, #64748B)"}
      />

      {/* Plane silhouette positioned along route */}
      <g
        transform={`translate(${planeX.toFixed(1)}, ${planeY.toFixed(1)}) rotate(${angleDeg.toFixed(1)})`}
        style={{
          transition: reducedMotion ? "none" : "transform 500ms ease-out",
        }}
      >
        <path
          d="M-7 -4.5L8 0L-7 4.5L-4.2 0L-7 -4.5Z"
          fill="#F4F6FB"
          stroke="#090B10"
          strokeWidth="1"
          strokeLinejoin="round"
        />
        <circle cx="-1.5" cy="0" r="1.4" fill="var(--accent-course, #34D399)" />
      </g>
    </svg>
  );
}
