"use client";

import { FormEvent, useCallback, useEffect, useState } from "react";
import { Archive, Check, Clock, Pencil, Plus, Target, Trash2, X } from "lucide-react";
import { useAuth } from "@/lib/auth-context";
import {
  addActionApi,
  ApiError,
  archiveActionApi,
  archiveGoalApi,
  createGoalApi,
  listGoalsApi,
  updateActionApi,
  updateGoalApi,
} from "@/lib/api";
import type { ActionItem, GoalWithActions } from "@/lib/types";
import { CoinIcon } from "@/components/brand/coin-icon";

const FREE_MAX_GOALS = 2;
const FREE_MAX_ACTIONS = 5;
const GOAL_COLORS = ["#10b981", "#3b82f6", "#f59e0b", "#ec4899", "#8b5cf6"] as const;

interface DraftAction {
  key: string;
  title: string;
  duration_minutes: number;
  coin_reward: number;
  coinsManual: boolean;
}

function defaultCoins(minutes: number): number {
  const safe = Number.isFinite(minutes) ? minutes : 20;
  return Math.max(1, Math.min(50, Math.floor(safe / 2)));
}

function newDraftAction(index: number): DraftAction {
  return {
    key: `${Date.now()}-${index}`,
    title: "",
    duration_minutes: 20,
    coin_reward: 10,
    coinsManual: false,
  };
}

