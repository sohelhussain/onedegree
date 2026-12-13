"use client";

import { FormEvent, useState } from "react";
import Link from "next/link";
import { CoinIcon } from "@/components/brand/coin-icon";
import {
  Sheet,
  SheetContent,
  SheetDescription,
  SheetHeader,
  SheetTitle,
} from "@/components/ui/sheet";
import { ApiError } from "@/lib/api";
import type {
  CreateRewardRequest,
  PriceSuggestionResponse,
  RewardCategory,
  RewardItem,
  UpdateRewardRequest,
} from "@/lib/types";

const MAX_REWARD_PRICE = 50_000;

export const REWARD_CATEGORIES: { id: RewardCategory; label: string }[] = [
  { id: "food", label: "Food" },
  { id: "fun", label: "Fun" },
  { id: "shopping", label: "Shopping" },
  { id: "rest", label: "Rest" },
  { id: "custom", label: "Custom" },
];

export function formatEffortDays(
  price: number,
  averageDailyCoins: number | undefined
): string | null {
  if (!Number.isFinite(price) || price <= 0) return null;
  if (!averageDailyCoins || averageDailyCoins <= 0) return null;
  const days = Math.max(1, Math.round(price / averageDailyCoins));
  return days === 1
    ? "about 1 day of your effort"
    : `about ${days} days of your effort`;
}

interface RewardSheetProps {
  open: boolean;
  editingReward: RewardItem | null;
  suggestion: PriceSuggestionResponse | null;
  isUnlimited: boolean;
  activeRewardCount: number;
  freeMaxRewards: number;
  onOpenChange: (open: boolean) => void;
  onCreateReward: (payload: CreateRewardRequest) => Promise<void>;
  onUpdateReward: (rewardId: string, payload: UpdateRewardRequest) => Promise<void>;
}

export function RewardSheet({
  open,
  editingReward,
  suggestion,
  isUnlimited,
  activeRewardCount,
  freeMaxRewards,
  onOpenChange,
  onCreateReward,
  onUpdateReward,
}: RewardSheetProps) {
  const formKey = editingReward
    ? `edit-${editingReward.id}-${editingReward.updated_at}`
    : `new-${open ? "open" : "closed"}`;

  return (
    <Sheet open={open} onOpenChange={onOpenChange}>
      <SheetContent
        side="bottom"
        data-testid="reward-sheet"
        className="max-h-[90dvh] overflow-y-auto rounded-t-2xl border-t border-[var(--border-subtle)] bg-[var(--bg-surface)] px-4 pb-6 pt-5 sm:mx-auto sm:max-w-lg"
      >
        <SheetHeader className="text-left">
          <SheetTitle className="text-base font-bold text-[var(--text-primary)]">
            {editingReward ? "Edit reward" : "New reward"}
          </SheetTitle>
          <SheetDescription className="text-xs text-[var(--text-muted)]">
            Pick something worth earning with your daily focus coins.
          </SheetDescription>
        </SheetHeader>

        {open && (
          <RewardSheetForm
            key={formKey}
            editingReward={editingReward}
            suggestion={suggestion}
            isUnlimited={isUnlimited}
            activeRewardCount={activeRewardCount}
            freeMaxRewards={freeMaxRewards}
            onClose={() => onOpenChange(false)}
            onCreateReward={onCreateReward}
            onUpdateReward={onUpdateReward}
          />
        )}
      </SheetContent>
    </Sheet>
  );
}

