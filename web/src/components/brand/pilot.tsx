import { cn } from "@/lib/utils";

export type PilotExpression = "focus" | "cheer" | "rest";

interface PilotProps {
  size?: number;
  expression?: PilotExpression;
  label?: string;
  className?: string;
}

export function Pilot({
  size = 64,
  expression = "focus",
  label,
  className,
}: PilotProps) {
  const mouthPath =
    expression === "cheer"
      ? "M25 46.5C27.2 50 31 51.5 34.8 50C36.6 49.3 38 48 39 46.5"
      : expression === "rest"
        ? "M27 47.5C29.5 48.2 34.5 48.2 37 47.5"
        : "M27 47.5H37";

  const accessibleProps = label
    ? ({ role: "img", "aria-label": label } as const)
    : ({ "aria-hidden": true } as const);

  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 64 64"
      fill="none"
      xmlns="http://www.w3.org/2000/svg"
      className={cn("shrink-0", className)}
      data-testid={`pilot-svg-${expression}`}
      {...accessibleProps}
    >
      {/* Ambient cockpit halo */}
      <circle
        cx="32"
        cy="34"
        r="26"
        fill="#121620"
        stroke={expression === "cheer" ? "#34D399" : "#273045"}
        strokeWidth="2"
      />

      {/* Collar / flight scarf hint */}
      <path
        d="M17 55C19.5 49.5 25 47 32 47C39 47 44.5 49.5 47 55"
        fill="#1B2232"
        stroke="#273045"
        strokeWidth="1.8"
        strokeLinecap="round"
      />
      <path
        d="M27 51L32 54.5L37 51"
        stroke="#34D399"
        strokeWidth="2"
        strokeLinecap="round"
        strokeLinejoin="round"
      />

      {/* Round head */}
      <circle
        cx="32"
        cy="35"
        r="16.5"
        fill="#1D2434"
        stroke="#94A3B8"
        strokeWidth="1.8"
      />

      {/* Flat pilot cap crown and visor */}
      <path
        d="M16 25C16 16.5 23 11 32 11C41 11 48 16.5 48 25H16Z"
        fill="#0F141F"
        stroke="#334155"
        strokeWidth="1.8"
        strokeLinejoin="round"
      />
      <path
        d="M13 24.5H51"
        stroke="#34D399"
        strokeWidth="2.6"
        strokeLinecap="round"
      />
      {/* Cap 1-degree wing emblem */}
      <circle cx="32" cy="18" r="2.4" fill="#F5B942" />

      {/* Aviator goggles strap */}
      <path d="M15.5 31.5H19M45 31.5H48.5" stroke="#475569" strokeWidth="2.4" strokeLinecap="round" />

      {/* Left & right goggle frames */}
      <rect
        x="18.5"
        y="26.5"
        width="12"
        height="9.5"
        rx="4.2"
        fill="#090B10"
        stroke="#94A3B8"
        strokeWidth="1.8"
      />
      <rect
        x="33.5"
        y="26.5"
        width="12"
        height="9.5"
        rx="4.2"
        fill="#090B10"
        stroke="#94A3B8"
        strokeWidth="1.8"
      />
      {/* Goggle bridge */}
      <path d="M30.5 31H33.5" stroke="#94A3B8" strokeWidth="1.8" />

      {/* Pupils per expression */}
      {expression === "rest" ? (
        <>
          <path d="M21.5 31.5C23 32.8 26 32.8 27.5 31.5" stroke="#94A3B8" strokeWidth="1.8" strokeLinecap="round" />
          <path d="M36.5 31.5C38 32.8 41 32.8 42.5 31.5" stroke="#94A3B8" strokeWidth="1.8" strokeLinecap="round" />
        </>
      ) : (
        <>
          <circle
            cx={expression === "cheer" ? 24.5 : 25}
            cy={expression === "cheer" ? 30.8 : 31.2}
            r="2"
            fill={expression === "cheer" ? "#34D399" : "#F4F6FB"}
          />
          <circle
            cx={expression === "cheer" ? 39.5 : 40}
            cy={expression === "cheer" ? 30.8 : 31.2}
            r="2"
            fill={expression === "cheer" ? "#34D399" : "#F4F6FB"}
          />
        </>
      )}

      {/* Expression mouth */}
      <path
        d={mouthPath}
        stroke={expression === "cheer" ? "#F5B942" : "#CBD5E1"}
        strokeWidth="2.2"
        strokeLinecap="round"
        fill="none"
      />
    </svg>
  );
}
