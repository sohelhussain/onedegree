"use client";

import { useEffect, useMemo, useRef, useState } from "react";
import { motion, useReducedMotion } from "motion/react";
import { ArrowLeft, Download, Share2, ShieldCheck } from "lucide-react";
import { toast } from "sonner";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from "@/components/ui/dialog";
import { Switch } from "@/components/ui/switch";
import { Pilot } from "@/components/brand/pilot";
import { Route } from "@/components/brand/route";
import { CoinIcon } from "@/components/brand/coin-icon";
import type { DaySummaryResponse } from "@/lib/types";
import {
  buildShareCardModel,
  formatDayCompleteAnnouncement,
  formatShareCardPreviewAlt,
  loadShareSwitches,
  saveShareSwitches,
  type ShareSwitchesState,
} from "./day-complete-model";
import { renderShareCardBlob, triggerPngDownload } from "./share-card-canvas";

interface DayCompleteDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  summary: DaySummaryResponse | null;
  goalNames: string[];
  returnFocusToRef?: React.RefObject<HTMLButtonElement | null>;
}

export function DayCompleteDialog({
  open,
  onOpenChange,
  summary,
  goalNames,
  returnFocusToRef,
}: DayCompleteDialogProps) {
  const shouldReduceMotion = Boolean(useReducedMotion());
  const titleRef = useRef<HTMLHeadingElement | null>(null);
  const blobRef = useRef<Blob | null>(null);
  const previewUrlRef = useRef<string | null>(null);

  const [view, setView] = useState<"summary" | "share">("summary");
  const [switches, setSwitches] = useState<ShareSwitchesState>(() => loadShareSwitches());
  const [previewState, setPreviewState] = useState<{
    key: string;
    url: string | null;
  }>({ key: "", url: null });
  const [coinAnim, setCoinAnim] = useState<{ key: string; value: number }>({
    key: "",
    value: 0,
  });

  const dayNumber = summary ? Math.max(1, summary.course_days_total) : 1;
  const targetCoins = summary ? summary.coins_earned_net : 0;
  const animKey = `${open ? "open" : "closed"}:${summary?.date ?? ""}:${targetCoins}`;

  // Animate coin count up cleanly when summary opens (instant when reduced motion is enabled).
  useEffect(() => {
    if (!open || !summary || shouldReduceMotion || targetCoins <= 0) return;

    let rafId = 0;
    const start = performance.now();
    const duration = 550;
    const step = (now: number) => {
      const progress = Math.min(1, (now - start) / duration);
      const eased = 1 - Math.pow(1 - progress, 3);
      setCoinAnim({ key: animKey, value: Math.round(targetCoins * eased) });
      if (progress < 1) {
        rafId = window.requestAnimationFrame(step);
      }
    };
    rafId = window.requestAnimationFrame(step);
    return () => window.cancelAnimationFrame(rafId);
  }, [open, summary, shouldReduceMotion, targetCoins, animKey]);

  const cardModel = useMemo(
    () =>
      buildShareCardModel({
        dayNumber,
        streak: switches.showStreak ? summary?.streak_current ?? 0 : 0,
        goalNames: switches.showGoalNames ? goalNames : undefined,
        coins: switches.showCoins ? Math.max(0, targetCoins) : undefined,
      }),
    [
      dayNumber,
      goalNames,
      summary?.streak_current,
      switches.showCoins,
      switches.showGoalNames,
      switches.showStreak,
      targetCoins,
    ]
  );

  const modelKey = useMemo(() => JSON.stringify(cardModel), [cardModel]);

  // Pre-render the PNG Blob whenever the Share panel opens or switches/data change so
  // clicking "Share" invokes navigator.share synchronously inside the tap gesture.
  useEffect(() => {
    if (!open || view !== "share" || !summary) return;
    let active = true;

    void renderShareCardBlob(cardModel)
      .then((blob) => {
        if (!active) return;
        blobRef.current = blob;
        const nextUrl = URL.createObjectURL(blob);
        const prevUrl = previewUrlRef.current;
        previewUrlRef.current = nextUrl;
        if (prevUrl) URL.revokeObjectURL(prevUrl);
        setPreviewState({ key: modelKey, url: nextUrl });
      })
      .catch(() => {
        if (!active) return;
        blobRef.current = null;
        setPreviewState({ key: modelKey, url: null });
        toast.error("Could not prepare share image.");
      });

    return () => {
      active = false;
    };
  }, [open, view, summary, cardModel, modelKey]);

  useEffect(() => {
    return () => {
      if (previewUrlRef.current) {
        URL.revokeObjectURL(previewUrlRef.current);
        previewUrlRef.current = null;
      }
    };
  }, []);

  function handleDialogOpenChange(nextOpen: boolean) {
    if (!nextOpen) {
      setView("summary");
    }
    onOpenChange(nextOpen);
  }

  function updateSwitch(key: keyof ShareSwitchesState, value: boolean) {
    setSwitches((prev) => {
      const next = { ...prev, [key]: value };
      saveShareSwitches(next);
      return next;
    });
  }

  function handleSaveImage() {
    const blob = blobRef.current;
    if (!blob) {
      toast.info("Preparing your card...");
      return;
    }
    triggerPngDownload(blob, dayNumber);
    toast.success(`Saved 1degree-day-${dayNumber}.png`);
  }

  function handleShare() {
    const blob = blobRef.current;
    if (!blob) {
      toast.info("Preparing your card...");
      return;
    }

    const file = new File([blob], `1degree-day-${dayNumber}.png`, {
      type: "image/png",
    });
    const shareText = `Day ${dayNumber} on course. 1degree.fit`;

    if (
      typeof navigator !== "undefined" &&
      typeof navigator.share === "function" &&
      typeof navigator.canShare === "function"
    ) {
      let canShareFiles = false;
      try {
        canShareFiles = navigator.canShare({ files: [file] });
      } catch {
        canShareFiles = false;
      }

      if (canShareFiles) {
        void navigator
          .share({ files: [file], text: shareText })
          .catch((err: unknown) => {
            if (err instanceof Error && err.name === "AbortError") {
              return;
            }
            triggerPngDownload(blob, dayNumber);
            toast.info("Share is unavailable here; downloaded card instead.");
          });
        return;
      }
    }

    triggerPngDownload(blob, dayNumber);
    toast.success(`Downloaded 1degree-day-${dayNumber}.png`);
  }

  if (!summary) return null;

  const displayedCoins =
    shouldReduceMotion || targetCoins <= 0
      ? targetCoins
      : coinAnim.key === animKey
        ? coinAnim.value
        : 0;
  const coinsLabel =
    targetCoins >= 0 ? `+${displayedCoins} coins today` : `${displayedCoins} coins today`;
  const previewUrl = previewState.url;
  const renderingBlob = view === "share" && previewState.key !== modelKey;

  return (
    <Dialog open={open} onOpenChange={handleDialogOpenChange}>
      <DialogContent
        data-testid="day-complete-dialog"
        onOpenAutoFocus={(e) => {
          e.preventDefault();
          titleRef.current?.focus();
        }}
        onCloseAutoFocus={(e) => {
          if (returnFocusToRef?.current) {
            e.preventDefault();
            returnFocusToRef.current.focus();
          }
        }}
        className="inset-0 w-screen h-dvh max-w-none translate-x-0 translate-y-0 rounded-none border-0 bg-[var(--bg-surface)] p-5 overflow-y-auto sm:inset-auto sm:left-[50%] sm:top-[50%] sm:h-auto sm:max-h-[90dvh] sm:w-full sm:max-w-lg sm:-translate-x-1/2 sm:-translate-y-1/2 sm:rounded-2xl sm:border sm:border-[var(--border-subtle)] sm:p-6"
      >
        <p className="sr-only" aria-live="polite" data-testid="day-complete-live">
          {formatDayCompleteAnnouncement(
            dayNumber,
            summary.done_actions,
            summary.planned_actions
          )}
        </p>

        {view === "summary" ? (
          <div className="flex flex-col items-center text-center gap-5 pt-2">
            <Pilot expression="cheer" size={76} />

            <div className="space-y-1.5">
              <p className="text-xs font-semibold uppercase tracking-widest text-[var(--accent-course)]">
                1° on course
              </p>
              <DialogTitle asChild>
                <h2
                  ref={titleRef}
                  tabIndex={-1}
                  data-testid="day-complete-title"
                  className="text-2xl sm:text-3xl font-bold text-[var(--text-primary)] outline-none"
                >
                  Day {dayNumber} complete
                </h2>
              </DialogTitle>
              <DialogDescription className="sr-only">
                Every planned habit for today is complete.
              </DialogDescription>
            </div>

            {/* Coin pop */}
            <motion.div
              data-testid="day-complete-coin-pop"
              initial={shouldReduceMotion ? false : { opacity: 0, scale: 0.92 }}
              animate={{ opacity: 1, scale: 1 }}
              transition={shouldReduceMotion ? { duration: 0 } : { duration: 0.25 }}
              className="inline-flex items-center gap-2 rounded-full bg-amber-500/12 border border-amber-400/35 px-4 py-1.5 text-sm font-game text-[var(--coin-gold)] tabular-nums"
            >
              <CoinIcon size={18} />
              <span>{coinsLabel}</span>
            </motion.div>

            {/* Route graphic */}
            <div className="w-full rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] px-4 py-2.5">
              <Route progress={1} reducedMotion={shouldReduceMotion} />
            </div>

            {/* Three stat boxes */}
            <div className="grid grid-cols-3 gap-2.5 w-full">
              <div className="rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] p-3">
                <p
                  className="text-lg font-bold text-[var(--text-primary)] tabular-nums"
                  data-testid="day-complete-habits-stat"
                >
                  {summary.done_actions}/{summary.planned_actions}
                </p>
                <p className="text-[11px] text-[var(--text-muted)]">Habits</p>
              </div>
              <div className="rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] p-3">
                <p
                  className="text-lg font-bold text-[var(--text-primary)] tabular-nums"
                  data-testid="day-complete-minutes-stat"
                >
                  {summary.done_minutes}m
                </p>
                <p className="text-[11px] text-[var(--text-muted)]">Minutes</p>
              </div>
              <div className="rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] p-3">
                <p
                  className="text-lg font-bold text-[var(--accent-course)] tabular-nums"
                  data-testid="day-complete-streak-stat"
                >
                  {summary.streak_current}
                </p>
                <p className="text-[11px] text-[var(--text-muted)]">Day streak</p>
              </div>
            </div>

            {/* Stamp placeholder ring with subtle stamp-thud */}
            <div className="flex items-center gap-4 w-full rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] px-4 py-3 text-left">
              <motion.div
                data-testid="day-complete-stamp-ring"
                initial={shouldReduceMotion ? false : { scale: 1.18, opacity: 0 }}
                animate={{ scale: 1, opacity: 1 }}
                transition={
                  shouldReduceMotion
                    ? { duration: 0 }
                    : { duration: 0.28, ease: "easeOut", delay: 0.1 }
                }
                className="h-14 w-14 rounded-full border-2 border-dashed border-amber-400/70 bg-amber-500/10 flex flex-col items-center justify-center shrink-0"
              >
                <span className="text-[10px] uppercase tracking-wider text-amber-300">
                  Day
                </span>
                <span className="text-sm font-bold text-amber-200 tabular-nums">
                  {dayNumber}
                </span>
              </motion.div>
              <div className="min-w-0">
                <p className="text-sm font-semibold text-[var(--text-primary)]">
                  Course stamp
                </p>
                <p
                  className="text-xs text-[var(--text-muted)]"
                  data-testid="day-complete-next-stamp"
                >
                  {summary.next_stamp_day !== null && summary.days_to_next_stamp !== null
                    ? `Next stamp at day ${summary.next_stamp_day} (in ${summary.days_to_next_stamp} ${summary.days_to_next_stamp === 1 ? "day" : "days"})`
                    : "All year-one course stamps earned"}
                </p>
              </div>
            </div>

            {/* Primary actions */}
            <div className="flex flex-col sm:flex-row gap-2.5 w-full pt-1">
              <button
                type="button"
                onClick={() => setView("share")}
                data-testid="share-this-day-button"
                className="min-h-[44px] flex-1 px-4 rounded-xl bg-emerald-500 text-slate-950 font-semibold text-sm inline-flex items-center justify-center gap-2 hover:bg-emerald-400 transition focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-emerald-400"
              >
                <Share2 className="h-4 w-4" aria-hidden="true" />
                <span>Share this day</span>
              </button>
              <button
                type="button"
                onClick={() => handleDialogOpenChange(false)}
                data-testid="day-complete-done-button"
                className="min-h-[44px] flex-1 px-4 rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-canvas)] text-[var(--text-primary)] font-semibold text-sm hover:bg-[var(--bg-elevated)] transition focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-emerald-400"
              >
                Done
              </button>
            </div>
          </div>
        ) : (
          <div className="flex flex-col gap-4 pt-1" data-testid="day-complete-share-panel">
            <div className="flex items-center gap-3 pr-10">
              <button
                type="button"
                onClick={() => setView("summary")}
                aria-label="Back to summary"
                data-testid="share-panel-back"
                className="min-h-[44px] min-w-[44px] inline-flex items-center justify-center rounded-xl border border-[var(--border-subtle)] text-[var(--text-primary)] hover:bg-[var(--bg-elevated)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-emerald-400"
              >
                <ArrowLeft className="h-4 w-4" aria-hidden="true" />
              </button>
              <div>
                <DialogTitle asChild>
                  <h2
                    ref={titleRef}
                    tabIndex={-1}
                    className="text-lg font-bold text-[var(--text-primary)] outline-none"
                  >
                    Share Day {dayNumber}
                  </h2>
                </DialogTitle>
                <DialogDescription className="text-xs text-[var(--text-muted)]">
                  Preview your 1080×1350 card
                </DialogDescription>
              </div>
            </div>

            {/* Card preview */}
            <div className="rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] p-3 flex items-center justify-center">
              {previewUrl ? (
                // eslint-disable-next-line @next/next/no-img-element
                <img
                  src={previewUrl}
                  alt={formatShareCardPreviewAlt(
                    dayNumber,
                    switches.showStreak ? summary.streak_current : 0
                  )}
                  data-testid="share-card-preview-img"
                  className="max-h-[300px] w-auto rounded-lg border border-[var(--border-subtle)]"
                />
              ) : (
                <div
                  role="img"
                  aria-label={formatShareCardPreviewAlt(
                    dayNumber,
                    switches.showStreak ? summary.streak_current : 0
                  )}
                  className="h-[260px] w-[208px] rounded-lg bg-[var(--bg-elevated)] flex items-center justify-center text-xs text-[var(--text-muted)]"
                >
                  {renderingBlob ? "Rendering card..." : "Preview unavailable"}
                </div>
              )}
            </div>

            {/* Switches */}
            <div className="space-y-1 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] p-2">
              <label
                htmlFor="share-switch-streak"
                className="min-h-[44px] px-2.5 rounded-lg flex items-center justify-between gap-3 cursor-pointer hover:bg-[var(--bg-elevated)]/60"
              >
                <span className="text-sm font-medium text-[var(--text-primary)]">
                  Show streak
                </span>
                <Switch
                  id="share-switch-streak"
                  checked={switches.showStreak}
                  onCheckedChange={(checked) => updateSwitch("showStreak", checked)}
                  data-testid="share-switch-streak"
                />
              </label>

              <label
                htmlFor="share-switch-goals"
                className="min-h-[44px] px-2.5 rounded-lg flex items-center justify-between gap-3 cursor-pointer hover:bg-[var(--bg-elevated)]/60"
              >
                <span className="text-sm font-medium text-[var(--text-primary)]">
                  Show goal names
                </span>
                <Switch
                  id="share-switch-goals"
                  checked={switches.showGoalNames}
                  onCheckedChange={(checked) => updateSwitch("showGoalNames", checked)}
                  data-testid="share-switch-goals"
                />
              </label>

              <label
                htmlFor="share-switch-coins"
                className="min-h-[44px] px-2.5 rounded-lg flex items-center justify-between gap-3 cursor-pointer hover:bg-[var(--bg-elevated)]/60"
              >
                <span className="text-sm font-medium text-[var(--text-primary)]">
                  Show coins
                </span>
                <Switch
                  id="share-switch-coins"
                  checked={switches.showCoins}
                  onCheckedChange={(checked) => updateSwitch("showCoins", checked)}
                  data-testid="share-switch-coins"
                />
              </label>
            </div>

            {/* Actions */}
            <div className="flex flex-col sm:flex-row gap-2.5">
              <button
                type="button"
                onClick={handleShare}
                disabled={renderingBlob && !previewUrl}
                data-testid="share-card-action-button"
                className="min-h-[44px] flex-1 px-4 rounded-xl bg-emerald-500 text-slate-950 font-semibold text-sm inline-flex items-center justify-center gap-2 hover:bg-emerald-400 disabled:opacity-50 transition focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-emerald-400"
              >
                <Share2 className="h-4 w-4" aria-hidden="true" />
                <span>Share</span>
              </button>
              <button
                type="button"
                onClick={handleSaveImage}
                disabled={renderingBlob && !previewUrl}
                data-testid="save-image-button"
                className="min-h-[44px] flex-1 px-4 rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-canvas)] text-[var(--text-primary)] font-semibold text-sm inline-flex items-center justify-center gap-2 hover:bg-[var(--bg-elevated)] disabled:opacity-50 transition focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-emerald-400"
              >
                <Download className="h-4 w-4" aria-hidden="true" />
                <span>Save image</span>
              </button>
            </div>

            <p className="text-[11px] text-[var(--text-muted)] flex items-center justify-center gap-1.5 text-center">
              <ShieldCheck className="h-3.5 w-3.5 text-emerald-400 shrink-0" aria-hidden="true" />
              <span>Never includes your email, account or trigger notes.</span>
            </p>
          </div>
        )}
      </DialogContent>
    </Dialog>
  );
}
