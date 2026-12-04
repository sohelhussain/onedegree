"use client";

import { FormEvent, useCallback, useEffect, useMemo, useState } from "react";
import Link from "next/link";
import {
  Check,
  Clock,
  Plus,
  Repeat,
  RotateCcw,
  Trash2,
  X,
} from "lucide-react";
import { useAuth } from "@/lib/auth-context";
import {
  ApiError,
  completeTodoApi,
  createTodoApi,
  deleteTodoApi,
  listGoalsApi,
  listTicksApi,
  listTodosApi,
  undoTickApi,
  updateTodoApi,
  upsertTickApi,
} from "@/lib/api";
import type {
  GoalWithActions,
  ListTodosResponse,
  TickItem,
  TodoItem,
} from "@/lib/types";
import { CoinIcon } from "@/components/brand/coin-icon";

function addDaysIso(isoDate: string, days: number): string {
  const [y, m, d] = isoDate.split("-").map(Number);
  const dt = new Date(Date.UTC(y, m - 1, d + days));
  return dt.toISOString().slice(0, 10);
}

export default function TodayPage() {
  const { user, updateCoinBalance } = useAuth();
  const displayName = user?.full_name?.trim() || "Explorer";
  const coinBalance = user?.coin_balance ?? 0;

  const [goals, setGoals] = useState<GoalWithActions[]>([]);
  const [ticks, setTicks] = useState<TickItem[]>([]);
  const [todosData, setTodosData] = useState<ListTodosResponse | null>(null);
  const [todayDate, setTodayDate] = useState<string | null>(null);
  const [todoTab, setTodoTab] = useState<"today" | "tomorrow">("today");

  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [busyId, setBusyId] = useState<string | null>(null);

  // Add to-do form state
  const [todoFormOpen, setTodoFormOpen] = useState(false);
  const [newTodoTitle, setNewTodoTitle] = useState("");
  const [newTodoMinutes, setNewTodoMinutes] = useState(10);
  const [newTodoLoop, setNewTodoLoop] = useState(false);

  const selectedTodoDate = useMemo(() => {
    if (!todayDate) return undefined;
    return todoTab === "today" ? todayDate : addDaysIso(todayDate, 1);
  }, [todayDate, todoTab]);

  const loadAll = useCallback(async () => {
    try {
      setError(null);
      const [goalsRes, todosTodayRes] = await Promise.all([
        listGoalsApi(false),
        listTodosApi(),
      ]);

      const resolvedToday = todosTodayRes.date;
      setTodayDate(resolvedToday);
      setGoals(goalsRes);

      const [ticksRes, activeTodosRes] = await Promise.all([
        listTicksApi(resolvedToday, resolvedToday),
        todoTab === "today"
          ? Promise.resolve(todosTodayRes)
          : listTodosApi(addDaysIso(resolvedToday, 1)),
      ]);

      setTicks(ticksRes);
      setTodosData(activeTodosRes);
      updateCoinBalance(activeTodosRes.coin_balance);
    } catch (err) {
      setError(err instanceof ApiError ? err.message : "Could not load today data");
    } finally {
      setLoading(false);
    }
  }, [todoTab, updateCoinBalance]);

  useEffect(() => {
    void loadAll();
  }, [loadAll]);

  const ticksByAction = useMemo(() => {
    const map = new Map<string, TickItem>();
    for (const t of ticks) {
      map.set(t.action_id, t);
    }
    return map;
  }, [ticks]);

  const summary = useMemo(() => {
    let planned = 0;
    let completed = 0;
    for (const g of goals) {
      for (const a of g.actions) {
        if (a.is_archived) continue;
        planned += a.duration_minutes;
        if (ticksByAction.get(a.id)?.status === "done") {
          completed += a.duration_minutes;
        }
      }
    }
    const pct = planned > 0 ? Math.min(100, Math.round((completed / planned) * 100)) : 0;
    return { planned, completed, pct };
  }, [goals, ticksByAction]);

  async function handleTick(actionId: string, status: "done" | "missed") {
    try {
      setBusyId(actionId);
      setError(null);
      const res = await upsertTickApi(actionId, { status });
      setTicks((prev) => {
        const filtered = prev.filter((t) => t.action_id !== actionId);
        return [...filtered, res];
      });
      updateCoinBalance(res.coin_balance);
    } catch (err) {
      setError(err instanceof ApiError ? err.message : "Could not save tick");
    } finally {
      setBusyId(null);
    }
  }

  async function handleUndoTick(actionId: string) {
    try {
      setBusyId(actionId);
      setError(null);
      const res = await undoTickApi(actionId, todayDate ?? undefined);
      setTicks((prev) => prev.filter((t) => t.action_id !== actionId));
      updateCoinBalance(res.coin_balance);
    } catch (err) {
      setError(err instanceof ApiError ? err.message : "Could not undo tick");
    } finally {
      setBusyId(null);
    }
  }

  async function handleCreateTodo(e: FormEvent) {
    e.preventDefault();
    if (!newTodoTitle.trim()) return;
    try {
      setBusyId("create-todo");
      setError(null);
      const created = await createTodoApi({
        title: newTodoTitle.trim(),
        target_date: selectedTodoDate,
        duration_minutes: newTodoMinutes,
        is_loop: newTodoLoop,
      });
      setTodosData((prev) =>
        prev ? { ...prev, todos: [...prev.todos, created] } : prev
      );
      setNewTodoTitle("");
      setNewTodoMinutes(10);
      setNewTodoLoop(false);
      setTodoFormOpen(false);
    } catch (err) {
      setError(err instanceof ApiError ? err.message : "Could not create to-do");
    } finally {
      setBusyId(null);
    }
  }

  async function handleCompleteTodo(todo: TodoItem) {
    if (todo.is_completed) return;
    try {
      setBusyId(todo.id);
      setError(null);
      const res = await completeTodoApi(todo.id);
      setTodosData((prev) =>
        prev
          ? {
              ...prev,
              paid_today_count: res.paid_today_count,
              coin_balance: res.coin_balance,
              todos: prev.todos.map((t) => (t.id === todo.id ? res.todo : t)),
            }
          : prev
      );
      updateCoinBalance(res.coin_balance);
    } catch (err) {
      setError(err instanceof ApiError ? err.message : "Could not complete to-do");
    } finally {
      setBusyId(null);
    }
  }

  async function handleToggleLoop(todo: TodoItem) {
    try {
      setBusyId(todo.id);
      setError(null);
      const updated = await updateTodoApi(todo.id, { is_loop: !todo.is_loop });
      setTodosData((prev) =>
        prev
          ? {
              ...prev,
              todos: prev.todos.map((t) => (t.id === todo.id ? updated : t)),
            }
          : prev
      );
    } catch (err) {
      setError(err instanceof ApiError ? err.message : "Could not update loop");
    } finally {
      setBusyId(null);
    }
  }

  async function handleDeleteTodo(todoId: string) {
    try {
      setBusyId(todoId);
      setError(null);
      await deleteTodoApi(todoId);
      setTodosData((prev) =>
        prev
          ? { ...prev, todos: prev.todos.filter((t) => t.id !== todoId) }
          : prev
      );
    } catch (err) {
      setError(err instanceof ApiError ? err.message : "Could not delete to-do");
    } finally {
      setBusyId(null);
    }
  }

  return (
    <div className="space-y-6">
      {/* Daily Progress Header */}
      <section className="rounded-2xl bg-[var(--bg-surface)] border border-[var(--border-subtle)] p-5 space-y-4">
        <div className="flex items-center justify-between gap-3">
          <div>
            <p className="text-xs uppercase tracking-wider text-[var(--accent-course)] font-semibold">
              Today {todayDate ? `· ${todayDate}` : ""}
            </p>
            <h1 className="text-xl font-bold text-[var(--text-primary)]" data-testid="today-greeting">
              You gave your {summary.pct}%, {displayName}
            </h1>
          </div>
          <div className="inline-flex items-center gap-2 px-3 py-1.5 rounded-full bg-amber-500/10 border border-amber-500/30">
            <CoinIcon size={18} />
            <span className="font-game text-sm text-[var(--coin-gold)] tabular-nums" data-testid="today-coin-balance">
              {coinBalance}
            </span>
          </div>
        </div>

        <div className="space-y-1.5">
          <div className="flex justify-between text-xs text-[var(--text-muted)]">
            <span>{summary.completed} of {summary.planned} min completed</span>
            <span>{summary.pct}%</span>
          </div>
          <div className="h-3 rounded-full bg-[var(--bg-canvas)] overflow-hidden border border-[var(--border-subtle)]">
            <div
              className="h-full rounded-full bg-emerald-500 transition-all"
              style={{ width: `${summary.pct}%` }}
            />
          </div>
        </div>

        {/* Goal Summary Pills */}
        <div className="flex flex-wrap items-center gap-2 pt-1">
          {goals.map((g) => {
            const activeActs = g.actions.filter((a) => !a.is_archived);
            const gPlanned = activeActs.reduce((s, a) => s + a.duration_minutes, 0);
            const gDone = activeActs
              .filter((a) => ticksByAction.get(a.id)?.status === "done")
              .reduce((s, a) => s + a.duration_minutes, 0);
            const gPct = gPlanned > 0 ? Math.round((gDone / gPlanned) * 100) : 0;
            return (
              <div
                key={g.id}
                className="rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] px-3 py-2 min-w-[140px]"
              >
                <div className="flex items-center gap-1.5">
                  <span
                    className="h-2.5 w-2.5 rounded-full shrink-0"
                    style={{ backgroundColor: g.color_hex }}
                  />
                  <span className="text-xs font-semibold text-[var(--text-primary)] truncate">
                    {g.title}
                  </span>
                </div>
                <p className="text-[11px] text-[var(--text-muted)] mt-0.5">{gPct}% today</p>
              </div>
            );
          })}
          <Link
            href="/goals"
            className="min-h-[40px] px-3 rounded-xl border border-dashed border-[var(--border-subtle)] inline-flex items-center gap-1.5 text-xs font-semibold text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:border-emerald-500/40"
          >
            <Plus className="h-3.5 w-3.5" />
            <span>Goals</span>
          </Link>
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

      {/* Daily Actions Section */}
      <section className="rounded-2xl bg-[var(--bg-surface)] border border-[var(--border-subtle)] p-5 space-y-4">
        <div className="flex items-center justify-between">
          <div>
            <h2 className="text-base font-bold text-[var(--text-primary)]">Be honest with yourself</h2>
            <p className="text-xs text-[var(--text-muted)]">
              Tick today&apos;s actions done or missed. Undo reverses coins.
            </p>
          </div>
          <Link
            href="/progress"
            className="text-xs font-semibold text-[var(--accent-course)] hover:underline"
          >
            7-day grid
          </Link>
        </div>

        {loading ? (
          <p className="text-sm text-[var(--text-muted)]">Loading actions...</p>
        ) : goals.every((g) => g.actions.filter((a) => !a.is_archived).length === 0) ? (
          <div className="rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] p-5 text-center space-y-2">
            <p className="text-sm text-[var(--text-muted)]">No daily actions yet.</p>
            <Link
              href="/goals"
              className="inline-flex items-center gap-1.5 px-4 py-2 rounded-xl bg-emerald-500 text-slate-950 text-xs font-semibold"
            >
              <Plus className="h-3.5 w-3.5" /> Pick goals &amp; actions
            </Link>
          </div>
        ) : (
          <ul className="space-y-2.5">
            {goals.flatMap((g) =>
              g.actions
                .filter((a) => !a.is_archived)
                .map((action) => {
                  const tick = ticksByAction.get(action.id);
                  const isDone = tick?.status === "done";
                  const isMissed = tick?.status === "missed";
                  const disabled = busyId === action.id;

                  return (
                    <li
                      key={action.id}
                      data-testid={`today-action-${action.id}`}
                      className="rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] px-3.5 py-3 flex flex-col sm:flex-row sm:items-center sm:justify-between gap-3"
                    >
                      <div className="flex items-start gap-2.5 min-w-0">
                        <span
                          className="mt-1.5 h-2.5 w-2.5 rounded-full shrink-0"
                          style={{ backgroundColor: g.color_hex }}
                        />
                        <div className="min-w-0">
                          <p
                            className={`text-sm font-medium break-words ${
                              isDone
                                ? "line-through text-[var(--text-muted)]"
                                : "text-[var(--text-primary)]"
                            }`}
                          >
                            {action.title}
                          </p>
                          <div className="flex items-center gap-3 text-xs text-[var(--text-muted)] mt-0.5">
                            <span className="inline-flex items-center gap-1">
                              <Clock className="h-3 w-3" />
                              {action.duration_minutes}m
                            </span>
                            <span className="inline-flex items-center gap-1 text-[var(--coin-gold)]">
                              <CoinIcon size={13} />
                              +{action.coin_reward}
                            </span>
                            {tick && (
                              <span
                                className={`text-[11px] font-semibold ${
                                  isDone ? "text-emerald-400" : "text-amber-300"
                                }`}
                              >
                                {isDone
                                  ? `Done (+${tick.coins_earned})`
                                  : "Missed (0)"}
                              </span>
                            )}
                          </div>
                        </div>
                      </div>

                      <div className="flex items-center gap-1.5 shrink-0">
                        <button
                          type="button"
                          disabled={disabled}
                          onClick={() => void handleTick(action.id, "done")}
                          data-testid={`tick-done-${action.id}`}
                          className={`min-h-[38px] px-3 rounded-lg text-xs font-semibold inline-flex items-center gap-1 transition ${
                            isDone
                              ? "bg-emerald-500 text-slate-950"
                              : "bg-[var(--bg-surface)] border border-[var(--border-subtle)] text-[var(--text-primary)] hover:border-emerald-400"
                          }`}
                        >
                          <Check className="h-3.5 w-3.5" /> Done
                        </button>
                        <button
                          type="button"
                          disabled={disabled}
                          onClick={() => void handleTick(action.id, "missed")}
                          data-testid={`tick-missed-${action.id}`}
                          className={`min-h-[38px] px-3 rounded-lg text-xs font-semibold inline-flex items-center gap-1 transition ${
                            isMissed
                              ? "bg-amber-500/25 border border-amber-400 text-amber-200"
                              : "bg-[var(--bg-surface)] border border-[var(--border-subtle)] text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                          }`}
                        >
                          <X className="h-3.5 w-3.5" /> Missed
                        </button>
                        {tick && (
                          <button
                            type="button"
                            disabled={disabled}
                            aria-label={`Undo ${action.title}`}
                            onClick={() => void handleUndoTick(action.id)}
                            data-testid={`tick-undo-${action.id}`}
                            className="min-h-[38px] min-w-[38px] inline-flex items-center justify-center rounded-lg border border-[var(--border-subtle)] text-[var(--text-muted)] hover:text-red-300"
                          >
                            <RotateCcw className="h-3.5 w-3.5" />
                          </button>
                        )}
                      </div>
                    </li>
                  );
                })
            )}
          </ul>
        )}
      </section>

      {/* To-dos Section */}
      <section className="rounded-2xl bg-[var(--bg-surface)] border border-[var(--border-subtle)] p-5 space-y-4">
        <div className="flex flex-col sm:flex-row sm:items-center sm:justify-between gap-3">
          <div>
            <h2 className="text-base font-bold text-[var(--text-primary)]">To-dos</h2>
            <p className="text-xs text-[var(--text-muted)]">
              +5 coins each, first 3 a day ({todosData?.paid_today_count ?? 0}/
              {todosData?.daily_coin_cap ?? 3} paid today)
            </p>
          </div>

          <div className="inline-flex rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] p-1">
            <button
              type="button"
              onClick={() => setTodoTab("today")}
              data-testid="todos-tab-today"
              className={`min-h-[34px] px-3 rounded-lg text-xs font-semibold transition ${
                todoTab === "today"
                  ? "bg-emerald-500 text-slate-950"
                  : "text-[var(--text-muted)]"
              }`}
            >
              Today
            </button>
            <button
              type="button"
              onClick={() => setTodoTab("tomorrow")}
              data-testid="todos-tab-tomorrow"
              className={`min-h-[34px] px-3 rounded-lg text-xs font-semibold transition ${
                todoTab === "tomorrow"
                  ? "bg-emerald-500 text-slate-950"
                  : "text-[var(--text-muted)]"
              }`}
            >
              Tomorrow
            </button>
          </div>
        </div>

        <ul className="space-y-2">
          {(todosData?.todos ?? []).map((todo) => (
            <li
              key={todo.id}
              data-testid={`todo-row-${todo.id}`}
              className="rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] px-3.5 py-2.5 flex items-center justify-between gap-2"
            >
              <div className="flex items-center gap-3 min-w-0 flex-1">
                <button
                  type="button"
                  disabled={todo.is_completed || busyId === todo.id}
                  onClick={() => void handleCompleteTodo(todo)}
                  aria-label={`Complete ${todo.title}`}
                  data-testid={`complete-todo-${todo.id}`}
                  className={`h-6 w-6 rounded-md border flex items-center justify-center shrink-0 transition ${
                    todo.is_completed
                      ? "bg-emerald-500 border-emerald-500 text-slate-950"
                      : "border-[var(--border-subtle)] hover:border-emerald-400"
                  }`}
                >
                  {todo.is_completed && <Check className="h-4 w-4" />}
                </button>
                <div className="min-w-0">
                  <p
                    className={`text-sm font-medium break-words ${
                      todo.is_completed
                        ? "line-through text-[var(--text-muted)]"
                        : "text-[var(--text-primary)]"
                    }`}
                  >
                    {todo.title}
                  </p>
                  <div className="flex items-center gap-2 text-[11px] text-[var(--text-muted)]">
                    <span>{todo.duration_minutes}m</span>
                    <span>· {todoTab === "tomorrow" ? "Tomorrow" : "Today"}</span>
                    {todo.is_completed && (
                      <span className="text-[var(--coin-gold)] font-semibold">
                        +{todo.coins_earned} coins
                      </span>
                    )}
                  </div>
                </div>
              </div>

              <div className="flex items-center gap-1 shrink-0">
                <button
                  type="button"
                  disabled={busyId === todo.id}
                  aria-label={todo.is_loop ? "Turn off daily loop" : "Turn on daily loop"}
                  title={todo.is_loop ? "Loop is ON (repeats daily)" : "Loop is OFF"}
                  onClick={() => void handleToggleLoop(todo)}
                  data-testid={`loop-todo-${todo.id}`}
                  className={`min-h-[36px] min-w-[36px] inline-flex items-center justify-center rounded-lg border transition ${
                    todo.is_loop
                      ? "bg-emerald-500/15 border-emerald-400 text-emerald-300"
                      : "border-transparent text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                  }`}
                >
                  <Repeat className="h-4 w-4" />
                </button>
                <button
                  type="button"
                  disabled={busyId === todo.id}
                  aria-label={`Delete ${todo.title}`}
                  onClick={() => void handleDeleteTodo(todo.id)}
                  data-testid={`delete-todo-${todo.id}`}
                  className="min-h-[36px] min-w-[36px] inline-flex items-center justify-center rounded-lg text-[var(--text-muted)] hover:text-red-300"
                >
                  <Trash2 className="h-4 w-4" />
                </button>
              </div>
            </li>
          ))}
        </ul>

        {todoFormOpen ? (
          <form
            onSubmit={(e) => void handleCreateTodo(e)}
            className="rounded-xl bg-[var(--bg-canvas)] border border-emerald-500/30 p-3 space-y-3"
          >
            <input
              type="text"
              required
              maxLength={255}
              value={newTodoTitle}
              onChange={(e) => setNewTodoTitle(e.target.value)}
              placeholder={`Add a to-do for ${todoTab}`}
              data-testid="new-todo-title"
              className="w-full min-h-[42px] rounded-lg bg-[var(--bg-surface)] border border-[var(--border-subtle)] px-3 text-sm text-[var(--text-primary)]"
            />
            <div className="flex flex-wrap items-center justify-between gap-3">
              <div className="flex items-center gap-3">
                <label className="text-xs text-[var(--text-muted)] flex items-center gap-1.5">
                  <span>Min:</span>
                  <input
                    type="number"
                    min={1}
                    max={600}
                    value={newTodoMinutes}
                    onChange={(e) =>
                      setNewTodoMinutes(
                        Math.max(1, Math.min(600, Number(e.target.value) || 10))
                      )
                    }
                    className="w-16 min-h-[36px] rounded-lg bg-[var(--bg-surface)] border border-[var(--border-subtle)] px-2 text-xs text-[var(--text-primary)]"
                  />
                </label>

                <button
                  type="button"
                  onClick={() => setNewTodoLoop((prev) => !prev)}
                  data-testid="new-todo-loop-toggle"
                  className={`min-h-[36px] px-3 rounded-lg border text-xs font-semibold inline-flex items-center gap-1.5 ${
                    newTodoLoop
                      ? "bg-emerald-500/15 border-emerald-400 text-emerald-300"
                      : "border-[var(--border-subtle)] text-[var(--text-muted)]"
                  }`}
                >
                  <Repeat className="h-3.5 w-3.5" />
                  <span>Loop daily</span>
                </button>
              </div>

              <div className="flex gap-2">
                <button
                  type="button"
                  onClick={() => setTodoFormOpen(false)}
                  className="min-h-[36px] px-3 rounded-lg border border-[var(--border-subtle)] text-xs text-[var(--text-muted)]"
                >
                  Cancel
                </button>
                <button
                  type="submit"
                  disabled={busyId === "create-todo"}
                  data-testid="submit-todo-button"
                  className="min-h-[36px] px-4 rounded-lg bg-emerald-500 text-slate-950 text-xs font-semibold"
                >
                  Add
                </button>
              </div>
            </div>
          </form>
        ) : (
          <button
            type="button"
            onClick={() => setTodoFormOpen(true)}
            data-testid="open-add-todo-button"
            className="min-h-[44px] w-full rounded-xl border border-dashed border-[var(--border-subtle)] px-4 text-sm text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:border-emerald-500/40 flex items-center gap-2 transition"
          >
            <Plus className="h-4 w-4" />
            <span>Add a to-do for {todoTab}</span>
          </button>
        )}
      </section>
    </div>
  );
}
