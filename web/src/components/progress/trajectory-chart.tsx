"use client";

import Link from "next/link";
import { useMemo } from "react";
import { useReducedMotion } from "motion/react";
import { Lock } from "lucide-react";
import { Area, AreaChart } from "@/components/charts/area-chart";
import { AreaChartLoading } from "@/components/charts/area-chart-loading";
import { Grid } from "@/components/charts/grid";
import { ChartTooltip } from "@/components/charts/tooltip/chart-tooltip";
import { XAxis } from "@/components/charts/x-axis";
import { YAxis } from "@/components/charts/y-axis";
import type { DailyStatsResponse, GoalStatSummary } from "@/lib/types";
import { parseIsoLocalNoon } from "./date-utils";

export type ChartRangeKey = "week" | "month" | "year" | "all";

interface TrajectoryChartProps {
  data: DailyStatsResponse | null;
  goals: GoalStatSummary[];
  selectedGoalId: string | "all";
  range: ChartRangeKey;
  onRangeChange: (next: ChartRangeKey) => void;
  onStepAllWindow?: (direction: "earlier" | "later") => void;
  canStepAllLater?: boolean;
  canStepAllEarlier?: boolean;
  isPremium: boolean;
  loading: boolean;
  error: string | null;
}

const RANGE_OPTIONS: { key: ChartRangeKey; label: string; premiumOnly?: boolean }[] = [
  { key: "week", label: "Week" },
  { key: "month", label: "Month" },
  { key: "year", label: "Year" },
  { key: "all", label: "All", premiumOnly: true },
];

