"use client";

import { useReducedMotion } from "motion/react";
import { Flame, Plane } from "lucide-react";
import type { GoalsStatsResponse } from "@/lib/types";
import { formatPct } from "./date-utils";

interface FlightHeaderProps {
  stats: GoalsStatsResponse | null;
  loading: boolean;
}

export function FlightHeader({ stats, loading }: FlightHeaderProps) {
  const shouldReduceMotion = useReducedMotion();

  const score = stats?.today_score ?? null;
  const pct = score != null ? Math.round(score * 100) : 0;
  const clampedFraction = Math.max(0, Math.min(1, score ?? 0));
  const planned = stats?.today_planned_minutes ?? 0;
  const done = stats?.today_done_minutes ?? 0;
  const streak = stats?.current_streak ?? 0;
  const longestStreak = stats?.longest_streak ?? 0;

  // Quadratic Bezier point along flight path P0=(18,44), P1=(140,8), P2=(262,44)
  const t = clampedFraction;
  const oneMinusT = 1 - t;
  const markerX = oneMinusT * oneMinusT * 18 + 2 * oneMinusT * t * 140 + t * t * 262;
  const markerY = oneMinusT * oneMinusT * 44 + 2 * oneMinusT * t * 8 + t * t * 44;

  return (
    <section
      aria-label="Today's flight summary"
      className="rounded-2xl bg-[var(--bg-surface)] border border-[var(--border-subtle)] p-5 space-y-4"
    >
      <div className="flex flex-wrap items-start justify-between gap-4">
        <div className="space-y-1">
          <div className="flex items-center gap-2 text-xs uppercase tracking-wider font-semibold text-[var(--accent-course)]">
            <Plane className="h-3.5 w-3.5" aria-hidden="true" />
            <span>Today&apos;s flight</span>
            {stats?.today_date && (
              <span className="text-[var(--text-muted)] font-normal normal-case">
                · {stats.today_date}
              </span>
            )}
          </div>

          <h1
            className="text-2xl font-bold text-[var(--text-primary)] tabular-nums"
            data-testid="progress-you-gave"
          >
            {loading && !stats
              ? "Calculating flight..."
              : score == null
                ? "Rest day · 0m planned"
                : `You gave ${pct}%`}
          </h1>

          <p className="text-xs text-[var(--text-muted)]">
            {planned > 0
              ? `${done} of ${planned} planned min completed (${formatPct(score)})`
              : "No planned minutes scheduled today · rest days protect your streak"}
          </p>
        </div>

        <div className="flex items-center gap-3">
          <div
            className="rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] px-3.5 py-2 flex items-center gap-2.5"
            data-testid="streak-badge"
          >
            <Flame
              className={`h-4 w-4 ${
                streak > 0 ? "text-amber-400" : "text-[var(--text-muted)]"
              }`}
              aria-hidden="true"
            />
            <div>
              <p className="text-sm font-bold text-[var(--text-primary)] tabular-nums leading-tight">
                {streak} {streak === 1 ? "day" : "days"}
              </p>
              <p className="text-[11px] text-[var(--text-muted)] leading-tight">
                Streak · Best {longestStreak}d
              </p>
            </div>
          </div>
        </div>
      </div>

      {/* Flight trajectory arc */}
      <div className="rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] px-4 py-3">
        <div className="flex items-center justify-between text-[11px] text-[var(--text-muted)] mb-1">
          <span>0° Takeoff</span>
          <span className="font-medium text-[var(--accent-course)]">
            Target: 80% · 1° on course
          </span>
          <span>100%</span>
        </div>

        <svg
          viewBox="0 0 280 56"
          className="w-full h-14 overflow-visible"
          role="img"
          aria-label={
            score == null
              ? "Flight route on rest day: 0 planned minutes today"
              : `Flight route progress: ${pct}% completed toward today's course`
          }
        >
          <path
            d="M 18 44 Q 140 8 262 44"
            fill="none"
            stroke="var(--border-subtle)"
            strokeWidth="2.5"
            strokeDasharray="4 4"
          />
          <path
            d="M 18 44 Q 140 8 262 44"
            fill="none"
            stroke="var(--accent-course)"
            strokeWidth="3"
            strokeLinecap="round"
            pathLength={100}
            strokeDasharray="100"
            strokeDashoffset={100 - clampedFraction * 100}
            style={{
              transition: shouldReduceMotion
                ? "none"
                : "stroke-dashoffset 500ms ease-out",
            }}
          />
          <circle cx="18" cy="44" r="3.5" fill="var(--text-muted)" />
          <circle cx="262" cy="44" r="3.5" fill="var(--border-subtle)" />
          <g
            transform={`translate(${markerX.toFixed(1)}, ${markerY.toFixed(1)})`}
            style={{
              transition: shouldReduceMotion ? "none" : "transform 500ms ease-out",
            }}
          >
            <circle r="7" fill="var(--accent-course)" fillOpacity="0.22" />
            <circle r="4" fill="var(--accent-course)" />
          </g>
        </svg>
      </div>
    </section>
  );
}
