"use client";

import Link from "next/link";
import { useCallback, useEffect, useMemo, useState } from "react";
import { Check, ChevronDown, ChevronRight, Lock, RotateCcw, X } from "lucide-react";
import { useAuth } from "@/lib/auth-context";
import {
  ApiError,
  getDailyStatsApi,
  getGoalsStatsApi,
  getHeatmapStatsApi,
  getRadarStatsApi,
  listCoinLedgerApi,
  listGoalsApi,
  listTicksApi,
  undoTickApi,
  upsertTickApi,
} from "@/lib/api";
import type {
  ActionItem,
  CoinLedgerEntry,
  DailyStatsResponse,
  GoalsStatsResponse,
  HeatmapStatsResponse,
  RadarStatsResponse,
  TickItem,
  TickStatus,
} from "@/lib/types";
import { addDaysIso, formatIsoLocal, formatPct } from "@/components/progress/date-utils";
import { FlightHeader } from "@/components/progress/flight-header";
import {
  TrajectoryChart,
  type ChartRangeKey,
} from "@/components/progress/trajectory-chart";
import { RadarCard } from "@/components/progress/radar-card";
import { ConsistencyHeatmap } from "@/components/progress/consistency-heatmap";

function getLast7Dates(anchorIso?: string): string[] {
  const base = anchorIso || formatIsoLocal(new Date());
  const out: string[] = [];
  for (let i = 6; i >= 0; i--) {
    out.push(addDaysIso(base, -i));
  }
  return out;
}

interface KeyedResult<T> {
  key: string;
  data: T | null;
  error: string | null;
}

