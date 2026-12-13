"use client";

import { useState } from "react";
import { motion, useReducedMotion } from "motion/react";
import { ChevronDown, ChevronRight, Pencil, Plus, Trash2 } from "lucide-react";
import { CoinIcon } from "@/components/brand/coin-icon";
import type {
  PriceSuggestionResponse,
  RewardCategory,
  RewardItem,
  RewardRedemptionItem,
} from "@/lib/types";
import { formatEffortDays } from "./reward-sheet";

const CATEGORY_LABELS: Record<RewardCategory, string> = {
  food: "Food",
  fun: "Fun",
  shopping: "Shopping",
  rest: "Rest",
  custom: "Custom",
};

function formatRedemptionDate(isoTimestamp: string): string {
  const dt = new Date(isoTimestamp);
  if (Number.isNaN(dt.getTime())) return "";
  return dt.toLocaleDateString("en-US", {
    month: "short",
    day: "numeric",
  });
}

interface RewardsSectionProps {
  rewards: RewardItem[];
  redemptions: RewardRedemptionItem[];
  suggestion: PriceSuggestionResponse | null;
  coinBalance: number;
  loading: boolean;
  liveAnnouncement: string;
  onAddClick: () => void;
  onEditClick: (reward: RewardItem) => void;
  onDeleteClick: (reward: RewardItem) => void;
  onRedeemClick: (reward: RewardItem) => void;
}

