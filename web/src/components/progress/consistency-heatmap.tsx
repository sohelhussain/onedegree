"use client";

import { useMemo } from "react";
import { useReducedMotion } from "motion/react";
import { Lock } from "lucide-react";
import {
  HeatmapCells,
  HeatmapChart,
  HeatmapInteractionProvider,
  HeatmapLegend,
  HeatmapTooltip,
  HeatmapXAxis,
  HeatmapYAxis,
  levelStylesFromColors,
  type HeatmapLevelColors,
} from "@/components/charts/heatmap";
import type { HeatmapStatsResponse } from "@/lib/types";
import { buildHeatmapColumns, formatIsoLocal, formatPct } from "./date-utils";

const LEVEL_COLORS: HeatmapLevelColors = [
  "var(--border-subtle)",
  "#065f46",
  "#047857",
  "#10b981",
  "#34d399",
];

interface ConsistencyHeatmapProps {
  heatmap: HeatmapStatsResponse | null;
  selectedYear: number | "rolling";
  onSelectYear: (year: number | "rolling") => void;
  isPremium: boolean;
  loading: boolean;
  error: string | null;
}

export function ConsistencyHeatmap({
  heatmap,
  selectedYear,
  onSelectYear,
  isPremium,
  loading,
  error,
}: ConsistencyHeatmapProps) {
  const shouldReduceMotion = useReducedMotion();

  const { columns, byDate } = useMemo(
    () => buildHeatmapColumns(heatmap?.days ?? []),
    [heatmap]
  );

  const yearOptions = useMemo(() => {
    const currentYear = Number((heatmap?.to ?? new Date().toISOString().slice(0, 10)).slice(0, 4));
    const earliestYear = heatmap?.earliest_available
      ? Number(heatmap.earliest_available.slice(0, 4))
      : currentYear;
    const years: number[] = [];
    for (let y = currentYear; y >= earliestYear; y--) {
      years.push(y);
    }
    return { currentYear, years };
  }, [heatmap]);

  const srSummary = useMemo(() => {
    if (!heatmap) return "Consistency heat map loading.";
    const active = heatmap.days.filter((d) => d.planned_minutes > 0);
    const highDays = active.filter((d) => d.level === 4).length;
    return `Consistency heat map from ${heatmap.from} to ${heatmap.to}: ${active.length} active days, ${highDays} days above 75%.`;
  }, [heatmap]);

  return (
    <section
      aria-label="Consistency heat map"
      className="rounded-2xl bg-[var(--bg-surface)] border border-[var(--border-subtle)] p-5 space-y-4"
      data-testid="heatmap-section"
    >
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h2 className="text-base font-bold text-[var(--text-primary)]">
            Consistency Heat Map
          </h2>
          <p className="text-xs text-[var(--text-muted)]">
            All goals daily effort ({heatmap ? `${heatmap.from} to ${heatmap.to}` : "365 days"})
          </p>
        </div>

        <div className="flex flex-wrap items-center gap-1.5" aria-label="Heat map year filter">
          <button
            type="button"
            onClick={() => onSelectYear("rolling")}
            data-testid="heatmap-year-rolling"
            className={`px-2.5 py-1 rounded-lg text-xs font-medium border transition ${
              selectedYear === "rolling"
                ? "bg-[var(--accent-course)]/15 border-[var(--accent-course)] text-[var(--text-primary)]"
                : "bg-[var(--bg-canvas)] border-[var(--border-subtle)] text-[var(--text-muted)]"
            }`}
          >
            Last 365d
          </button>

          {isPremium ? (
            yearOptions.years.map((yr) => (
              <button
                key={yr}
                type="button"
                onClick={() => onSelectYear(yr)}
                data-testid={`heatmap-year-${yr}`}
                className={`px-2.5 py-1 rounded-lg text-xs font-medium border transition ${
                  selectedYear === yr
                    ? "bg-[var(--accent-course)]/15 border-[var(--accent-course)] text-[var(--text-primary)]"
                    : "bg-[var(--bg-canvas)] border-[var(--border-subtle)] text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                }`}
              >
                {yr}
              </button>
            ))
          ) : (
            <span
              className="inline-flex items-center gap-1 rounded-lg bg-[var(--bg-canvas)] border border-[var(--border-subtle)] px-2.5 py-1 text-xs text-[var(--text-muted)] opacity-70"
              data-testid="heatmap-past-years-locked"
            >
              <Lock className="h-3 w-3" aria-hidden="true" />
              Past years · Premium
            </span>
          )}
        </div>
      </div>

      {error ? (
        <p className="text-sm text-red-300" role="alert">
          {error}
        </p>
      ) : loading ? (
        <div className="h-36 rounded-xl bg-[var(--bg-canvas)] animate-pulse" />
      ) : columns.length === 0 ? (
        <p className="text-sm text-[var(--text-muted)] py-6 text-center">
          No history in this date window yet.
        </p>
      ) : (
        <div className="space-y-2 overflow-x-auto" data-testid="heatmap-chart-ready">
          <p className="sr-only">{srSummary}</p>

          <HeatmapInteractionProvider>
            <div className="min-w-[640px]">
              <HeatmapChart
                data={columns}
                layout="fluid"
                levelColors={LEVEL_COLORS}
                animate={!shouldReduceMotion}
                margin={{ top: 24, right: 12, bottom: 8, left: 36 }}
              >
                <HeatmapYAxis tickFilter="odd" labelFormat="full" />
                <HeatmapXAxis />
                <HeatmapCells cornerRadius={2} />
                <HeatmapTooltip
                  instant={Boolean(shouldReduceMotion)}
                  formatLabel={(_count, date) => {
                    const iso = formatIsoLocal(date);
                    const stat = byDate.get(iso);
                    if (!stat || stat.planned_minutes === 0) {
                      return "Rest day (0m planned)";
                    }
                    return `${formatPct(stat.score)} (${stat.done_minutes}/${stat.planned_minutes}m)`;
                  }}
                />
              </HeatmapChart>
            </div>

            <div className="flex flex-wrap items-center justify-between gap-2 pt-1">
              <span className="text-[11px] text-[var(--text-muted)]">
                Levels: 0% · ≤25% · ≤50% · ≤75% · &gt;75%
              </span>
              <HeatmapLegend
                lessLabel="0%"
                moreLabel="100%"
                levelStyles={levelStylesFromColors(LEVEL_COLORS)}
              />
            </div>
          </HeatmapInteractionProvider>
        </div>
      )}
    </section>
  );
}