function RewardSheetForm({
  editingReward,
  suggestion,
  isUnlimited,
  activeRewardCount,
  freeMaxRewards,
  onClose,
  onCreateReward,
  onUpdateReward,
}: {
  editingReward: RewardItem | null;
  suggestion: PriceSuggestionResponse | null;
  isUnlimited: boolean;
  activeRewardCount: number;
  freeMaxRewards: number;
  onClose: () => void;
  onCreateReward: RewardSheetProps["onCreateReward"];
  onUpdateReward: RewardSheetProps["onUpdateReward"];
}) {
  const minimumPrice = suggestion?.minimum ?? 10;
  const initialPrice = editingReward
    ? editingReward.price
    : suggestion?.small ?? minimumPrice;

  const [name, setName] = useState(editingReward?.name ?? "");
  const [category, setCategory] = useState<RewardCategory>(
    editingReward?.category ?? "food"
  );
  const [priceInput, setPriceInput] = useState(String(initialPrice));
  const [saving, setSaving] = useState(false);
  const [errorText, setErrorText] = useState<string | null>(null);
  const [limitReached, setLimitReached] = useState(false);

  const atFreeLimit =
    !editingReward && !isUnlimited && activeRewardCount >= freeMaxRewards;
  const parsedPrice = Number.parseInt(priceInput, 10);
  const effortHint = formatEffortDays(parsedPrice, suggestion?.average_daily_coins);

  async function handleSubmit(e: FormEvent) {
    e.preventDefault();
    setErrorText(null);
    setLimitReached(false);

    const trimmed = name.trim();
    if (trimmed.length < 1 || trimmed.length > 60) {
      setErrorText("Reward name must be 1 to 60 characters.");
      return;
    }
    if (!Number.isInteger(parsedPrice) || parsedPrice < minimumPrice) {
      setErrorText(`Price must be at least ${minimumPrice} coins.`);
      return;
    }
    if (parsedPrice > MAX_REWARD_PRICE) {
      setErrorText(`Price cannot exceed ${MAX_REWARD_PRICE.toLocaleString()} coins.`);
      return;
    }

    setSaving(true);
    try {
      if (editingReward) {
        await onUpdateReward(editingReward.id, {
          name: trimmed,
          category,
          price: parsedPrice,
        });
      } else {
        await onCreateReward({
          name: trimmed,
          category,
          price: parsedPrice,
        });
      }
      onClose();
    } catch (err) {
      if (err instanceof ApiError) {
        if (err.code === "REWARD_LIMIT_REACHED") {
          setLimitReached(true);
        }
        setErrorText(err.message);
      } else {
        setErrorText("Could not save reward. Please check your connection.");
      }
    } finally {
      setSaving(false);
    }
  }

  return (
    <form onSubmit={handleSubmit} className="mt-4 space-y-4">
      {(atFreeLimit || limitReached) && (
        <div
          role="alert"
          data-testid="reward-limit-error"
          className="rounded-xl border border-amber-500/40 bg-amber-500/10 px-3.5 py-2.5 text-xs text-amber-200 space-y-1.5"
        >
          <p>
            Free plan allows up to {freeMaxRewards} active rewards. Upgrade to Pro
            for unlimited rewards.
          </p>
          <Link
            href="/pro"
            data-testid="reward-limit-pro-link"
            className="inline-flex min-h-[36px] items-center rounded-lg bg-amber-400 px-3 text-xs font-semibold text-zinc-950 hover:bg-amber-300 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-emerald-400"
          >
            Upgrade to Pro
          </Link>
        </div>
      )}

      {errorText && !limitReached && (
        <div
          role="alert"
          data-testid="reward-form-error"
          className="rounded-xl border border-red-500/40 bg-red-500/10 px-3.5 py-2.5 text-xs text-red-200"
        >
          {errorText}
        </div>
      )}

      <div className="space-y-1.5">
        <label
          htmlFor="reward-name-input"
          className="block text-xs font-semibold text-[var(--text-primary)]"
        >
          Reward name
        </label>
        <input
          id="reward-name-input"
          type="text"
          maxLength={60}
          required
          value={name}
          onChange={(e) => setName(e.target.value)}
          placeholder="e.g., Matcha latte, Movie night"
          data-testid="reward-name-input"
          className="w-full min-h-[44px] rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-3 text-sm text-[var(--text-primary)] placeholder:text-[var(--text-muted)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-emerald-400"
        />
      </div>

      <fieldset className="space-y-1.5">
        <legend className="text-xs font-semibold text-[var(--text-primary)]">
          Category
        </legend>
        <div className="flex flex-wrap gap-2">
          {REWARD_CATEGORIES.map((cat) => {
            const active = category === cat.id;
            return (
              <button
                key={cat.id}
                type="button"
                aria-pressed={active}
                onClick={() => setCategory(cat.id)}
                data-testid={`reward-category-${cat.id}`}
                className={`min-h-[44px] rounded-xl border px-3.5 text-xs font-semibold transition focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-emerald-400 ${
                  active
                    ? "border-emerald-400 bg-emerald-500/15 text-emerald-200"
                    : "border-[var(--border-subtle)] bg-[var(--bg-canvas)] text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                }`}
              >
                {cat.label}
              </button>
            );
          })}
        </div>
      </fieldset>

      <div className="space-y-2">
        <div className="flex items-center justify-between gap-2">
          <label
            htmlFor="reward-price-input"
            className="text-xs font-semibold text-[var(--text-primary)]"
          >
            Price (coins)
          </label>
          <span
            data-testid="reward-min-price"
            className="text-[11px] text-[var(--text-muted)] tabular-nums"
          >
            Minimum: {minimumPrice} coins
          </span>
        </div>

        {suggestion && (
          <div className="grid grid-cols-3 gap-2">
            <button
              type="button"
              onClick={() => setPriceInput(String(suggestion.small))}
              data-testid="reward-preset-small"
              className="min-h-[44px] rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-2.5 py-1.5 text-left hover:border-amber-400/50 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-emerald-400"
            >
              <span className="block text-[11px] text-[var(--text-muted)]">Small</span>
              <span className="inline-flex items-center gap-1 text-xs font-bold text-[var(--coin-gold)] tabular-nums">
                <CoinIcon size={12} /> {suggestion.small}
              </span>
            </button>
            <button
              type="button"
              onClick={() => setPriceInput(String(suggestion.medium))}
              data-testid="reward-preset-medium"
              className="min-h-[44px] rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-2.5 py-1.5 text-left hover:border-amber-400/50 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-emerald-400"
            >
              <span className="block text-[11px] text-[var(--text-muted)]">Medium</span>
              <span className="inline-flex items-center gap-1 text-xs font-bold text-[var(--coin-gold)] tabular-nums">
                <CoinIcon size={12} /> {suggestion.medium}
              </span>
            </button>
            <button
              type="button"
              onClick={() => setPriceInput(String(suggestion.big))}
              data-testid="reward-preset-big"
              className="min-h-[44px] rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-2.5 py-1.5 text-left hover:border-amber-400/50 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-emerald-400"
            >
              <span className="block text-[11px] text-[var(--text-muted)]">Big</span>
              <span className="inline-flex items-center gap-1 text-xs font-bold text-[var(--coin-gold)] tabular-nums">
                <CoinIcon size={12} /> {suggestion.big}
              </span>
            </button>
          </div>
        )}

        <input
          id="reward-price-input"
          type="number"
          step={1}
          max={MAX_REWARD_PRICE}
          value={priceInput}
          onChange={(e) => setPriceInput(e.target.value)}
          data-testid="reward-price-input"
          className="w-full min-h-[44px] rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-3 text-sm text-[var(--text-primary)] tabular-nums focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-emerald-400"
        />

        {effortHint && (
          <p
            data-testid="reward-effort-hint"
            className="text-xs text-[var(--text-muted)]"
          >
            {effortHint}
          </p>
        )}
      </div>

      <div className="flex items-center justify-end gap-2 pt-2">
        <button
          type="button"
          onClick={onClose}
          className="min-h-[44px] rounded-xl border border-[var(--border-subtle)] px-4 text-xs font-semibold text-[var(--text-primary)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-emerald-400"
        >
          Cancel
        </button>
        <button
          type="submit"
          disabled={saving}
          data-testid="reward-save-button"
          className="min-h-[44px] rounded-xl bg-emerald-500 px-5 text-xs font-semibold text-zinc-950 hover:bg-emerald-400 disabled:opacity-50 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-emerald-300"
        >
          {saving ? "Saving..." : editingReward ? "Save changes" : "Add reward"}
        </button>
      </div>
    </form>
  );
}