export function RewardsSection({
  rewards,
  redemptions,
  suggestion,
  coinBalance,
  loading,
  liveAnnouncement,
  onAddClick,
  onEditClick,
  onDeleteClick,
  onRedeemClick,
}: RewardsSectionProps) {
  const shouldReduceMotion = useReducedMotion();
  const [historyOpen, setHistoryOpen] = useState(false);

  return (
    <section
      aria-label="Rewards"
      data-testid="rewards-section"
      className="space-y-3 pt-2"
    >
      <div className="flex items-center justify-between gap-2">
        <h2 className="text-base font-bold text-[var(--text-primary)]">Rewards</h2>
        <span className="inline-flex items-center gap-1.5 text-xs font-semibold text-[var(--coin-gold)] tabular-nums">
          <CoinIcon size={14} />
          <motion.span
            key={coinBalance}
            initial={shouldReduceMotion ? false : { scale: 1.15, opacity: 0.7 }}
            animate={{ scale: 1, opacity: 1 }}
            transition={shouldReduceMotion ? { duration: 0 } : { duration: 0.2 }}
            data-testid="rewards-coin-balance"
          >
            {coinBalance} coins
          </motion.span>
        </span>
      </div>

      <div aria-live="polite" className="sr-only" data-testid="rewards-live-status">
        {liveAnnouncement}
      </div>

      {loading ? (
        <div
          data-testid="rewards-loading"
          className="flex gap-3 overflow-x-auto pb-2"
        >
          <div className="h-44 w-56 shrink-0 rounded-2xl border border-[var(--border-subtle)] bg-[var(--bg-surface)]/70 p-4" />
          <div className="h-44 w-56 shrink-0 rounded-2xl border border-[var(--border-subtle)] bg-[var(--bg-surface)]/70 p-4" />
        </div>
      ) : (
        <div
          data-testid="rewards-carousel"
          className="flex gap-3 overflow-x-auto pb-2 snap-x snap-mandatory"
        >
          {rewards.map((reward) => {
            const coinsNeeded = Math.max(0, reward.price - coinBalance);
            const affordable = coinBalance >= reward.price;
            const effortLabel = formatEffortDays(
              reward.price,
              suggestion?.average_daily_coins
            );

            return (
              <article
                key={reward.id}
                data-testid={`reward-card-${reward.id}`}
                className="w-60 shrink-0 snap-start rounded-2xl border border-[var(--border-subtle)] bg-[var(--bg-surface)] p-4 flex flex-col justify-between gap-3"
              >
                <div className="space-y-2">
                  <div className="flex items-start justify-between gap-1.5">
                    <span className="inline-flex min-h-[24px] items-center rounded-full border border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-2.5 text-[11px] font-medium text-[var(--text-muted)]">
                      {CATEGORY_LABELS[reward.category] ?? "Custom"}
                    </span>
                    <div className="flex items-center">
                      <button
                        type="button"
                        onClick={() => onEditClick(reward)}
                        aria-label={`Edit ${reward.name}`}
                        data-testid={`edit-reward-${reward.id}`}
                        className="min-h-[44px] min-w-[44px] inline-flex items-center justify-center rounded-xl text-[var(--text-muted)] hover:bg-[var(--bg-canvas)] hover:text-[var(--text-primary)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-emerald-400"
                      >
                        <Pencil className="h-4 w-4" />
                      </button>
                      <button
                        type="button"
                        onClick={() => onDeleteClick(reward)}
                        aria-label={`Delete ${reward.name}`}
                        data-testid={`delete-reward-${reward.id}`}
                        className="min-h-[44px] min-w-[44px] inline-flex items-center justify-center rounded-xl text-[var(--text-muted)] hover:bg-red-500/10 hover:text-red-300 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-emerald-400"
                      >
                        <Trash2 className="h-4 w-4" />
                      </button>
                    </div>
                  </div>

                  <h3
                    data-testid={`reward-name-${reward.id}`}
                    className="text-sm font-semibold text-[var(--text-primary)] break-words line-clamp-2"
                  >
                    {reward.name}
                  </h3>

                  <div className="space-y-0.5">
                    <p className="inline-flex items-center gap-1.5 text-sm font-bold text-[var(--coin-gold)] tabular-nums">
                      <CoinIcon size={15} /> {reward.price}
                    </p>
                    {effortLabel && (
                      <p className="text-[11px] text-[var(--text-muted)]">
                        {effortLabel}
                      </p>
                    )}
                  </div>
                </div>

                <button
                  type="button"
                  disabled={!affordable}
                  onClick={() => onRedeemClick(reward)}
                  data-testid={`redeem-reward-${reward.id}`}
                  className={`min-h-[44px] w-full rounded-xl px-3 text-xs font-semibold transition focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-emerald-400 ${
                    affordable
                      ? "bg-emerald-500 text-zinc-950 hover:bg-emerald-400"
                      : "border border-[var(--border-subtle)] bg-[var(--bg-canvas)] text-[var(--text-muted)] cursor-not-allowed"
                  }`}
                >
                  {affordable ? "Redeem" : `Need ${coinsNeeded} more`}
                </button>
              </article>
            );
          })}

          <button
            type="button"
            onClick={onAddClick}
            aria-label="Add reward"
            data-testid="add-reward-card"
            className="w-44 min-h-[180px] shrink-0 snap-start rounded-2xl border border-dashed border-[var(--border-subtle)] bg-[var(--bg-surface)]/50 p-4 flex flex-col items-center justify-center gap-2 text-xs font-semibold text-[var(--text-muted)] hover:border-emerald-400/60 hover:text-[var(--text-primary)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-emerald-400 transition"
          >
            <span className="h-11 w-11 rounded-full bg-[var(--bg-elevated)] flex items-center justify-center text-emerald-300">
              <Plus className="h-5 w-5" />
            </span>
            <span>Add reward</span>
          </button>
        </div>
      )}

      {/* Collapsed Redeemed (N) History */}
      <div className="rounded-2xl border border-[var(--border-subtle)] bg-[var(--bg-surface)] px-3.5 py-2">
        <button
          type="button"
          aria-expanded={historyOpen}
          aria-controls="redeemed-history-panel"
          onClick={() => setHistoryOpen((prev) => !prev)}
          data-testid="redeemed-history-toggle"
          className="w-full min-h-[44px] flex items-center justify-between text-xs font-semibold text-[var(--text-primary)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-emerald-400 rounded-lg px-1"
        >
          <span>Redeemed ({redemptions.length})</span>
          {historyOpen ? (
            <ChevronDown className="h-4 w-4 text-[var(--text-muted)]" />
          ) : (
            <ChevronRight className="h-4 w-4 text-[var(--text-muted)]" />
          )}
        </button>

        {historyOpen && (
          <div
            id="redeemed-history-panel"
            data-testid="redeemed-history-panel"
            className="pb-2 pt-1"
          >
            {redemptions.length === 0 ? (
              <p className="px-1 py-2 text-xs text-[var(--text-muted)]">
                No rewards redeemed yet.
              </p>
            ) : (
              <ul className="space-y-1.5">
                {redemptions.map((item) => (
                  <li
                    key={item.id}
                    data-testid={`redemption-row-${item.id}`}
                    className="flex items-center justify-between gap-2 rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-3 py-2 text-xs"
                  >
                    <div className="min-w-0">
                      <p className="font-medium text-[var(--text-primary)] truncate">
                        {item.reward_name}
                      </p>
                      <p className="text-[11px] text-[var(--text-muted)]">
                        {formatRedemptionDate(item.redeemed_at)}
                      </p>
                    </div>
                    <span className="inline-flex shrink-0 items-center gap-1 font-semibold text-[var(--coin-gold)] tabular-nums">
                      <CoinIcon size={12} /> -{item.cost_at_time}
                    </span>
                  </li>
                ))}
              </ul>
            )}
          </div>
        )}
      </div>
    </section>
  );
}