export default function GoalsPage() {
  const { user } = useAuth();
  const isUnlimited = Boolean(user?.has_premium || user?.role === "admin");

  const [goals, setGoals] = useState<GoalWithActions[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);

  // Pick goals + Pick actions builder state
  const [builderOpen, setBuilderOpen] = useState(false);
  const [goalTitle, setGoalTitle] = useState("");
  const [goalDescription, setGoalDescription] = useState("");
  const [goalColor, setGoalColor] = useState<string>(GOAL_COLORS[0]);
  const [draftActions, setDraftActions] = useState<DraftAction[]>([newDraftAction(0)]);
  const [submitting, setSubmitting] = useState(false);

  // Inline goal edit state
  const [editingGoalId, setEditingGoalId] = useState<string | null>(null);
  const [editGoalTitle, setEditGoalTitle] = useState("");
  const [editGoalDesc, setEditGoalDesc] = useState("");

  // Add action per goal state
  const [addingGoalId, setAddingGoalId] = useState<string | null>(null);
  const [newActionTitle, setNewActionTitle] = useState("");
  const [newActionMinutes, setNewActionMinutes] = useState(20);
  const [newActionCoins, setNewActionCoins] = useState(10);
  const [newActionCoinsManual, setNewActionCoinsManual] = useState(false);

  // Inline action edit state
  const [editingActionId, setEditingActionId] = useState<string | null>(null);
  const [editActionTitle, setEditActionTitle] = useState("");
  const [editActionMinutes, setEditActionMinutes] = useState(20);
  const [editActionCoins, setEditActionCoins] = useState(10);

  const loadGoals = useCallback(async () => {
    try {
      setError(null);
      const data = await listGoalsApi(false);
      setGoals(data);
    } catch (err) {
      setError(err instanceof ApiError ? err.message : "Could not load goals");
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void loadGoals();
  }, [loadGoals]);

  const atGoalLimit = !isUnlimited && goals.length >= FREE_MAX_GOALS;

  function handleDraftMinutesChange(key: string, minutes: number) {
    setDraftActions((prev) =>
      prev.map((item) => {
        if (item.key !== key) return item;
        const clamped = Math.max(1, Math.min(600, minutes || 1));
        return {
          ...item,
          duration_minutes: clamped,
          coin_reward: item.coinsManual ? item.coin_reward : defaultCoins(clamped),
        };
      })
    );
  }

  async function handleCreateGoal(e: FormEvent) {
    e.preventDefault();
    if (!goalTitle.trim()) {
      setError("Goal title is required");
      return;
    }

    const preparedActions = draftActions
      .filter((a) => a.title.trim().length > 0)
      .map((a) => ({
        title: a.title.trim(),
        duration_minutes: a.duration_minutes,
        coin_reward: a.coin_reward,
      }));

    try {
      setSubmitting(true);
      setError(null);
      const created = await createGoalApi({
        title: goalTitle.trim(),
        description: goalDescription.trim() || undefined,
        color_hex: goalColor,
        actions: preparedActions,
      });
      setGoals((prev) => [...prev, created]);
      setGoalTitle("");
      setGoalDescription("");
      setGoalColor(GOAL_COLORS[0]);
      setDraftActions([newDraftAction(0)]);
      setBuilderOpen(false);
    } catch (err) {
      setError(err instanceof ApiError ? err.message : "Could not create goal");
    } finally {
      setSubmitting(false);
    }
  }

  function startEditGoal(goal: GoalWithActions) {
    setEditingGoalId(goal.id);
    setEditGoalTitle(goal.title);
    setEditGoalDesc(goal.description ?? "");
  }

  async function handleSaveGoal(goalId: string) {
    try {
      setError(null);
      const updated = await updateGoalApi(goalId, {
        title: editGoalTitle.trim(),
        description: editGoalDesc.trim(),
      });
      setGoals((prev) => prev.map((g) => (g.id === goalId ? updated : g)));
      setEditingGoalId(null);
    } catch (err) {
      setError(err instanceof ApiError ? err.message : "Could not update goal");
    }
  }

  async function handleArchiveGoal(goalId: string) {
    try {
      setError(null);
      await archiveGoalApi(goalId);
      setGoals((prev) => prev.filter((g) => g.id !== goalId));
    } catch (err) {
      setError(err instanceof ApiError ? err.message : "Could not archive goal");
    }
  }

  async function handleAddAction(e: FormEvent, goalId: string) {
    e.preventDefault();
    if (!newActionTitle.trim()) {
      setError("Action title is required");
      return;
    }
    try {
      setError(null);
      const created = await addActionApi(goalId, {
        title: newActionTitle.trim(),
        duration_minutes: newActionMinutes,
        coin_reward: newActionCoins,
      });
      setGoals((prev) =>
        prev.map((g) => {
          if (g.id !== goalId) return g;
          const nextActions = [...g.actions, created];
          return {
            ...g,
            actions: nextActions,
            progress: {
              ...g.progress,
              total_actions: g.progress.total_actions + 1,
              planned_minutes_today:
                g.progress.planned_minutes_today + created.duration_minutes,
            },
          };
        })
      );
      setAddingGoalId(null);
      setNewActionTitle("");
      setNewActionMinutes(20);
      setNewActionCoins(10);
      setNewActionCoinsManual(false);
    } catch (err) {
      setError(err instanceof ApiError ? err.message : "Could not add action");
    }
  }

  function startEditAction(action: ActionItem) {
    setEditingActionId(action.id);
    setEditActionTitle(action.title);
    setEditActionMinutes(action.duration_minutes);
    setEditActionCoins(action.coin_reward);
  }

  async function handleSaveAction(goalId: string, actionId: string) {
    try {
      setError(null);
      const updated = await updateActionApi(actionId, {
        title: editActionTitle.trim(),
        duration_minutes: editActionMinutes,
        coin_reward: editActionCoins,
      });
      setGoals((prev) =>
        prev.map((g) => {
          if (g.id !== goalId) return g;
          const nextActions = g.actions.map((a) => (a.id === actionId ? updated : a));
          const planned = nextActions
            .filter((a) => !a.is_archived)
            .reduce((sum, a) => sum + a.duration_minutes, 0);
          return {
            ...g,
            actions: nextActions,
            progress: { ...g.progress, planned_minutes_today: planned },
          };
        })
      );
      setEditingActionId(null);
    } catch (err) {
      setError(err instanceof ApiError ? err.message : "Could not update action");
    }
  }

  async function handleArchiveAction(goalId: string, actionId: string) {
    try {
      setError(null);
      await archiveActionApi(actionId);
      setGoals((prev) =>
        prev.map((g) => {
          if (g.id !== goalId) return g;
          const nextActions = g.actions.filter((a) => a.id !== actionId);
          const planned = nextActions.reduce((sum, a) => sum + a.duration_minutes, 0);
          return {
            ...g,
            actions: nextActions,
            progress: {
              ...g.progress,
              total_actions: nextActions.length,
              planned_minutes_today: planned,
            },
          };
        })
      );
    } catch (err) {
      setError(err instanceof ApiError ? err.message : "Could not archive action");
    }
  }

  return (
    <div className="space-y-6">
      <section className="rounded-2xl bg-[var(--bg-surface)] border border-[var(--border-subtle)] p-5 flex flex-col sm:flex-row sm:items-center sm:justify-between gap-4">
        <div className="space-y-1">
          <p className="text-xs uppercase tracking-wider text-[var(--accent-course)] font-semibold flex items-center gap-1.5">
            <Target className="h-3.5 w-3.5" />
            <span>Pick goals &amp; actions</span>
          </p>
          <h1 className="text-xl font-bold text-[var(--text-primary)]">Your Flight Goals</h1>
          <p className="text-xs text-[var(--text-muted)]">
            {isUnlimited
              ? `${goals.length} active goals (Unlimited plan)`
              : `${goals.length} of ${FREE_MAX_GOALS} free goals used (up to ${FREE_MAX_ACTIONS} actions each)`}
          </p>
        </div>

        <button
          type="button"
          disabled={atGoalLimit}
          onClick={() => setBuilderOpen((open) => !open)}
          data-testid="open-pick-goals-button"
          className="min-h-[44px] px-4 rounded-xl bg-emerald-500 text-slate-950 font-semibold text-sm inline-flex items-center justify-center gap-2 hover:bg-emerald-400 disabled:opacity-45 disabled:cursor-not-allowed transition"
        >
          <Plus className="h-4 w-4" />
          <span>{builderOpen ? "Close builder" : "New goal"}</span>
        </button>
      </section>

      {error && (
        <div
          role="alert"
          data-testid="goals-error-banner"
          className="rounded-xl bg-red-500/10 border border-red-500/30 px-4 py-3 text-sm text-red-200 flex items-center justify-between gap-3"
        >
          <span>{error}</span>
          <button
            type="button"
            onClick={() => setError(null)}
            aria-label="Dismiss error"
            className="min-h-[36px] min-w-[36px] inline-flex items-center justify-center rounded-lg hover:bg-red-500/20"
          >
            <X className="h-4 w-4" />
          </button>
        </div>
      )}

      {builderOpen && (
        <form
          onSubmit={handleCreateGoal}
          data-testid="pick-goals-form"
          className="rounded-2xl bg-[var(--bg-surface)] border border-emerald-500/30 p-5 space-y-5"
        >
          <div className="space-y-3">
            <h2 className="text-base font-bold text-[var(--text-primary)]">1. Pick a goal</h2>
            <div>
              <label className="block text-xs font-medium text-[var(--text-muted)] mb-1">
                Goal title
              </label>
              <input
                type="text"
                required
                maxLength={255}
                value={goalTitle}
                onChange={(e) => setGoalTitle(e.target.value)}
                placeholder="e.g., Ship 1degree v1"
                data-testid="goal-title-input"
                className="w-full min-h-[44px] rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] px-3 text-sm text-[var(--text-primary)]"
              />
            </div>

            <div>
              <label className="block text-xs font-medium text-[var(--text-muted)] mb-1">
                Description (optional)
              </label>
              <input
                type="text"
                maxLength={2000}
                value={goalDescription}
                onChange={(e) => setGoalDescription(e.target.value)}
                placeholder="Why this route matters"
                className="w-full min-h-[44px] rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] px-3 text-sm text-[var(--text-primary)]"
              />
            </div>

            <div className="flex items-center gap-2">
              <span className="text-xs text-[var(--text-muted)] mr-1">Route color:</span>
              {GOAL_COLORS.map((hex) => (
                <button
                  key={hex}
                  type="button"
                  aria-label={`Color ${hex}`}
                  onClick={() => setGoalColor(hex)}
                  style={{ backgroundColor: hex }}
                  className={`h-7 w-7 rounded-full border-2 transition ${
                    goalColor === hex ? "border-white scale-110" : "border-transparent opacity-70"
                  }`}
                />
              ))}
            </div>
          </div>

          <div className="space-y-3 pt-3 border-t border-[var(--border-subtle)]">
            <div className="flex items-center justify-between">
              <h2 className="text-base font-bold text-[var(--text-primary)]">2. Pick daily actions</h2>
              <button
                type="button"
                disabled={!isUnlimited && draftActions.length >= FREE_MAX_ACTIONS}
                onClick={() =>
                  setDraftActions((prev) => [...prev, newDraftAction(prev.length)])
                }
                data-testid="add-draft-action-button"
                className="min-h-[36px] px-3 rounded-lg bg-[var(--bg-elevated)] text-xs font-semibold text-[var(--text-primary)] disabled:opacity-45"
              >
                + Add action
              </button>
            </div>

            <div className="space-y-3">
              {draftActions.map((draft, idx) => (
                <div
                  key={draft.key}
                  className="rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] p-3 grid grid-cols-1 md:grid-cols-12 gap-2.5 items-end"
                >
                  <div className="md:col-span-6">
                    <label className="block text-[11px] text-[var(--text-muted)] mb-1">
                      Action {idx + 1}
                    </label>
                    <input
                      type="text"
                      maxLength={255}
                      value={draft.title}
                      onChange={(e) =>
                        setDraftActions((prev) =>
                          prev.map((a) =>
                            a.key === draft.key ? { ...a, title: e.target.value } : a
                          )
                        )
                      }
                      placeholder="e.g., 45m deep work"
                      data-testid={`draft-action-title-${idx}`}
                      className="w-full min-h-[42px] rounded-lg bg-[var(--bg-surface)] border border-[var(--border-subtle)] px-3 text-sm text-[var(--text-primary)]"
                    />
                  </div>
                  <div className="md:col-span-2">
                    <label className="block text-[11px] text-[var(--text-muted)] mb-1">
                      Minutes (1-600)
                    </label>
                    <input
                      type="number"
                      min={1}
                      max={600}
                      value={draft.duration_minutes}
                      onChange={(e) =>
                        handleDraftMinutesChange(draft.key, Number(e.target.value))
                      }
                      data-testid={`draft-action-minutes-${idx}`}
                      className="w-full min-h-[42px] rounded-lg bg-[var(--bg-surface)] border border-[var(--border-subtle)] px-2.5 text-sm text-[var(--text-primary)]"
                    />
                  </div>
                  <div className="md:col-span-3">
                    <label className="block text-[11px] text-[var(--text-muted)] mb-1">
                      Coins (1-50)
                    </label>
                    <input
                      type="number"
                      min={1}
                      max={50}
                      value={draft.coin_reward}
                      onChange={(e) =>
                        setDraftActions((prev) =>
                          prev.map((a) =>
                            a.key === draft.key
                              ? {
                                  ...a,
                                  coin_reward: Math.max(1, Math.min(50, Number(e.target.value) || 1)),
                                  coinsManual: true,
                                }
                              : a
                          )
                        )
                      }
                      data-testid={`draft-action-coins-${idx}`}
                      className="w-full min-h-[42px] rounded-lg bg-[var(--bg-surface)] border border-[var(--border-subtle)] px-2.5 text-sm text-[var(--text-primary)]"
                    />
                  </div>
                  <div className="md:col-span-1 flex justify-end">
                    {draftActions.length > 1 && (
                      <button
                        type="button"
                        aria-label="Remove draft action"
                        onClick={() =>
                          setDraftActions((prev) => prev.filter((a) => a.key !== draft.key))
                        }
                        className="min-h-[42px] min-w-[42px] inline-flex items-center justify-center rounded-lg text-red-300 hover:bg-red-500/10"
                      >
                        <Trash2 className="h-4 w-4" />
                      </button>
                    )}
                  </div>
                </div>
              ))}
            </div>
          </div>

          <div className="flex justify-end gap-2">
            <button
              type="button"
              onClick={() => setBuilderOpen(false)}
              className="min-h-[44px] px-4 rounded-xl border border-[var(--border-subtle)] text-sm text-[var(--text-muted)]"
            >
              Cancel
            </button>
            <button
              type="submit"
              disabled={submitting}
              data-testid="submit-goal-button"
              className="min-h-[44px] px-5 rounded-xl bg-emerald-500 text-slate-950 font-semibold text-sm hover:bg-emerald-400 disabled:opacity-50"
            >
              {submitting ? "Saving..." : "Save goal & actions"}
            </button>
          </div>
        </form>
      )}

      {loading ? (
        <div className="rounded-2xl bg-[var(--bg-surface)] border border-[var(--border-subtle)] p-6 text-sm text-[var(--text-muted)]">
          Loading goals...
        </div>
      ) : goals.length === 0 ? (
        <div className="rounded-2xl bg-[var(--bg-surface)] border border-[var(--border-subtle)] p-8 text-center space-y-2">
          <p className="text-base font-semibold text-[var(--text-primary)]">No active goals yet</p>
          <p className="text-sm text-[var(--text-muted)]">
            Pick your first goal and daily actions to start flying your route.
          </p>
        </div>
      ) : (
        <div className="grid grid-cols-1 lg:grid-cols-2 gap-5">
          {goals.map((goal) => {
            const activeActions = goal.actions.filter((a) => !a.is_archived);
            const atActionLimit = !isUnlimited && activeActions.length >= FREE_MAX_ACTIONS;
            const pct =
              goal.progress.total_actions > 0
                ? Math.round(
                    (goal.progress.completed_today / goal.progress.total_actions) * 100
                  )
                : 0;

            return (
              <article
                key={goal.id}
                data-testid={`goal-card-${goal.id}`}
                className="rounded-2xl bg-[var(--bg-surface)] border border-[var(--border-subtle)] p-5 space-y-4 flex flex-col"
              >
                <div className="flex items-start justify-between gap-3">
                  <div className="flex items-start gap-3 min-w-0 flex-1">
                    <span
                      className="mt-1.5 h-3 w-3 rounded-full shrink-0"
                      style={{ backgroundColor: goal.color_hex }}
                    />
                    {editingGoalId === goal.id ? (
                      <div className="space-y-2 flex-1">
                        <input
                          type="text"
                          value={editGoalTitle}
                          onChange={(e) => setEditGoalTitle(e.target.value)}
                          className="w-full min-h-[40px] rounded-lg bg-[var(--bg-canvas)] border border-[var(--border-subtle)] px-2.5 text-sm text-[var(--text-primary)]"
                        />
                        <input
                          type="text"
                          value={editGoalDesc}
                          onChange={(e) => setEditGoalDesc(e.target.value)}
                          placeholder="Description"
                          className="w-full min-h-[40px] rounded-lg bg-[var(--bg-canvas)] border border-[var(--border-subtle)] px-2.5 text-xs text-[var(--text-primary)]"
                        />
                        <div className="flex gap-2">
                          <button
                            type="button"
                            onClick={() => void handleSaveGoal(goal.id)}
                            className="min-h-[36px] px-3 rounded-lg bg-emerald-500 text-slate-950 text-xs font-semibold inline-flex items-center gap-1"
                          >
                            <Check className="h-3.5 w-3.5" /> Save
                          </button>
                          <button
                            type="button"
                            onClick={() => setEditingGoalId(null)}
                            className="min-h-[36px] px-3 rounded-lg border border-[var(--border-subtle)] text-xs text-[var(--text-muted)]"
                          >
                            Cancel
                          </button>
                        </div>
                      </div>
                    ) : (
                      <div className="min-w-0">
                        <h2
                          className="text-base font-bold text-[var(--text-primary)] break-words"
                          data-testid="goal-title"
                        >
                          {goal.title}
                        </h2>
                        {goal.description && (
                          <p className="text-xs text-[var(--text-muted)] break-words mt-0.5">
                            {goal.description}
                          </p>
                        )}
                      </div>
                    )}
                  </div>

                  {editingGoalId !== goal.id && (
                    <div className="flex items-center gap-1 shrink-0">
                      <button
                        type="button"
                        aria-label={`Edit ${goal.title}`}
                        onClick={() => startEditGoal(goal)}
                        className="min-h-[40px] min-w-[40px] inline-flex items-center justify-center rounded-xl text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-elevated)]"
                      >
                        <Pencil className="h-4 w-4" />
                      </button>
                      <button
                        type="button"
                        aria-label={`Archive ${goal.title}`}
                        onClick={() => void handleArchiveGoal(goal.id)}
                        data-testid={`archive-goal-${goal.id}`}
                        className="min-h-[40px] min-w-[40px] inline-flex items-center justify-center rounded-xl text-[var(--text-muted)] hover:text-amber-300 hover:bg-amber-500/10"
                      >
                        <Archive className="h-4 w-4" />
                      </button>
                    </div>
                  )}
                </div>

                <div className="space-y-1.5">
                  <div className="flex items-center justify-between text-xs text-[var(--text-muted)]">
                    <span>
                      Today: {goal.progress.completed_today}/{goal.progress.total_actions} actions
                    </span>
                    <span>
                      {goal.progress.completed_minutes_today}/{goal.progress.planned_minutes_today} min
                    </span>
                  </div>
                  <div className="h-2 rounded-full bg-[var(--bg-canvas)] overflow-hidden">
                    <div
                      className="h-full rounded-full transition-all"
                      style={{
                        width: `${pct}%`,
                        backgroundColor: goal.color_hex,
                      }}
                    />
                  </div>
                </div>

                <ul className="space-y-2 flex-1">
                  {activeActions.map((action) => (
                    <li
                      key={action.id}
                      className="rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] px-3 py-2.5"
                    >
                      {editingActionId === action.id ? (
                        <div className="space-y-2">
                          <input
                            type="text"
                            value={editActionTitle}
                            onChange={(e) => setEditActionTitle(e.target.value)}
                            className="w-full min-h-[38px] rounded-lg bg-[var(--bg-surface)] border border-[var(--border-subtle)] px-2.5 text-sm text-[var(--text-primary)]"
                          />
                          <div className="grid grid-cols-2 gap-2">
                            <input
                              type="number"
                              min={1}
                              max={600}
                              value={editActionMinutes}
                              onChange={(e) => setEditActionMinutes(Number(e.target.value))}
                              className="min-h-[38px] rounded-lg bg-[var(--bg-surface)] border border-[var(--border-subtle)] px-2.5 text-xs text-[var(--text-primary)]"
                            />
                            <input
                              type="number"
                              min={1}
                              max={50}
                              value={editActionCoins}
                              onChange={(e) => setEditActionCoins(Number(e.target.value))}
                              className="min-h-[38px] rounded-lg bg-[var(--bg-surface)] border border-[var(--border-subtle)] px-2.5 text-xs text-[var(--text-primary)]"
                            />
                          </div>
                          <div className="flex gap-2">
                            <button
                              type="button"
                              onClick={() => void handleSaveAction(goal.id, action.id)}
                              className="min-h-[34px] px-3 rounded-lg bg-emerald-500 text-slate-950 text-xs font-semibold"
                            >
                              Save
                            </button>
                            <button
                              type="button"
                              onClick={() => setEditingActionId(null)}
                              className="min-h-[34px] px-3 rounded-lg border border-[var(--border-subtle)] text-xs text-[var(--text-muted)]"
                            >
                              Cancel
                            </button>
                          </div>
                        </div>
                      ) : (
                        <div className="flex items-center justify-between gap-2">
                          <div className="min-w-0">
                            <p
                              className="text-sm font-medium text-[var(--text-primary)] break-words"
                              data-testid="action-title"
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
                                {action.coin_reward}
                              </span>
                            </div>
                          </div>
                          <div className="flex items-center gap-1 shrink-0">
                            <button
                              type="button"
                              aria-label={`Edit ${action.title}`}
                              onClick={() => startEditAction(action)}
                              className="min-h-[36px] min-w-[36px] inline-flex items-center justify-center rounded-lg text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                            >
                              <Pencil className="h-3.5 w-3.5" />
                            </button>
                            <button
                              type="button"
                              aria-label={`Archive ${action.title}`}
                              onClick={() => void handleArchiveAction(goal.id, action.id)}
                              className="min-h-[36px] min-w-[36px] inline-flex items-center justify-center rounded-lg text-[var(--text-muted)] hover:text-amber-300"
                            >
                              <Archive className="h-3.5 w-3.5" />
                            </button>
                          </div>
                        </div>
                      )}
                    </li>
                  ))}
                </ul>

                {addingGoalId === goal.id ? (
                  <form
                    onSubmit={(e) => void handleAddAction(e, goal.id)}
                    className="rounded-xl bg-[var(--bg-canvas)] border border-emerald-500/30 p-3 space-y-2.5"
                  >
                    <input
                      type="text"
                      required
                      maxLength={255}
                      value={newActionTitle}
                      onChange={(e) => setNewActionTitle(e.target.value)}
                      placeholder="New action title"
                      className="w-full min-h-[40px] rounded-lg bg-[var(--bg-surface)] border border-[var(--border-subtle)] px-2.5 text-sm text-[var(--text-primary)]"
                    />
                    <div className="grid grid-cols-2 gap-2">
                      <div>
                        <label className="block text-[11px] text-[var(--text-muted)] mb-1">
                          Minutes (1-600)
                        </label>
                        <input
                          type="number"
                          min={1}
                          max={600}
                          value={newActionMinutes}
                          onChange={(e) => {
                            const m = Math.max(1, Math.min(600, Number(e.target.value) || 1));
                            setNewActionMinutes(m);
                            if (!newActionCoinsManual) {
                              setNewActionCoins(defaultCoins(m));
                            }
                          }}
                          className="w-full min-h-[38px] rounded-lg bg-[var(--bg-surface)] border border-[var(--border-subtle)] px-2.5 text-xs text-[var(--text-primary)]"
                        />
                      </div>
                      <div>
                        <label className="block text-[11px] text-[var(--text-muted)] mb-1">
                          Coins (1-50)
                        </label>
                        <input
                          type="number"
                          min={1}
                          max={50}
                          value={newActionCoins}
                          onChange={(e) => {
                            setNewActionCoins(
                              Math.max(1, Math.min(50, Number(e.target.value) || 1))
                            );
                            setNewActionCoinsManual(true);
                          }}
                          className="w-full min-h-[38px] rounded-lg bg-[var(--bg-surface)] border border-[var(--border-subtle)] px-2.5 text-xs text-[var(--text-primary)]"
                        />
                      </div>
                    </div>
                    <div className="flex justify-end gap-2">
                      <button
                        type="button"
                        onClick={() => setAddingGoalId(null)}
                        className="min-h-[36px] px-3 rounded-lg border border-[var(--border-subtle)] text-xs text-[var(--text-muted)]"
                      >
                        Cancel
                      </button>
                      <button
                        type="submit"
                        className="min-h-[36px] px-3 rounded-lg bg-emerald-500 text-slate-950 text-xs font-semibold"
                      >
                        Add action
                      </button>
                    </div>
                  </form>
                ) : (
                  <button
                    type="button"
                    disabled={atActionLimit}
                    onClick={() => {
                      setAddingGoalId(goal.id);
                      setNewActionTitle("");
                      setNewActionMinutes(20);
                      setNewActionCoins(10);
                      setNewActionCoinsManual(false);
                    }}
                    className="min-h-[42px] w-full rounded-xl border border-dashed border-[var(--border-subtle)] text-xs font-semibold text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:border-emerald-500/40 disabled:opacity-45 disabled:cursor-not-allowed transition"
                  >
                    {atActionLimit
                      ? `Free limit reached (${FREE_MAX_ACTIONS} actions)`
                      : "+ Add action"}
                  </button>
                )}
              </article>
            );
          })}
        </div>
      )}
    </div>
  );
}
