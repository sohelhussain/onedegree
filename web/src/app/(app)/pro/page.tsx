import { Sparkles } from "lucide-react";

// RouteGuard drops this segment until auth resolves, so opt out of instant-navigation validation.
export const instant = false;

export default function ProPage() {
  return (
    <div className="rounded-2xl bg-[var(--bg-surface)] border border-[var(--border-subtle)] p-6 text-center space-y-3">
      <div className="mx-auto h-12 w-12 rounded-2xl bg-amber-500/10 border border-amber-500/25 flex items-center justify-center text-[var(--coin-gold)]">
        <Sparkles className="h-6 w-6" />
      </div>
      <h1 className="text-lg font-bold text-[var(--text-primary)]">1degree Pro</h1>
      <p className="text-sm text-[var(--text-muted)]">
        Coming soon. Unlimited goals, full flight history, Bklit progress charts, and custom aircraft collectibles.
      </p>
    </div>
  );
}
