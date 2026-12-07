"use client";

import { FormEvent, useState } from "react";
import { Plus, Trash2 } from "lucide-react";
import {
  Sheet,
  SheetContent,
  SheetDescription,
  SheetHeader,
  SheetTitle,
} from "@/components/ui/sheet";
import type { GoalWithActions } from "@/lib/types";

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

function makeDraftAction(idx: number): DraftAction {
  return {
    key: `${Date.now()}-${idx}`,
    title: "",
    duration_minutes: 20,
    coin_reward: 10,
    coinsManual: false,
  };
}

interface GoalSheetProps {
  open: boolean;
  editingGoal: GoalWithActions | null;
  isUnlimited: boolean;
  onOpenChange: (open: boolean) => void;
  onCreateGoal: (payload: {
    title: string;
    description?: string;
    color_hex: string;
    actions: { title: string; duration_minutes: number; coin_reward: number }[];
  }) => Promise<boolean>;
  onUpdateGoal: (
    goalId: string,
    payload: { title: string; description: string; color_hex: string }
  ) => Promise<boolean>;
}

export function GoalSheet({
  open,
  editingGoal,
  isUnlimited,
  onOpenChange,
  onCreateGoal,
  onUpdateGoal,
}: GoalSheetProps) {
  return (
    <Sheet open={open} onOpenChange={onOpenChange}>
      <SheetContent
        side="right"
        data-testid="goal-sheet"
        className="bg-[var(--bg-surface)] border-l border-[var(--border-subtle)] text-[var(--text-primary)] overflow-y-auto"
      >
        <SheetHeader>
          <SheetTitle className="text-[var(--text-primary)]">
            {editingGoal ? "Edit goal" : "Add a goal"}
          </SheetTitle>
          <SheetDescription className="text-[var(--text-muted)]">
            {editingGoal
              ? "Update your goal name, note, or route color."
              : "Pick a goal and daily actions to track on Today."}
          </SheetDescription>
        </SheetHeader>

        {open && (
          <GoalSheetForm
            key={`${editingGoal?.id ?? "new"}-${open ? "1" : "0"}`}
            editingGoal={editingGoal}
            isUnlimited={isUnlimited}
            onClose={() => onOpenChange(false)}
            onCreateGoal={onCreateGoal}
            onUpdateGoal={onUpdateGoal}
          />
        )}
      </SheetContent>
    </Sheet>
  );
}

