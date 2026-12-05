"use client";

import { useCallback, useEffect, useMemo, useState } from "react";
import { Check, LineChart, RotateCcw, X } from "lucide-react";
import { useAuth } from "@/lib/auth-context";
import {
  ApiError,
  listCoinLedgerApi,
  listGoalsApi,
  listTicksApi,
  listTodosApi,
  undoTickApi,
  upsertTickApi,
} from "@/lib/api";
import type { CoinLedgerEntry, GoalWithActions, TickItem } from "@/lib/types";
import { CoinIcon } from "@/components/brand/coin-icon";

function addDaysIso(isoDate: string, days: number): string {
  const [y, m, d] = isoDate.split("-").map(Number);
  const dt = new Date(Date.UTC(y, m - 1, d + days));
  return dt.toISOString().slice(0, 10);
}

export default function ProgressPage() {
  const { user, updateCoinBalance } = useAuth();
  const [goals, setGoals] = useState<GoalWithActions[]>([]);
  const [ticks, setTicks] = useState<TickItem[]>([]);
  const [ledger, setLedger] = useState<CoinLedgerEntry[]>([]);
  const [dates, setDates] = useState<string[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);

  const loadData = useCallback(async () => {
    try {
      setError(null);
      const todosToday = await listTodosApi();
      const today = todosToday.date;
      const from = addDaysIso(today, -6);

      const dayList: string[] = [];
      for (let i = -6; i <= 0; i++) {
        dayList.push(addDaysIso(today, i));
      }
      setDates(dayList);

      const [goalsRes, ticksRes, ledgerRes] = await Promise.all([
        listGoalsApi(false),
        listTicksApi(from, today),
        listCoinLedgerApi(50, 0),
      ]);

      setGoals(goalsRes);
      setTicks(ticksRes);
      setLedger(ledgerRes);
      updateCoinBalance(todosToday.coin_balance);
    } catch (err) {
      setError(err instanceof ApiError ? err.message : "Could not load progress");
    } finally {
      setLoading(false);
    }
  }, [updateCoinBalance]);

  useEffect(() => {
    let active = true;
    async function init() {
      if (active) {
        await loadData();
      }
    }
    void init();
    return () => {
      active = false;
    };
  }, [loadData]);

  const tickMap = useMemo(() => {
    const map = new Map<string, TickItem>();
    for (const t of ticks) {
      map.set(`${t.action_id}:${t.log_date}`, t);
    }
    return map;
  }, [ticks]);

  async function cycleCell(actionId: string, date: string) {
    const key = `${actionId}:${date}`;
    const existing = tickMap.get(key);
    try {
      setError(null);
      if (!existing) {
        const res = await upsertTickApi(actionId, { date, status: "done" });
        updateCoinBalance(res.coin_balance);
      } else if (existing.status === "done") {
        const res = await upsertTickApi(actionId, { date, status: "missed" });
        updateCoinBalance(res.coin_balance);
      } else {
        const res = await undoTickApi(actionId, date);
        updateCoinBalance(res.coin_balance);
      }
      await loadData();
    } catch (err) {
      setError(err instanceof ApiError ? err.message : "Could not update tick");
    }
  }

  const actions = useMemo(
    () =>
      goals.flatMap((g) =>
        g.actions
          .filter((a) => !a.is_archived)
          .map((a) => ({ ...a, goalTitle: g.title, goalColor: g.color_hex }))
      ),
    [goals]
  );

  return (
    <div className="space-y-6">
      <section className="rounded-2xl bg-[var(--bg-surface)] border border-[var(--border-subtle)] p-5 flex items-center justify-between">
        <div className="space-y-1">
          <p className="text-xs uppercase tracking-wider text-[var(--accent-course)] font-semibold flex items-center gap-1.5">
            <LineChart className="h-3.5 w-3.5" />
            <span>Last 7 Days</span>
          </p>
          <h1 className="text-xl font-bold text-[var(--text-primary)]">Habit Grid &amp; Coin Ledger</h1>
          <p className="text-xs text-[var(--text-muted)]">
            Click any cell to cycle: empty → done → missed → undo. Only today awards coins.
          </p>
        </div>
        <div className="inline-flex items-center gap-2 px-3 py-1.5 rounded-full bg-amber-500/10 border border-amber-500/30">
          <CoinIcon size={18} />
          <span className="font-game text-sm text-[var(--coin-gold)] tabular-nums">
            {user?.coin_balance ?? 0}
          </span>
        </div>
      </section>

      {error && (
        <div
          role="alert"
          className="rounded-xl bg-red-500/10 border border-red-500/30 px-4 py-3 text-sm text-red-200 flex items-center justify-between"
        >
          <span>{error}</span>
          <button type="button" onClick={() => setError(null)} aria-label="Dismiss">
            <X className="h-4 w-4" />
          </button>
        </div>
      )}

      {/* 7-Day Habit Grid */}
      <section className="rounded-2xl bg-[var(--bg-surface)] border border-[var(--border-subtle)] p-5 space-y-4 overflow-x-auto">
        <h2 className="text-base font-bold text-[var(--text-primary)]">7-Day Habit Grid</h2>
        {loading ? (
          <p className="text-sm text-[var(--text-muted)]">Loading grid...</p>
        ) : actions.length === 0 ? (
          <p className="text-sm text-[var(--text-muted)]">
            Create a goal and daily action on the Goals tab to see your habit grid.
          </p>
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
      </section>

      {/* Coin Ledger */}
      <section className="rounded-2xl bg-[var(--bg-surface)] border border-[var(--border-subtle)] p-5 space-y-3">
        <h2 className="text-base font-bold text-[var(--text-primary)]">Coin Ledger</h2>
        {ledger.length === 0 ? (
          <p className="text-sm text-[var(--text-muted)]">No coin transactions yet.</p>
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
      </section>
    </div>
  );
}
