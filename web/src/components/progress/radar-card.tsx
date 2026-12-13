"use client";

import { useMemo } from "react";
import { useReducedMotion } from "motion/react";
import { AlertTriangle, Lock } from "lucide-react";
import { RadarArea } from "@/components/charts/radar-area";
import { RadarAxis } from "@/components/charts/radar-axis";
import { RadarChart } from "@/components/charts/radar-chart";
import type { RadarData, RadarMetric } from "@/components/charts/radar-context";
import { RadarGrid } from "@/components/charts/radar-grid";
import { RadarLabels } from "@/components/charts/radar-labels";
import type { RadarStatsResponse } from "@/lib/types";

interface RadarCardProps {
  isPremium: boolean;
  radar: RadarStatsResponse | null;
  loading: boolean;
  error: string | null;
  goalName?: string | null;
}

function truncateAxisLabel(title: string): string {
  const clean = title.trim();
  if (clean.length <= 14) return clean;
  return `${clean.slice(0, 12)}…`;
}

export function RadarCard({
  isPremium,
  radar,
  loading,
  error,
  goalName,
}: RadarCardProps) {
  const shouldReduceMotion = useReducedMotion();

  const { metrics, data, srSummary } = useMemo(() => {
    if (!radar || !radar.sufficient_actions) {
      return { metrics: [] as RadarMetric[], data: [] as RadarData[], srSummary: "" };
    }
    const nextMetrics: RadarMetric[] = radar.actions.map((a) => ({
      key: a.action_id,
      label: truncateAxisLabel(a.title),
    }));
    const values: Record<string, number> = {};
    for (const a of radar.actions) {
      values[a.action_id] = Math.round(a.rate * 100);
    }
    const nextData: RadarData[] = [
      {
        label: radar.goal_title,
        color: radar.goal_color || "#10b981",
        values,
      },
    ];
    const parts = radar.actions.map(
      (a) => `${a.title}: ${Math.round(a.rate * 100)}% (${a.days_done}/${a.days_active} days)`
    );
    const weakest = radar.weakest_action
      ? ` Weakest action is ${radar.weakest_action.title} at ${Math.round(radar.weakest_action.rate * 100)}%.`
      : "";
    return {
      metrics: nextMetrics,
      data: nextData,
      srSummary: `Action radar for ${radar.goal_title} over last ${radar.days} days. ${parts.join("; ")}.${weakest}`,
    };
  }, [radar]);

  return (
    <section
      aria-label="Action radar"
      className="rounded-2xl bg-[var(--bg-surface)] border border-[var(--border-subtle)] p-5 space-y-4"
      data-testid="radar-section"
    >
      <div className="flex items-start justify-between gap-3">
        <div>
          <h2 className="text-base font-bold text-[var(--text-primary)]">
            Action Radar
          </h2>
          <p className="text-xs text-[var(--text-muted)]">
            {isPremium
              ? `30-day completion rate per action${
                  radar?.goal_title
                    ? ` · ${radar.goal_title}`
                    : goalName
                      ? ` · ${goalName}`
                      : ""
                }`
              : "Per-action balance & weakest habit finder"}
          </p>
        </div>

        {!isPremium && (
          <span className="inline-flex items-center gap-1 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] px-2.5 py-1 text-[11px] font-medium text-[var(--text-muted)]">
            <Lock className="h-3 w-3" aria-hidden="true" />
            Premium
          </span>
        )}
      </div>

      {!isPremium ? (
        <div
          className="rounded-xl bg-[var(--bg-canvas)] border border-dashed border-[var(--border-subtle)] p-6 text-center space-y-1.5"
          data-testid="radar-locked-card"
        >
          <p className="text-sm font-medium text-[var(--text-primary)]">
            Unlock Action Radar with Premium
          </p>
          <p className="text-xs text-[var(--text-muted)]">
            Spot which daily action lifts or drags each goal over the last 30 days.
          </p>
        </div>
      ) : error ? (
        <p className="text-sm text-red-300" role="alert">
          {error}
        </p>
      ) : loading ? (
        <div className="h-64 rounded-xl bg-[var(--bg-canvas)] animate-pulse" />
      ) : !radar ? (
        <p className="text-sm text-[var(--text-muted)] py-6 text-center">
          Select a goal to inspect its action radar.
        </p>
      ) : !radar.sufficient_actions ? (
        <div
          className="rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] p-6 text-center"
          data-testid="radar-insufficient-actions"
        >
          <p className="text-sm font-medium text-[var(--text-primary)]">
            Add 3 actions to see your radar
          </p>
          <p className="text-xs text-[var(--text-muted)] mt-1">
            {radar.goal_title} currently has {radar.actions.length} active{" "}
            {radar.actions.length === 1 ? "action" : "actions"}.
          </p>
        </div>
      ) : (
        <div className="space-y-3" data-testid="radar-chart-ready">
          <p className="sr-only">{srSummary}</p>

          <div className="mx-auto max-w-[340px]">
            <RadarChart
              data={data}
              metrics={metrics}
              size={300}
              margin={64}
              animate={!shouldReduceMotion}
            >
              <RadarGrid />
              <RadarAxis />
              <RadarLabels />
              <RadarArea
                index={0}
                color={radar.goal_color || "#10b981"}
                showPoints
                showStroke
              />
            </RadarChart>
          </div>

          {radar.weakest_action && (
            <div
              className="rounded-xl bg-amber-500/10 border border-amber-500/30 px-3.5 py-2.5 flex items-center justify-between gap-3"
              data-testid="radar-weakest-action"
            >
              <div className="flex items-center gap-2 min-w-0">
                <AlertTriangle
                  className="h-4 w-4 text-amber-400 shrink-0"
                  aria-hidden="true"
                />
                <div className="min-w-0">
                  <p className="text-xs text-amber-200 font-semibold">
                    Weakest action
                  </p>
                  <p className="text-sm font-medium text-[var(--text-primary)] truncate">
                    {radar.weakest_action.title}
                  </p>
                </div>
              </div>
              <span className="text-xs font-mono tabular-nums text-amber-200 shrink-0">
                {Math.round(radar.weakest_action.rate * 100)}% (
                {radar.weakest_action.days_done}/{radar.weakest_action.days_active}d)
              </span>
            </div>
          )}

          <ul className="grid grid-cols-1 sm:grid-cols-2 gap-1.5 text-xs">
            {radar.actions.map((a) => (
              <li
                key={a.action_id}
                className="flex items-center justify-between gap-2 rounded-lg bg-[var(--bg-canvas)] px-2.5 py-1.5"
              >
                <span className="truncate text-[var(--text-primary)]">{a.title}</span>
                <span className="font-mono tabular-nums text-[var(--text-muted)] shrink-0">
                  {Math.round(a.rate * 100)}%
                </span>
              </li>
            ))}
          </ul>
        </div>
      )}
    </section>
  );
}