function GoalSheetForm({
  editingGoal,
  isUnlimited,
  onClose,
  onCreateGoal,
  onUpdateGoal,
}: {
  editingGoal: GoalWithActions | null;
  isUnlimited: boolean;
  onClose: () => void;
  onCreateGoal: GoalSheetProps["onCreateGoal"];
  onUpdateGoal: GoalSheetProps["onUpdateGoal"];
}) {
  const [title, setTitle] = useState(editingGoal?.title ?? "");
  const [description, setDescription] = useState(editingGoal?.description ?? "");
  const [color, setColor] = useState<string>(editingGoal?.color_hex || GOAL_COLORS[0]);
  const [draftActions, setDraftActions] = useState<DraftAction[]>([makeDraftAction(0)]);
  const [saving, setSaving] = useState(false);

  function handleMinutesChange(key: string, minutes: number) {
    const clamped = Math.max(1, Math.min(600, minutes || 1));
    setDraftActions((prev) =>
      prev.map((item) =>
        item.key === key
          ? {
              ...item,
              duration_minutes: clamped,
              coin_reward: item.coinsManual ? item.coin_reward : defaultCoins(clamped),
            }
          : item
      )
    );
  }

  async function handleSubmit(e: FormEvent) {
    e.preventDefault();
    if (!title.trim()) return;
    setSaving(true);
    try {
      let ok = false;
      if (editingGoal) {
        ok = await onUpdateGoal(editingGoal.id, {
          title: title.trim(),
          description: description.trim(),
          color_hex: color,
        });
      } else {
        const actions = draftActions
          .filter((a) => a.title.trim().length > 0)
          .map((a) => ({
            title: a.title.trim(),
            duration_minutes: a.duration_minutes,
            coin_reward: a.coin_reward,
          }));
        ok = await onCreateGoal({
          title: title.trim(),
          description: description.trim() || undefined,
          color_hex: color,
          actions,
        });
      }
      if (ok) {
        onClose();
      }
    } finally {
      setSaving(false);
    }
  }

  return (
    <form onSubmit={(e) => void handleSubmit(e)} className="px-4 pb-6 space-y-4">
          <div className="space-y-1.5">
            <label htmlFor="goal-sheet-title" className="text-xs font-medium text-[var(--text-muted)]">
              Goal title
            </label>
            <input
              id="goal-sheet-title"
              type="text"
              required
              maxLength={255}
              value={title}
              onChange={(e) => setTitle(e.target.value)}
              placeholder="e.g., Ship 1degree"
              data-testid="goal-sheet-title-input"
              className="w-full min-h-[44px] rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] px-3 text-sm text-[var(--text-primary)]"
            />
          </div>

          <div className="space-y-1.5">
            <label htmlFor="goal-sheet-desc" className="text-xs font-medium text-[var(--text-muted)]">
              Description (optional)
            </label>
            <input
              id="goal-sheet-desc"
              type="text"
              maxLength={2000}
              value={description}
              onChange={(e) => setDescription(e.target.value)}
              placeholder="Why this route matters"
              className="w-full min-h-[44px] rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] px-3 text-sm text-[var(--text-primary)]"
            />
          </div>

          <div className="flex items-center gap-2">
            <span className="text-xs text-[var(--text-muted)]">Color:</span>
            {GOAL_COLORS.map((hex) => (
              <button
                key={hex}
                type="button"
                aria-label={`Select color ${hex}`}
                onClick={() => setColor(hex)}
                style={{ backgroundColor: hex }}
                className={`h-8 w-8 rounded-full border-2 transition ${
                  color === hex ? "border-white scale-110" : "border-transparent opacity-70"
                }`}
              />
            ))}
          </div>

          {!editingGoal && (
            <div className="space-y-3 pt-2 border-t border-[var(--border-subtle)]">
              <div className="flex items-center justify-between">
                <span className="text-xs font-semibold text-[var(--text-primary)]">
                  Daily actions
                </span>
                <button
                  type="button"
                  disabled={!isUnlimited && draftActions.length >= FREE_MAX_ACTIONS}
                  onClick={() =>
                    setDraftActions((prev) => [...prev, makeDraftAction(prev.length)])
                  }
                  className="min-h-[36px] px-2.5 rounded-lg bg-[var(--bg-elevated)] text-xs font-semibold inline-flex items-center gap-1 disabled:opacity-45"
                >
                  <Plus className="h-3.5 w-3.5" /> Add action
                </button>
              </div>

              {draftActions.map((draft, idx) => (
                <div
                  key={draft.key}
                  className="rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] p-3 space-y-2"
                >
                  <div className="flex items-center gap-2">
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
                      placeholder={`Action ${idx + 1} (e.g., 30m focus)`}
                      data-testid={`goal-sheet-action-title-${idx}`}
                      className="flex-1 min-h-[42px] rounded-lg bg-[var(--bg-surface)] border border-[var(--border-subtle)] px-2.5 text-sm text-[var(--text-primary)]"
                    />
                    {draftActions.length > 1 && (
                      <button
                        type="button"
                        aria-label="Remove action"
                        onClick={() =>
                          setDraftActions((prev) => prev.filter((a) => a.key !== draft.key))
                        }
                        className="min-h-[42px] min-w-[42px] inline-flex items-center justify-center rounded-lg text-red-300 hover:bg-red-500/10"
                      >
                        <Trash2 className="h-4 w-4" />
                      </button>
                    )}
                  </div>
                  <div className="grid grid-cols-2 gap-2">
                    <label className="text-[11px] text-[var(--text-muted)] space-y-1">
                      <span>Minutes (1-600)</span>
                      <input
                        type="number"
                        min={1}
                        max={600}
                        value={draft.duration_minutes}
                        onChange={(e) => handleMinutesChange(draft.key, Number(e.target.value))}
                        data-testid={`goal-sheet-action-minutes-${idx}`}
                        className="w-full min-h-[38px] rounded-lg bg-[var(--bg-surface)] border border-[var(--border-subtle)] px-2.5 text-xs text-[var(--text-primary)]"
                      />
                    </label>
                    <label className="text-[11px] text-[var(--text-muted)] space-y-1">
                      <span>Coins (1-50)</span>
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
                                    coin_reward: Math.max(
                                      1,
                                      Math.min(50, Number(e.target.value) || 1)
                                    ),
                                    coinsManual: true,
                                  }
                                : a
                            )
                          )
                        }
                        className="w-full min-h-[38px] rounded-lg bg-[var(--bg-surface)] border border-[var(--border-subtle)] px-2.5 text-xs text-[var(--text-primary)]"
                      />
                    </label>
                  </div>
                </div>
              ))}
            </div>
          )}

          <button
            type="submit"
            disabled={saving}
            data-testid="goal-sheet-submit"
            className="min-h-[44px] w-full rounded-xl bg-emerald-500 text-slate-950 font-semibold text-sm hover:bg-emerald-400 disabled:opacity-50"
          >
            {saving ? "Saving..." : editingGoal ? "Save goal" : "Create goal"}
          </button>
        </form>
  );
}
