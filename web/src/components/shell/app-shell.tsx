"use client";

import { useEffect, useState } from "react";
import Link from "next/link";
import { usePathname } from "next/navigation";
import { motion, useReducedMotion } from "motion/react";
import { CalendarCheck2, LineChart, LogOut, Sparkles, Volume2 } from "lucide-react";
import { useAuth } from "@/lib/auth-context";
import { getUserInitials } from "@/lib/auth-utils";
import {
  initSharedAudio,
  isSoundEnabled,
  setSoundEnabled,
  unlockSharedAudio,
} from "@/lib/sound-and-timer";
import { CoinIcon } from "@/components/brand/coin-icon";
import { LogoMark } from "@/components/brand/logo-mark";
import { Badge } from "@/components/ui/badge";
import {
  Sheet,
  SheetContent,
  SheetDescription,
  SheetHeader,
  SheetTitle,
} from "@/components/ui/sheet";
import { Switch } from "@/components/ui/switch";
import { cn } from "@/lib/utils";

const NAV_ITEMS = [
  { href: "/today", label: "Today", icon: CalendarCheck2 },
  { href: "/progress", label: "Progress", icon: LineChart },
  { href: "/pro", label: "Pro", icon: Sparkles },
] as const;

export function AppShell({ children }: { children: React.ReactNode }) {
  const { user, logout } = useAuth();
  const pathname = usePathname();
  const shouldReduceMotion = useReducedMotion();
  const [sheetOpen, setSheetOpen] = useState(false);
  const [soundOn, setSoundOn] = useState(() => isSoundEnabled());

  useEffect(() => {
    initSharedAudio();
    const onFirstPointerDown = () => {
      void unlockSharedAudio();
    };
    window.addEventListener("pointerdown", onFirstPointerDown, {
      capture: true,
      once: true,
    });
    return () => {
      window.removeEventListener("pointerdown", onFirstPointerDown, {
        capture: true,
      });
    };
  }, []);

  const initials = getUserInitials(user);
  const coinBalance = user?.coin_balance ?? 0;
  const planLabel =
    user?.role === "admin"
      ? "Admin"
      : user?.has_premium
        ? "Premium"
        : "Free";

  function handleSoundToggle(checked: boolean) {
    setSoundOn(checked);
    setSoundEnabled(checked);
  }

  return (
    <div className="min-h-dvh w-full bg-[var(--bg-canvas)] flex justify-center">
      <div className="w-full max-w-[480px] md:max-w-3xl lg:max-w-5xl min-h-dvh flex flex-col bg-[var(--bg-canvas)] border-x border-[var(--border-subtle)]/40 relative">
        {/* Top Bar */}
        <header className="sticky top-0 z-20 safe-pt bg-[var(--bg-canvas)]/95 backdrop-blur border-b border-[var(--border-subtle)] px-4">
          <div className="h-16 flex items-center justify-between gap-3">
            <Link
              href="/today"
              aria-label="1degree home"
              className="min-h-[44px] inline-flex items-center gap-2.5 rounded-xl pr-2 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-emerald-400"
            >
              <LogoMark size={36} />
              <span className="font-bold tracking-tight text-base text-[var(--text-primary)]">
                1degree
              </span>
            </Link>

            <div className="flex items-center gap-2">
              <div
                aria-label={`Coin balance: ${coinBalance}`}
                aria-live="polite"
                className="min-h-[44px] inline-flex items-center gap-2 px-3 rounded-full bg-[var(--bg-surface)] border border-amber-500/30 shadow-[0_0_16px_rgba(245,185,66,0.12)]"
              >
                <CoinIcon size={20} />
                <motion.span
                  key={coinBalance}
                  initial={shouldReduceMotion ? false : { scale: 1.18, opacity: 0.7 }}
                  animate={{ scale: 1, opacity: 1 }}
                  transition={shouldReduceMotion ? { duration: 0 } : { duration: 0.25 }}
                  className="font-game text-sm text-[var(--coin-gold)] tabular-nums"
                  data-testid="topbar-coin-balance"
                >
                  {coinBalance}
                </motion.span>
              </div>

              <button
                type="button"
                onClick={() => setSheetOpen(true)}
                aria-label="Account sheet"
                data-testid="avatar-sheet-trigger"
                className="min-h-[44px] min-w-[44px] inline-flex items-center justify-center rounded-full border border-[var(--border-subtle)] bg-[var(--bg-surface)] hover:border-emerald-400/50 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-emerald-400 transition"
              >
                <span
                  className="h-10 w-10 rounded-full bg-[var(--bg-elevated)] text-xs font-bold text-[var(--text-primary)] flex items-center justify-center"
                  data-testid="avatar-initials"
                >
                  {initials}
                </span>
              </button>
            </div>
          </div>
        </header>

        {/* Avatar Sheet */}
        <Sheet open={sheetOpen} onOpenChange={setSheetOpen}>
          <SheetContent
            side="right"
            data-testid="avatar-sheet"
            className="bg-[var(--bg-surface)] border-l border-[var(--border-subtle)] text-[var(--text-primary)]"
          >
            <SheetHeader>
              <div className="flex items-center gap-3">
                <span className="h-12 w-12 rounded-full bg-[var(--bg-elevated)] border border-[var(--border-subtle)] text-sm font-bold flex items-center justify-center">
                  {initials}
                </span>
                <div className="min-w-0">
                  <SheetTitle
                    className="text-base font-bold text-[var(--text-primary)] truncate"
                    data-testid="sheet-user-name"
                  >
                    {user?.full_name || "1degree Explorer"}
                  </SheetTitle>
                  {user?.email && (
                    <SheetDescription
                      className="text-xs text-[var(--text-muted)] truncate"
                      data-testid="sheet-user-email"
                    >
                      {user.email}
                    </SheetDescription>
                  )}
                </div>
              </div>
            </SheetHeader>

            <div className="px-4 py-2 space-y-5">
              <div className="flex items-center justify-between rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] px-4 py-3">
                <span className="text-sm text-[var(--text-muted)]">Plan</span>
                <Badge variant="secondary" data-testid="sheet-plan-badge">
                  {planLabel}
                </Badge>
              </div>

              <div className="flex items-center justify-between rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] px-4 py-3 min-h-[52px]">
                <label
                  htmlFor="sound-toggle"
                  className="flex items-center gap-2.5 text-sm font-medium text-[var(--text-primary)] cursor-pointer"
                >
                  <Volume2 className="h-4 w-4 text-[var(--accent-course)]" />
                  <span>Sound effects &amp; alarms</span>
                </label>
                <Switch
                  id="sound-toggle"
                  checked={soundOn}
                  onCheckedChange={handleSoundToggle}
                  data-testid="sheet-sound-switch"
                />
              </div>

              <button
                type="button"
                onClick={() => {
                  setSheetOpen(false);
                  void logout();
                }}
                data-testid="sheet-signout-button"
                className="min-h-[44px] w-full flex items-center justify-center gap-2 px-4 rounded-xl border border-red-500/30 bg-red-500/10 text-sm font-semibold text-red-300 hover:bg-red-500/20 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-red-400 transition"
              >
                <LogOut className="h-4 w-4" />
                <span>Sign out</span>
              </button>
            </div>
          </SheetContent>
        </Sheet>

        {/* Main Content */}
        <main className="flex-1 px-4 pt-5 pb-28">{children}</main>

        {/* Bottom Tab Bar (3 tabs: Today, Progress, Pro) */}
        <nav
          aria-label="Primary navigation"
          className="fixed bottom-0 left-1/2 -translate-x-1/2 w-full max-w-[480px] md:max-w-3xl lg:max-w-5xl z-20 safe-pb bg-[var(--bg-surface)]/95 backdrop-blur border-t border-[var(--border-subtle)]"
        >
          <div className="grid grid-cols-3 gap-1 px-2 py-1.5" data-testid="bottom-nav">
            {NAV_ITEMS.map(({ href, label, icon: Icon }) => {
              const active = pathname === href || pathname?.startsWith(`${href}/`);
              return (
                <Link
                  key={href}
                  href={href}
                  aria-label={label}
                  aria-current={active ? "page" : undefined}
                  className={cn(
                    "min-h-[44px] flex flex-col items-center justify-center gap-1 rounded-xl text-xs font-medium transition focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-emerald-400",
                    active
                      ? "bg-emerald-500/12 text-[var(--accent-course)]"
                      : "text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-elevated)]/60"
                  )}
                >
                  <Icon className="h-4 w-4" />
                  <span>{label}</span>
                </Link>
              );
            })}
          </div>
        </nav>
      </div>
    </div>
  );
}
