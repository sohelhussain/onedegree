export const STAMP_MILESTONES = [1, 7, 14, 21, 30, 50, 75, 100, 150, 200, 300, 365] as const;

export const DAY_COMPLETE_SHOWN_PREFIX = "onedegree:day-complete-shown:";
export const SHARE_SWITCHES_STORAGE_KEY = "onedegree:share-switches:v1";

export interface ShareSwitchesState {
  showStreak: boolean;
  showGoalNames: boolean;
  showCoins: boolean;
}

export const DEFAULT_SHARE_SWITCHES: ShareSwitchesState = {
  showStreak: true,
  showGoalNames: false,
  showCoins: false,
};

export interface StampMilestoneProgress {
  nextStampDay: number | null;
  daysToNextStamp: number | null;
}

export function computeNextStamp(courseDaysTotal: number): StampMilestoneProgress {
  const safeDays = Number.isFinite(courseDaysTotal) ? Math.max(0, Math.floor(courseDaysTotal)) : 0;
  for (const milestone of STAMP_MILESTONES) {
    if (milestone > safeDays) {
      return {
        nextStampDay: milestone,
        daysToNextStamp: milestone - safeDays,
      };
    }
  }
  return {
    nextStampDay: null,
    daysToNextStamp: null,
  };
}

export function isCourseDayMinutes(plannedMinutes: number, doneMinutes: number): boolean {
  if (!Number.isFinite(plannedMinutes) || !Number.isFinite(doneMinutes)) return false;
  return plannedMinutes > 0 && doneMinutes * 2 >= plannedMinutes;
}

export function shouldShowWelcomeBackBanner(
  previousDayPlannedMinutes: number,
  previousDayDoneMinutes: number
): boolean {
  return previousDayPlannedMinutes > 0 && previousDayDoneMinutes === 0;
}

export function formatDayCompleteAnnouncement(
  dayNumber: number,
  doneActions: number,
  plannedActions: number
): string {
  const safeDay = Math.max(1, Math.floor(dayNumber));
  return `Day ${safeDay} complete. ${doneActions} of ${plannedActions} habits.`;
}

export function formatShareCardPreviewAlt(dayNumber: number, streak: number): string {
  return `Share card preview: Day ${Math.max(0, Math.floor(dayNumber))}, streak ${Math.max(0, Math.floor(streak))}`;
}

export type ShareCardInput = {
  dayNumber: number;
  streak: number;
  goalNames?: string[];
  coins?: number;
} & {
  email?: never;
  name?: never;
  fullName?: never;
  full_name?: never;
  avatar?: never;
  avatarUrl?: never;
  avatar_url?: never;
  habitTitles?: never;
  habits?: never;
  actions?: never;
  trigger?: never;
  triggerData?: never;
  triggerNotes?: never;
  notes?: never;
  user?: never;
  userId?: never;
  user_id?: never;
};

export interface ShareCardModel {
  dayNumber: number;
  headline: string;
  tagline: string;
  streak: number | null;
  goalNames: string[];
  extraGoalsCount: number;
  coins: number | null;
  footer: string;
}

const ALLOWED_INPUT_KEYS = new Set(["dayNumber", "streak", "goalNames", "coins"]);

function sanitizePlainText(raw: string, maxLen = 28): string {
  const collapsed = raw.replace(/[\r\n\t]+/g, " ").trim();
  if (collapsed.length <= maxLen) return collapsed;
  return `${collapsed.slice(0, maxLen - 1).trimEnd()}…`;
}

/**
 * Builds the privacy-safe share card view model from an allowlisted set of inputs.
 * Refuses any extra or PII keys at both compile-time (ShareCardInput) and runtime.
 */
export function buildShareCardModel(input: ShareCardInput): ShareCardModel {
  if (!input || typeof input !== "object" || Array.isArray(input)) {
    throw new Error("Invalid share card input");
  }

  for (const key of Object.keys(input)) {
    if (!ALLOWED_INPUT_KEYS.has(key)) {
      throw new Error(`Disallowed share card input field: ${key}`);
    }
  }

  const dayNumber = Number.isFinite(input.dayNumber) ? Math.max(0, Math.floor(input.dayNumber)) : 0;
  const rawStreak = Number.isFinite(input.streak) ? Math.max(0, Math.floor(input.streak)) : 0;

  const cleanedGoals = Array.isArray(input.goalNames)
    ? input.goalNames
        .filter((g): g is string => typeof g === "string")
        .map((g) => sanitizePlainText(g, 28))
        .filter((g) => g.length > 0)
    : [];

  const visibleGoals = cleanedGoals.slice(0, 4);
  const extraGoalsCount = Math.max(0, cleanedGoals.length - visibleGoals.length);

  const coins =
    typeof input.coins === "number" && Number.isFinite(input.coins)
      ? Math.max(0, Math.floor(input.coins))
      : null;

  return {
    dayNumber,
    headline: `Day ${dayNumber}`,
    tagline: "1° on course",
    streak: rawStreak > 0 ? rawStreak : null,
    goalNames: visibleGoals,
    extraGoalsCount,
    coins,
    footer: "1degree.fit",
  };
}

export function dayCompleteShownKey(userId: string, date: string): string {
  return `${DAY_COMPLETE_SHOWN_PREFIX}${userId}:${date}`;
}

export function hasShownDayComplete(userId: string | null | undefined, date: string): boolean {
  if (typeof window === "undefined" || !userId || !date) return false;
  try {
    return window.localStorage.getItem(dayCompleteShownKey(userId, date)) === "1";
  } catch {
    return false;
  }
}

export function markDayCompleteShown(userId: string | null | undefined, date: string): void {
  if (typeof window === "undefined" || !userId || !date) return;
  try {
    window.localStorage.setItem(dayCompleteShownKey(userId, date), "1");
  } catch {
    // Ignore storage quota / private mode failures
  }
}

export function clearDayCompleteShownStorage(): void {
  if (typeof window === "undefined") return;
  try {
    const keys: string[] = [];
    for (let i = 0; i < window.localStorage.length; i += 1) {
      const k = window.localStorage.key(i);
      if (k && k.startsWith(DAY_COMPLETE_SHOWN_PREFIX)) {
        keys.push(k);
      }
    }
    for (const k of keys) {
      window.localStorage.removeItem(k);
    }
  } catch {
    // Ignore storage failures
  }
}

export function loadShareSwitches(): ShareSwitchesState {
  if (typeof window === "undefined") return DEFAULT_SHARE_SWITCHES;
  try {
    const raw = window.localStorage.getItem(SHARE_SWITCHES_STORAGE_KEY);
    if (!raw) return DEFAULT_SHARE_SWITCHES;
    const parsed = JSON.parse(raw) as Partial<ShareSwitchesState>;
    return {
      showStreak:
        typeof parsed.showStreak === "boolean"
          ? parsed.showStreak
          : DEFAULT_SHARE_SWITCHES.showStreak,
      showGoalNames:
        typeof parsed.showGoalNames === "boolean"
          ? parsed.showGoalNames
          : DEFAULT_SHARE_SWITCHES.showGoalNames,
      showCoins:
        typeof parsed.showCoins === "boolean"
          ? parsed.showCoins
          : DEFAULT_SHARE_SWITCHES.showCoins,
    };
  } catch {
    return DEFAULT_SHARE_SWITCHES;
  }
}

export function saveShareSwitches(next: ShareSwitchesState): void {
  if (typeof window === "undefined") return;
  try {
    window.localStorage.setItem(SHARE_SWITCHES_STORAGE_KEY, JSON.stringify(next));
  } catch {
    // Ignore storage failures
  }
}