export default function ProgressPage() {
  const { user, updateCoinBalance } = useAuth();
  const isPremium = Boolean(user?.has_premium || user?.role === "admin");

  const [refreshNonce, setRefreshNonce] = useState(0);

  // Summary + goal chips
  const [goalsState, setGoalsState] = useState<KeyedResult<GoalsStatsResponse>>({
    key: "",
    data: null,
    error: null,
  });

  // Selection state
  const [selectedGoalChoice, setSelectedGoalChoice] = useState<string | "all" | null>(
    null
  );
  const [range, setRange] = useState<ChartRangeKey>("month");
  const [allWindowEnd, setAllWindowEnd] = useState<string | null>(null);

  // Trajectory
  const [dailyState, setDailyState] = useState<KeyedResult<DailyStatsResponse>>({
    key: "",
    data: null,
    error: null,
  });

  // Radar (premium only)
  const [radarState, setRadarState] = useState<KeyedResult<RadarStatsResponse>>({
    key: "",
    data: null,
    error: null,
  });

  // Heatmap
  const [heatmapYear, setHeatmapYear] = useState<number | "rolling">("rolling");
  const [heatmapState, setHeatmapState] = useState<KeyedResult<HeatmapStatsResponse>>({
    key: "",
    data: null,
    error: null,
  });

  // Details drawer (collapsed by default)
  const [detailsOpen, setDetailsOpen] = useState(false);
  const [actions, setActions] = useState<(ActionItem & { goalColor: string })[]>([]);
  const [ticks, setTicks] = useState<TickItem[]>([]);
  const [ledger, setLedger] = useState<CoinLedgerEntry[]>([]);
  const [detailsLoading, setDetailsLoading] = useState(false);
  const [detailsLoaded, setDetailsLoaded] = useState(false);
  const [bannerError, setBannerError] = useState<string | null>(null);

  const userKey = user ? `${user.id}:${isPremium ? "p" : "f"}:${refreshNonce}` : "";
  const goalsStats = goalsState.data;
  const goalsLoading = Boolean(userKey && goalsState.key !== userKey);

  useEffect(() => {
    if (!userKey) return;
    let cancelled = false;
    getGoalsStatsApi(30)
      .then((res) => {
        if (!cancelled) {
          setGoalsState({ key: userKey, data: res, error: null });
        }
      })
      .catch((err) => {
        if (!cancelled) {
          const msg = err instanceof ApiError ? err.message : "Failed to load goal stats.";
          setGoalsState({ key: userKey, data: null, error: msg });
          setBannerError(msg);
        }
      });
    return () => {
      cancelled = true;
    };
  }, [userKey]);

  const effectiveGoalId = useMemo<string | "all" | null>(() => {
    if (!goalsStats || goalsStats.goals.length === 0) return null;
    if (
      selectedGoalChoice &&
      (selectedGoalChoice === "all"
        ? isPremium
        : goalsStats.goals.some((g) => g.goal_id === selectedGoalChoice))
    ) {
      return selectedGoalChoice;
    }
    return isPremium ? "all" : goalsStats.goals[0]?.goal_id ?? null;
  }, [goalsStats, selectedGoalChoice, isPremium]);

  const dailyParams = useMemo(() => {
    if (!user || !goalsStats || !effectiveGoalId) return null;
    if (effectiveGoalId === "all" && !isPremium) return null;

    const anchor = goalsStats.today_date;
    let to = anchor;
    let from: string;

    if (range === "week") {
      from = addDaysIso(anchor, -6);
    } else if (range === "month") {
      from = addDaysIso(anchor, -29);
    } else if (range === "year") {
      from = addDaysIso(anchor, -364);
    } else if (isPremium) {
      const end = allWindowEnd && allWindowEnd <= anchor ? allWindowEnd : anchor;
      to = end;
      const earliest = goalsStats.earliest_available ?? addDaysIso(end, -365);
      const candidate = addDaysIso(end, -365);
      from = candidate < earliest ? earliest : candidate;
    } else {
      from = addDaysIso(anchor, -364);
    }

    if (!isPremium && goalsStats.earliest_available && from < goalsStats.earliest_available) {
      from = goalsStats.earliest_available;
    }

    return {
      key: `${user.id}:${effectiveGoalId}:${from}:${to}:${refreshNonce}`,
      from,
      to,
      goalId: effectiveGoalId === "all" ? undefined : effectiveGoalId,
    };
  }, [user, goalsStats, effectiveGoalId, range, allWindowEnd, isPremium, refreshNonce]);

  const dailyLoading =
    goalsLoading || Boolean(dailyParams && dailyState.key !== dailyParams.key);

  useEffect(() => {
    if (!dailyParams) return;
    let cancelled = false;
    getDailyStatsApi({
      from: dailyParams.from,
      to: dailyParams.to,
      goal_id: dailyParams.goalId,
    })
      .then((res) => {
        if (!cancelled) {
          setDailyState({ key: dailyParams.key, data: res, error: null });
        }
      })
      .catch((err) => {
        if (!cancelled) {
          setDailyState({
            key: dailyParams.key,
            data: null,
            error:
              err instanceof ApiError ? err.message : "Failed to load trajectory chart.",
          });
        }
      });
    return () => {
      cancelled = true;
    };
  }, [dailyParams]);

  // Radar request (premium only; never runs for free users)
  const radarGoalId = useMemo(() => {
    if (!isPremium || !goalsStats || goalsStats.goals.length === 0) return null;
    if (effectiveGoalId && effectiveGoalId !== "all") return effectiveGoalId;
    return goalsStats.goals[0]?.goal_id ?? null;
  }, [isPremium, goalsStats, effectiveGoalId]);

  const radarKey =
    user && isPremium && radarGoalId ? `${user.id}:${radarGoalId}:${refreshNonce}` : "";
  const radarLoading =
    (isPremium && goalsLoading) || Boolean(radarKey && radarState.key !== radarKey);

  useEffect(() => {
    if (!radarKey || !radarGoalId) return;
    let cancelled = false;
    getRadarStatsApi(radarGoalId, 30)
      .then((res) => {
        if (!cancelled) {
          setRadarState({ key: radarKey, data: res, error: null });
        }
      })
      .catch((err) => {
        if (!cancelled) {
          setRadarState({
            key: radarKey,
            data: null,
            error: err instanceof ApiError ? err.message : "Failed to load radar chart.",
          });
        }
      });
    return () => {
      cancelled = true;
    };
  }, [radarKey, radarGoalId]);

  const heatmapParams = useMemo(() => {
    if (!user || !goalsStats) return null;
    const anchorToday = goalsStats.today_date;
    let from: string;
    let to: string;
    if (heatmapYear === "rolling" || !isPremium) {
      to = anchorToday;
      from = addDaysIso(anchorToday, -364);
    } else {
      const currentYr = Number(anchorToday.slice(0, 4));
      from = `${heatmapYear}-01-01`;
      to = heatmapYear >= currentYr ? anchorToday : `${heatmapYear}-12-31`;
    }
    return {
      key: `${user.id}:${from}:${to}:${refreshNonce}`,
      from,
      to,
    };
  }, [user, goalsStats, heatmapYear, isPremium, refreshNonce]);

  const heatmapLoading =
    goalsLoading || Boolean(heatmapParams && heatmapState.key !== heatmapParams.key);

  useEffect(() => {
    if (!heatmapParams) return;
    let cancelled = false;
    getHeatmapStatsApi({ from: heatmapParams.from, to: heatmapParams.to })
      .then((res) => {
        if (!cancelled) {
          setHeatmapState({ key: heatmapParams.key, data: res, error: null });
        }
      })
      .catch((err) => {
        if (!cancelled) {
          setHeatmapState({
            key: heatmapParams.key,
            data: null,
            error: err instanceof ApiError ? err.message : "Failed to load heat map.",
          });
        }
      });
    return () => {
      cancelled = true;
    };
  }, [heatmapParams]);

  const todayIso = goalsStats?.today_date ?? formatIsoLocal(new Date());
  const dates = useMemo(() => getLast7Dates(todayIso), [todayIso]);

  const loadDetails = useCallback(async () => {
    setDetailsLoading(true);
    try {
      const [goals, tickList, ledgerList] = await Promise.all([
        listGoalsApi(false),
        listTicksApi(dates[0], dates[dates.length - 1]),
        listCoinLedgerApi(30, 0),
      ]);
      const flatActions: (ActionItem & { goalColor: string })[] = [];
      for (const g of goals) {
        for (const a of g.actions) {
          if (!a.is_archived) {
            flatActions.push({ ...a, goalColor: g.color_hex });
          }
        }
      }
      setActions(flatActions);
      setTicks(tickList);
      setLedger(ledgerList);
      setDetailsLoaded(true);
    } catch (err) {
      setBannerError(
        err instanceof ApiError ? err.message : "Failed to load habit details."
      );
    } finally {
      setDetailsLoading(false);
    }
  }, [dates]);

  const tickMap = useMemo(() => {
    const map = new Map<string, TickItem>();
    for (const t of ticks) {
      map.set(`${t.action_id}:${t.log_date}`, t);
    }
    return map;
  }, [ticks]);

  function handleToggleDetails() {
    const next = !detailsOpen;
    setDetailsOpen(next);
    if (next && !detailsLoaded && !detailsLoading) {
      void loadDetails();
    }
  }

  async function cycleCell(actionId: string, date: string) {
    const existing = tickMap.get(`${actionId}:${date}`);
    try {
      let nextStatus: TickStatus | null = null;
      if (!existing) nextStatus = "done";
      else if (existing.status === "done") nextStatus = "missed";
      else nextStatus = null;

      if (nextStatus) {
        const updated = await upsertTickApi(actionId, { date, status: nextStatus });
        updateCoinBalance(updated.coin_balance);
      } else {
        const undone = await undoTickApi(actionId, date);
        updateCoinBalance(undone.coin_balance);
      }

      await loadDetails();
      setRefreshNonce((n) => n + 1);
    } catch (err) {
      setBannerError(err instanceof ApiError ? err.message : "Failed to update grid tick.");
    }
  }

  function handleRangeChange(next: ChartRangeKey) {
    if (next === "all" && !isPremium) return;
    setRange(next);
    if (next === "all" && goalsStats) {
      setAllWindowEnd(goalsStats.today_date);
    }
  }

  function handleStepAllWindow(direction: "earlier" | "later") {
    if (!goalsStats) return;
    const currentEnd = allWindowEnd ?? goalsStats.today_date;
    if (direction === "earlier") {
      setAllWindowEnd(addDaysIso(currentEnd, -365));
    } else {
      const next = addDaysIso(currentEnd, 365);
      setAllWindowEnd(next > goalsStats.today_date ? goalsStats.today_date : next);
    }
  }

  const dailyStats = dailyParams ? dailyState.data : null;
  const dailyError = dailyParams ? dailyState.error : null;
  const radarStats = radarKey ? radarState.data : null;
  const radarError = radarKey ? radarState.error : null;
  const heatmapStats = heatmapParams ? heatmapState.data : null;
  const heatmapError = heatmapParams ? heatmapState.error : null;

  const canStepAllEarlier = Boolean(
    range === "all" &&
      isPremium &&
      goalsStats?.earliest_available &&
      dailyStats &&
      dailyStats.from > goalsStats.earliest_available
  );
  const canStepAllLater = Boolean(
    range === "all" &&
      isPremium &&
      goalsStats &&
      allWindowEnd &&
      allWindowEnd < goalsStats.today_date
  );

  const radarGoalName = useMemo(() => {
    if (!radarGoalId || !goalsStats) return null;
    return goalsStats.goals.find((g) => g.goal_id === radarGoalId)?.title ?? null;
  }, [radarGoalId, goalsStats]);

  return (
    <div className="space-y-6">
      {bannerError && (
        <div
          className="rounded-xl bg-red-500/10 border border-red-500/30 px-4 py-3 text-sm text-red-200 flex items-center justify-between gap-3"
          role="alert"
        >
          <span>{bannerError}</span>
          <button type="button" onClick={() => setBannerError(null)} aria-label="Dismiss">
            <X className="h-4 w-4" />
          </button>
        </div>
      )}

      {/* 1. Today's Flight + Streak */}
      <FlightHeader stats={goalsStats} loading={goalsLoading} />

      {/* 2. Goal Chips */}
      <section aria-label="Filter progress by goal" className="space-y-2">
        <div className="flex flex-wrap items-center gap-2">
          {isPremium ? (
            <button
              type="button"
              onClick={() => setSelectedGoalChoice("all")}
              data-testid="goal-chip-all"
              aria-pressed={effectiveGoalId === "all"}
              className={`px-3.5 py-2 rounded-xl text-xs font-semibold border transition ${
                effectiveGoalId === "all"
                  ? "bg-[var(--accent-course)]/15 border-[var(--accent-course)] text-[var(--text-primary)]"
                  : "bg-[var(--bg-surface)] border-[var(--border-subtle)] text-[var(--text-muted)] hover:text-[var(--text-primary)]"
              }`}
            >
              All goals
            </button>
          ) : (
            <button
              type="button"
              disabled
              data-testid="goal-chip-all-locked"
              title="All-goals chart requires Premium"
              className="px-3.5 py-2 rounded-xl text-xs font-semibold border bg-[var(--bg-surface)] border-[var(--border-subtle)] text-[var(--text-muted)] opacity-60 cursor-not-allowed inline-flex items-center gap-1.5"
            >
              <Lock className="h-3 w-3" aria-hidden="true" />
              <span>All goals · Premium</span>
            </button>
          )}

          {(goalsStats?.goals ?? []).map((goal) => {
            const active = effectiveGoalId === goal.goal_id;
            return (
              <button
                key={goal.goal_id}
                type="button"
                onClick={() => setSelectedGoalChoice(goal.goal_id)}
                aria-pressed={active}
                data-testid={`goal-chip-${goal.goal_id}`}
                className={`px-3.5 py-2 rounded-xl text-xs font-medium border transition inline-flex items-center gap-2 max-w-[260px] ${
                  active
                    ? "bg-[var(--accent-course)]/15 border-[var(--accent-course)] text-[var(--text-primary)]"
                    : "bg-[var(--bg-surface)] border-[var(--border-subtle)] text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                }`}
              >
                <span
                  className="h-2.5 w-2.5 rounded-full shrink-0"
                  style={{ backgroundColor: goal.color || "#10b981" }}
                  aria-hidden="true"
                />
                <span className="truncate">{goal.title}</span>
                <span className="font-mono tabular-nums text-[11px] opacity-80 shrink-0">
                  {formatPct(goal.avg_score)}
                </span>
              </button>
            );
          })}
        </div>
      </section>

      {/* 3. Bklit Area Trajectory Chart */}
      <TrajectoryChart
        data={dailyStats}
        goals={goalsStats?.goals ?? []}
        selectedGoalId={effectiveGoalId ?? (isPremium ? "all" : goalsStats?.goals[0]?.goal_id ?? "all")}
        range={range}
        onRangeChange={handleRangeChange}
        onStepAllWindow={handleStepAllWindow}
        canStepAllEarlier={canStepAllEarlier}
        canStepAllLater={canStepAllLater}
        isPremium={isPremium}
        loading={dailyLoading}
        error={dailyError}
      />

      {/* 4. Action Radar (Premium) */}
      <RadarCard
        isPremium={isPremium}
        radar={radarStats}
        loading={radarLoading}
        error={radarError}
        goalName={radarGoalName}
      />

      {/* 5. Consistency Heat Map */}
      <ConsistencyHeatmap
        heatmap={heatmapStats}
        selectedYear={heatmapYear}
        onSelectYear={(yr) => {
          if (yr !== "rolling" && !isPremium) return;
          setHeatmapYear(yr);
        }}
        isPremium={isPremium}
        loading={heatmapLoading}
        error={heatmapError}
      />

      {/* 6. Collapsed Details (7-Day Habit Grid & Coin Ledger) */}
      <section className="rounded-2xl bg-[var(--bg-surface)] border border-[var(--border-subtle)] overflow-hidden">
        <button
          type="button"
          onClick={handleToggleDetails}
          aria-expanded={detailsOpen}
          aria-controls="progress-details-panel"
          data-testid="progress-details-toggle"
          className="w-full px-5 py-4 flex items-center justify-between gap-3 text-left hover:bg-[var(--bg-canvas)]/40 transition focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-[var(--accent-course)]"
        >
          <div className="space-y-0.5">
            <h2 className="text-base font-bold text-[var(--text-primary)]">
              Details
            </h2>
            <p className="text-xs text-[var(--text-muted)]">
              Habit Grid &amp; Coin Ledger
            </p>
          </div>
          {detailsOpen ? (
            <ChevronDown className="h-4 w-4 text-[var(--text-muted)]" aria-hidden="true" />
          ) : (
            <ChevronRight className="h-4 w-4 text-[var(--text-muted)]" aria-hidden="true" />
          )}
        </button>

        {detailsOpen && (
          <div
            id="progress-details-panel"
            className="border-t border-[var(--border-subtle)] p-5 space-y-6"
          >
            {/* 7-Day Habit Grid */}
            <div className="space-y-4 overflow-x-auto">
              <h3 className="text-sm font-bold text-[var(--text-primary)]">
                7-Day Habit Grid
              </h3>
              {detailsLoading ? (
                <p className="text-sm text-[var(--text-muted)]">Loading grid...</p>
              ) : actions.length === 0 ? (
                <div className="space-y-3" data-testid="habit-grid-empty-state">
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
              ) : (
                <table className="w-full text-left border-collapse min-w-[520px]">
                  <thead>
                    <tr className="border-b border-[var(--border-subtle)] text-[11px] text-[var(--text-muted)]">
                      <th className="py-2 pr-3 font-medium">Action</th>
                      {dates.map((d) => (
                        <th key={d} className="py-2 px-1.5 text-center font-medium">
                          {d.slice(5)}
                        </th>
                      ))}
                    </tr>
                  </thead>
                  <tbody>
                    {actions.map((act) => (
                      <tr key={act.id} className="border-b border-[var(--border-subtle)]/50">
                        <td className="py-2.5 pr-3">
                          <div className="flex items-center gap-2">
                            <span
                              className="h-2.5 w-2.5 rounded-full shrink-0"
                              style={{ backgroundColor: act.goalColor }}
                            />
                            <span className="text-xs font-medium text-[var(--text-primary)]">
                              {act.title}
                            </span>
                          </div>
                        </td>
                        {dates.map((d) => {
                          const tick = tickMap.get(`${act.id}:${d}`);
                          const isDone = tick?.status === "done";
                          const isMissed = tick?.status === "missed";
                          return (
                            <td key={d} className="py-2 px-1.5 text-center">
                              <button
                                type="button"
                                onClick={() => void cycleCell(act.id, d)}
                                aria-label={`${act.title} on ${d}: ${tick?.status ?? "empty"}`}
                                className={`h-8 w-8 rounded-lg border inline-flex items-center justify-center transition ${
                                  isDone
                                    ? "bg-emerald-500 border-emerald-500 text-slate-950"
                                    : isMissed
                                      ? "bg-amber-500/20 border-amber-400 text-amber-300"
                                      : "bg-[var(--bg-canvas)] border-[var(--border-subtle)] text-[var(--text-muted)] hover:border-emerald-400"
                                }`}
                              >
                                {isDone ? (
                                  <Check className="h-4 w-4" />
                                ) : isMissed ? (
                                  <X className="h-4 w-4" />
                                ) : (
                                  <RotateCcw className="h-3 w-3 opacity-30" />
                                )}
                              </button>
                            </td>
                          );
                        })}
                      </tr>
                    ))}
                  </tbody>
                </table>
              )}
            </div>

            {/* Coin Ledger */}
            <div className="space-y-3">
              <h3 className="text-sm font-bold text-[var(--text-primary)]">
                Coin Ledger
              </h3>
              {ledger.length === 0 ? (
                <p className="text-sm text-[var(--text-muted)]">
                  No coin transactions yet.
                </p>
              ) : (
                <ul className="space-y-2">
                  {ledger.map((entry) => (
                    <li
                      key={entry.id}
                      className="rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] px-3.5 py-2.5 flex items-center justify-between gap-3"
                    >
                      <div className="min-w-0">
                        <p className="text-sm font-medium text-[var(--text-primary)] truncate">
                          {entry.description}
                        </p>
                        <p className="text-[11px] text-[var(--text-muted)]">
                          {entry.ref_type} · {new Date(entry.created_at).toLocaleString()}
                        </p>
                      </div>
                      <span
                        className={`font-game text-sm tabular-nums shrink-0 ${
                          entry.amount >= 0 ? "text-[var(--coin-gold)]" : "text-red-300"
                        }`}
                      >
                        {entry.amount >= 0 ? `+${entry.amount}` : entry.amount}
                      </span>
                    </li>
                  ))}
                </ul>
              )}
            </div>
          </div>
        )}
      </section>
    </div>
  );
}