export function TrajectoryChart({
  data,
  goals,
  selectedGoalId,
  range,
  onRangeChange,
  onStepAllWindow,
  canStepAllLater,
  canStepAllEarlier,
  isPremium,
  loading,
  error,
}: TrajectoryChartProps) {
  const shouldReduceMotion = useReducedMotion();

  const selectedGoal = useMemo(
    () =>
      selectedGoalId === "all"
        ? null
        : goals.find((g) => g.goal_id === selectedGoalId) ?? null,
    [goals, selectedGoalId]
  );

  const isMultiGoal = selectedGoalId === "all" && isPremium && (data?.goals.length ?? 0) > 0;

  const { chartRows, hasAnyPlanned, latestSummary } = useMemo(() => {
    if (!data) {
      return { chartRows: [], hasAnyPlanned: false, latestSummary: "No chart data loaded yet." };
    }

    if (isMultiGoal) {
      const rowMap = new Map<string, Record<string, unknown>>();
      let anyPlanned = false;

      for (const day of data.days) {
        if (day.planned_minutes > 0) anyPlanned = true;
        rowMap.set(day.date, {
          date: parseIsoLocalNoon(day.date),
          iso: day.date,
        });
      }

      for (const g of data.goals) {
        const key = `goal_${g.goal_id}`;
        for (const pt of g.days) {
          if (pt.planned_minutes > 0) anyPlanned = true;
          const row = rowMap.get(pt.date);
          if (row) {
            row[key] =
              pt.moving_avg_7d != null
                ? Math.round(pt.moving_avg_7d * 1000) / 10
                : 0;
          }
        }
      }

      const rows = Array.from(rowMap.values());
      const lastDay = data.days[data.days.length - 1];
      const latestAvg =
        lastDay?.moving_avg_7d != null
          ? `${Math.round(lastDay.moving_avg_7d * 100)}%`
          : "no active score";
      const summary = `All goals 7-day moving average trajectory from ${data.from} to ${data.to}. Latest overall average: ${latestAvg}. Target is 80%.`;
      return { chartRows: rows, hasAnyPlanned: anyPlanned, latestSummary: summary };
    }

    let anyPlanned = false;
    const rows = data.days.map((pt) => {
      if (pt.planned_minutes > 0) anyPlanned = true;
      return {
        date: parseIsoLocalNoon(pt.date),
        iso: pt.date,
        movingAvg:
          pt.moving_avg_7d != null
            ? Math.round(pt.moving_avg_7d * 1000) / 10
            : 0,
        dailyPct: pt.score != null ? Math.round(pt.score * 100) : null,
        planned: pt.planned_minutes,
        done: pt.done_minutes,
      };
    });

    const lastDay = data.days[data.days.length - 1];
    const latestAvg =
      lastDay?.moving_avg_7d != null
        ? `${Math.round(lastDay.moving_avg_7d * 100)}%`
        : "no active score";
    const label = selectedGoal?.title ?? "Selected goal";
    const summary = `${label} 7-day moving average trajectory from ${data.from} to ${data.to}. Latest moving average: ${latestAvg}. Target is 80%.`;
    return { chartRows: rows, hasAnyPlanned: anyPlanned, latestSummary: summary };
  }, [data, isMultiGoal, selectedGoal]);

  const seriesMeta = useMemo(() => {
    if (!data || !isMultiGoal) return [];
    return data.goals.map((g) => ({
      dataKey: `goal_${g.goal_id}`,
      title: g.goal_title,
      color: g.goal_color || "#10b981",
    }));
  }, [data, isMultiGoal]);

  const yDomainOverrides = useMemo(
    () => ({ left: [0, 100] as [number, number] }),
    []
  );

  const singleColor = selectedGoal?.color || "#10b981";

  return (
    <section
      aria-label="7-day moving average chart"
      className="rounded-2xl bg-[var(--bg-surface)] border border-[var(--border-subtle)] p-5 space-y-4"
      data-testid="trajectory-section"
    >
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h2 className="text-base font-bold text-[var(--text-primary)]">
            {selectedGoalId === "all"
              ? "All Goals Trajectory"
              : `${selectedGoal?.title ?? "Goal"} Trajectory`}
          </h2>
          <p className="text-xs text-[var(--text-muted)]">
            7-day moving average vs 80% course target
          </p>
        </div>

        <div className="flex flex-wrap items-center gap-1.5" role="tablist" aria-label="Chart date range">
          {RANGE_OPTIONS.map((opt) => {
            const locked = Boolean(opt.premiumOnly && !isPremium);
            const active = range === opt.key;
            return (
              <button
                key={opt.key}
                type="button"
                role="tab"
                aria-selected={active}
                disabled={locked}
                onClick={() => onRangeChange(opt.key)}
                data-testid={`range-tab-${opt.key}`}
                className={`px-3 py-1.5 rounded-lg text-xs font-medium inline-flex items-center gap-1.5 border transition ${
                  active
                    ? "bg-[var(--accent-course)]/15 border-[var(--accent-course)] text-[var(--text-primary)]"
                    : locked
                      ? "bg-[var(--bg-canvas)] border-[var(--border-subtle)] text-[var(--text-muted)] opacity-60 cursor-not-allowed"
                      : "bg-[var(--bg-canvas)] border-[var(--border-subtle)] text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                }`}
              >
                {opt.label}
                {locked && <Lock className="h-3 w-3" aria-hidden="true" />}
              </button>
            );
          })}
        </div>
      </div>

      {data?.history_limited && data.earliest_available && (
        <div
          className="rounded-xl bg-amber-500/10 border border-amber-500/30 px-3 py-2 text-xs text-amber-200 flex items-center justify-between gap-2"
          data-testid="free-history-limit-notice"
        >
          <span>
            Free plan shows up to 365 days (earliest {data.earliest_available}).
          </span>
          <span className="font-semibold">Premium unlocks full history</span>
        </div>
      )}

      {range === "all" && isPremium && onStepAllWindow && (canStepAllEarlier || canStepAllLater) && (
        <div className="flex items-center justify-between text-xs text-[var(--text-muted)]">
          <button
            type="button"
            onClick={() => onStepAllWindow("earlier")}
            disabled={!canStepAllEarlier}
            className="px-2.5 py-1 rounded-md border border-[var(--border-subtle)] disabled:opacity-40"
          >
            Earlier window
          </button>
          {data && (
            <span>
              {data.from} to {data.to}
            </span>
          )}
          <button
            type="button"
            onClick={() => onStepAllWindow("later")}
            disabled={!canStepAllLater}
            className="px-2.5 py-1 rounded-md border border-[var(--border-subtle)] disabled:opacity-40"
          >
            Later window
          </button>
        </div>
      )}

      {error ? (
        <p className="text-sm text-red-300" role="alert">
          {error}
        </p>
      ) : loading ? (
        <div data-testid="area-chart-loading">
          <AreaChartLoading
            loadingStyle="sweep"
            label="Loading trajectory"
            aspectRatio="2.4 / 1"
          />
        </div>
      ) : goals.length === 0 ? (
        <div
          className="py-8 text-center space-y-3"
          data-testid="trajectory-empty-state"
        >
          <p className="text-sm text-[var(--text-muted)]">
            Add a goal with + Goal on the Today screen.
          </p>
          <Link
            href="/today"
            className="inline-flex items-center justify-center rounded-xl bg-emerald-500 px-4 py-2 text-xs font-semibold text-slate-950 hover:bg-emerald-400 transition focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-emerald-400"
          >
            Add a goal
          </Link>
        </div>
      ) : !hasAnyPlanned && chartRows.length === 0 ? (
        <p className="text-sm text-[var(--text-muted)] py-8 text-center">
          No planned actions in this window yet.
        </p>
      ) : (
        <div className="space-y-3" data-testid="trajectory-chart-ready">
          <p className="sr-only">{latestSummary}</p>

          <div className="w-full min-h-[220px]">
            <AreaChart
              data={chartRows}
              xDataKey="date"
              aspectRatio="2.4 / 1"
              animationDuration={shouldReduceMotion ? 0 : 750}
              margin={{ top: 20, right: 16, bottom: 28, left: 42 }}
              yDomainOverrides={yDomainOverrides}
            >
              <Grid
                horizontal
                rowTickValues={[0, 25, 50, 75, 100]}
                highlightRowValues={[80]}
                highlightRowStroke="#f59e0b"
                highlightRowStrokeDasharray="5,4"
                highlightRowStrokeWidth={1.5}
                highlightRowStrokeOpacity={0.9}
              />
              <YAxis numTicks={5} formatValue={(v) => `${Math.round(v)}%`} />
              <XAxis numTicks={5} />

              {isMultiGoal ? (
                seriesMeta.map((series) => (
                  <Area
                    key={series.dataKey}
                    dataKey={series.dataKey}
                    fill={series.color}
                    stroke={series.color}
                    fillOpacity={0.14}
                    strokeWidth={2}
                  />
                ))
              ) : (
                <Area
                  dataKey="movingAvg"
                  fill={singleColor}
                  stroke={singleColor}
                  fillOpacity={0.28}
                  strokeWidth={2.5}
                />
              )}

              <ChartTooltip
                rows={(point) => {
                  if (isMultiGoal) {
                    return seriesMeta.map((s) => {
                      const val = Number(point[s.dataKey] ?? 0);
                      return {
                        color: s.color,
                        label: s.title,
                        value: `${val}%`,
                      };
                    });
                  }
                  const ma = Number(point.movingAvg ?? 0);
                  const daily =
                    typeof point.dailyPct === "number"
                      ? `Daily ${point.dailyPct}% (${String(point.done ?? 0)}/${String(point.planned ?? 0)}m)`
                      : "Rest day (0m planned)";
                  return [
                    {
                      color: singleColor,
                      label: "7-day avg",
                      value: `${ma}%`,
                    },
                    {
                      color: "#94a3b8",
                      label: daily,
                      value: "",
                    },
                  ];
                }}
              />
            </AreaChart>
          </div>

          <div className="flex flex-wrap items-center gap-4 text-xs text-[var(--text-muted)]">
            <span className="inline-flex items-center gap-1.5">
              <span
                className="inline-block w-4 border-t-2 border-dashed border-amber-400"
                aria-hidden="true"
              />
              <span>Target: 80% (7d moving avg)</span>
            </span>
            {isMultiGoal &&
              seriesMeta.map((s) => (
                <span key={s.dataKey} className="inline-flex items-center gap-1.5">
                  <span
                    className="h-2.5 w-2.5 rounded-full shrink-0"
                    style={{ backgroundColor: s.color }}
                    aria-hidden="true"
                  />
                  <span className="text-[var(--text-primary)]">{s.title}</span>
                </span>
              ))}
          </div>
        </div>
      )}
    </section>
  );
}
