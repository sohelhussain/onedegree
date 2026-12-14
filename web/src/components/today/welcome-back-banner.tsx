"use client";

import { X } from "lucide-react";
import { Pilot } from "@/components/brand/pilot";

interface WelcomeBackBannerProps {
  onDismiss: () => void;
}

export function WelcomeBackBanner({ onDismiss }: WelcomeBackBannerProps) {
  return (
    <section
      aria-label="Welcome back"
      data-testid="welcome-back-banner"
      className="rounded-2xl bg-[var(--bg-surface)] border border-[var(--border-subtle)] px-4 py-3 flex items-center justify-between gap-3"
    >
      <div className="flex items-center gap-3 min-w-0">
        <Pilot expression="rest" size={44} />
        <p className="text-sm font-medium text-[var(--text-primary)]">
          Welcome back. One small step today.
        </p>
      </div>

      <button
        type="button"
        onClick={onDismiss}
        aria-label="Dismiss welcome back message"
        data-testid="welcome-back-dismiss"
        className="min-h-[44px] min-w-[44px] inline-flex items-center justify-center rounded-xl border border-[var(--border-subtle)] text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-elevated)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-emerald-400 shrink-0"
      >
        <X className="h-4 w-4" aria-hidden="true" />
      </button>
    </section>
  );
}
