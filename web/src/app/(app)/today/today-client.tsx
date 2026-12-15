"use client";

import { FormEvent, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { motion, useReducedMotion } from "motion/react";
import {
  ChevronDown,
  ChevronRight,
  Clock,
  MoreHorizontal,
  Pencil,
  Plus,
  Repeat,
  RotateCcw,
  Timer,
  Trash2,
} from "lucide-react";
import { toast } from "sonner";
import { useAuth } from "@/lib/auth-context";
import {
  addActionApi,
  ApiError,
  archiveActionApi,
  archiveGoalApi,
  archiveRewardApi,
  completeTodoApi,
  createGoalApi,
  createRewardApi,
  createTodoApi,
  deleteTodoApi,
  getDaySummaryApi,
  getRewardPriceSuggestionApi,
  listGoalsApi,
  listRewardRedemptionsApi,
  listRewardsApi,
  listTicksApi,
  listTodosApi,
  redeemRewardApi,
  undoTickApi,
  updateActionApi,
  updateGoalApi,
  updateRewardApi,
  updateTodoApi,
  upsertTickApi,
} from "@/lib/api";
import type {
  ActionItem,
  CreateRewardRequest,
  DaySummaryResponse,
  GoalWithActions,
  ListTodosResponse,
  PriceSuggestionResponse,
  RewardItem,
  RewardRedemptionItem,
  TickItem,
  TodoItem,
  UpdateRewardRequest,
} from "@/lib/types";
import {
  formatCountdownClock,
  hasAlarmedForEnd,
  initSharedAudio,
  loadCountdown,
  markAlarmedForEnd,
  playAlarmSound,
  playTearSound,
  saveCountdown,
  stopAlarmSound,
  unlockSharedAudio,
  type StoredCountdown,
} from "@/lib/sound-and-timer";
import { MarkerText, Mark } from "@/components/kokonutui/marker-text";
import TearButton from "@/components/kokonutui/tear-button";
import { CoinIcon } from "@/components/brand/coin-icon";
import { Switch } from "@/components/ui/switch";
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import { DeleteConfirmDialog, type DeleteTargetKind } from "@/components/today/delete-confirm-dialog";
import { DayCompleteDialog } from "@/components/today/day-complete-dialog";
import {
  hasShownDayComplete,
  markDayCompleteShown,
  shouldShowWelcomeBackBanner,
} from "@/components/today/day-complete-model";
import { GoalSheet } from "@/components/today/goal-sheet";
import { WelcomeBackBanner } from "@/components/today/welcome-back-banner";
import { RedeemDialog } from "@/components/rewards/redeem-dialog";
import { RewardSheet } from "@/components/rewards/reward-sheet";
import { RewardsSection } from "@/components/rewards/rewards-section";

const FREE_MAX_GOALS = 3;
const FREE_MAX_ACTIONS = 5;
const FREE_MAX_REWARDS = 5;

function addDaysIso(isoDate: string, days: number): string {
  const [y, m, d] = isoDate.split("-").map(Number);
  const dt = new Date(Date.UTC(y, m - 1, d + days));
  return dt.toISOString().slice(0, 10);
}

function formatOriginDate(isoDate: string): string {
  const [y, m, d] = isoDate.split("-").map(Number);
  const dt = new Date(Date.UTC(y, m - 1, d));
  return dt.toLocaleDateString("en-US", {
    month: "short",
    day: "numeric",
    timeZone: "UTC",
  });
}

interface DeleteState {
  kind: DeleteTargetKind;
  id: string;
  goalId?: string;
  title: string;
}

export default function TodayPage() {
  const { user, updateCoinBalance } = useAuth();
  const shouldReduceMotion = useReducedMotion();
  const isUnlimited = Boolean(user?.has_premium || user?.role === "admin");

  const [goals, setGoals] = useState<GoalWithActions[]>([]);
  const [selectedGoalId, setSelectedGoalId] = useState<string>("all");
  const [ticks, setTicks] = useState<TickItem[]>([]);
  const [todosData, setTodosData] = useState<ListTodosResponse | null>(null);
  const [todayDate, setTodayDate] = useState<string | null>(null);
  const [todoTab, setTodoTab] = useState<"today" | "tomorrow">("today");
  const [loading, setLoading] = useState(true);

  // Floating +coins burst feedback
  const burstIdRef = useRef(0);
  const [coinBurst, setCoinBurst] = useState<{ key: number; amount: number } | null>(null);

  // Done today accordion (collapsed by default)
  const [doneOpen, setDoneOpen] = useState(false);

  // Goal menu / sheet
  const [goalMenuId, setGoalMenuId] = useState<string | null>(null);
  const [goalSheetOpen, setGoalSheetOpen] = useState(false);
  const [editingGoal, setEditingGoal] = useState<GoalWithActions | null>(null);
  const longPressRef = useRef<number | null>(null);

  // Action inline add/edit
  const [addingActionGoalId, setAddingActionGoalId] = useState<string | null>(null);
  const [newActionTitle, setNewActionTitle] = useState("");
  const [newActionMinutes, setNewActionMinutes] = useState(20);
  const [editingAction, setEditingAction] = useState<ActionItem | null>(null);
  const [editActionTitle, setEditActionTitle] = useState("");
  const [editActionMinutes, setEditActionMinutes] = useState(20);
  const [editActionCoins, setEditActionCoins] = useState(10);

  // Delete confirm dialog
  const [deleteTarget, setDeleteTarget] = useState<DeleteState | null>(null);

  // Add to-do form
  const [todoFormOpen, setTodoFormOpen] = useState(false);
  const [newTodoTitle, setNewTodoTitle] = useState("");
  const [newTodoMinutes, setNewTodoMinutes] = useState("");
  const [newTodoLoop, setNewTodoLoop] = useState(false);

  // Day-complete & welcome-back state
  const [daySummary, setDaySummary] = useState<DaySummaryResponse | null>(null);
  const [dayCompleteOpen, setDayCompleteOpen] = useState(false);
  const [welcomeBackDismissed, setWelcomeBackDismissed] = useState(false);
  const daySummaryRef = useRef<DaySummaryResponse | null>(null);
  const dayCompleteTimerRef = useRef<number | null>(null);
  const summaryButtonRef = useRef<HTMLButtonElement | null>(null);

  useEffect(() => {
    daySummaryRef.current = daySummary;
  }, [daySummary]);

  useEffect(() => {
    return () => {
      if (dayCompleteTimerRef.current !== null) {
        window.clearTimeout(dayCompleteTimerRef.current);
      }
    };
  }, []);

  // Rewards state
  const [rewards, setRewards] = useState<RewardItem[]>([]);
  const [redemptions, setRedemptions] = useState<RewardRedemptionItem[]>([]);
  const [priceSuggestion, setPriceSuggestion] = useState<PriceSuggestionResponse | null>(null);
  const [rewardsLoading, setRewardsLoading] = useState(true);
  const [rewardSheetOpen, setRewardSheetOpen] = useState(false);
  const [editingReward, setEditingReward] = useState<RewardItem | null>(null);
  const [redeemTarget, setRedeemTarget] = useState<RewardItem | null>(null);
  const [rewardsAnnouncement, setRewardsAnnouncement] = useState("");

  // Countdown state
  const userId = user?.id ?? null;
  const loadedUserIdRef = useRef<string | null>(userId);
  const [countdownState, setCountdown] = useState<StoredCountdown | null>(() =>
    loadCountdown(user?.id)
  );
  const countdown = userId ? countdownState : null;
  const [nowMs, setNowMs] = useState<number>(() => Date.now());
  const [switchCountdownCandidate, setSwitchCountdownCandidate] =
    useState<ActionItem | null>(null);
  const [stopCountdownCandidate, setStopCountdownCandidate] =
    useState<ActionItem | null>(null);
  const [soundBlockedAlarm, setSoundBlockedAlarm] = useState<{
    actionId: string;
    title: string;
  } | null>(null);
  const wakeLockRef = useRef<WakeLockSentinel | null>(null);
  const goalsRef = useRef<GoalWithActions[]>(goals);
  const countdownRef = useRef<StoredCountdown | null>(countdown);
  const countdownStartedAtRef = useRef<number>(0);

  useEffect(() => {
    goalsRef.current = goals;
  }, [goals]);

  useEffect(() => {
    countdownRef.current = countdown;
  }, [countdown]);

  useEffect(() => {
    initSharedAudio();
  }, []);

  useEffect(() => {
    if (!userId || loadedUserIdRef.current === userId) return;
    loadedUserIdRef.current = userId;
    const id = window.setTimeout(() => {
      setCountdown(loadCountdown(userId));
    }, 0);
    return () => window.clearTimeout(id);
  }, [userId]);

  const getActionTitle = useCallback((actionId: string): string => {
    for (const g of goalsRef.current) {
      const found = g.actions.find((a) => a.id === actionId);
      if (found) return found.title;
    }
    return "Habit";
  }, []);

  const countdownActionTitle = useMemo(() => {
    if (!countdown) return "";
    for (const g of goals) {
      const found = g.actions.find((a) => a.id === countdown.actionId);
      if (found) return found.title;
    }
    return "Habit";
  }, [countdown, goals]);

  // Wake Lock management while a countdown is running
  const releaseWakeLock = useCallback(() => {
    const sentinel = wakeLockRef.current;
    wakeLockRef.current = null;
    if (sentinel) {
      sentinel.release().catch(() => {});
    }
  }, []);

  const acquireWakeLock = useCallback(async () => {
    if (typeof navigator === "undefined" || !("wakeLock" in navigator)) return;
    try {
      const sentinel = await navigator.wakeLock.request("screen");
      wakeLockRef.current = sentinel;
    } catch {
      // Ignore silently when Wake Lock is denied or unsupported
    }
  }, []);

  const handleEnableSoundAndReplay = useCallback(async () => {
    const unlocked = await unlockSharedAudio(true);
    if (unlocked) {
      setSoundBlockedAlarm(null);
      await playAlarmSound();
    } else {
      toast.error("Sound is still blocked by your browser.");
    }
  }, []);

  const triggerAlarmOnce = useCallback(
    (item: StoredCountdown) => {
      if (!userId || hasAlarmedForEnd(userId, item.endTimeMs)) return;
      markAlarmedForEnd(userId, item.endTimeMs);
      const title = getActionTitle(item.actionId);
      void playAlarmSound().then((played) => {
        if (!played) {
          setSoundBlockedAlarm({ actionId: item.actionId, title });
          toast.warning(`Time is up: ${title}`, {
            duration: 30_000,
            action: {
              label: "Enable sound",
              onClick: () => {
                void handleEnableSoundAndReplay();
              },
            },
            onDismiss: () => stopAlarmSound(),
          });
          return;
        }
        toast.info(`Time is up: ${title}`, {
          duration: 30_000,
          action: {
            label: "Stop alarm",
            onClick: () => stopAlarmSound(),
          },
          onDismiss: () => stopAlarmSound(),
        });
      });
    },
    [getActionTitle, handleEnableSoundAndReplay, userId]
  );

  useEffect(() => {
    if (!countdown) {
      releaseWakeLock();
      return;
    }
    const now = Date.now();
    const remaining = countdown.endTimeMs - now;
    const syncTimer = window.setTimeout(() => setNowMs(Date.now()), 0);
    if (remaining <= 0) {
      releaseWakeLock();
      triggerAlarmOnce(countdown);
      return () => window.clearTimeout(syncTimer);
    }

    void acquireWakeLock();
    const id = window.setInterval(() => {
      const current = Date.now();
      setNowMs(current);
      if (countdown.endTimeMs - current <= 0) {
        window.clearInterval(id);
        releaseWakeLock();
        triggerAlarmOnce(countdown);
      }
    }, 500);

    return () => {
      window.clearTimeout(syncTimer);
      window.clearInterval(id);
      releaseWakeLock();
    };
  }, [countdown, acquireWakeLock, releaseWakeLock, triggerAlarmOnce]);

  useEffect(() => {
    const onVisibility = () => {
      if (document.visibilityState !== "visible") return;
      const current = Date.now();
      const active =
        countdownRef.current ?? (userId ? loadCountdown(userId, current) : null);
      if (!active) return;
      setNowMs(current);
      if (!countdownRef.current) {
        countdownRef.current = active;
        setCountdown(active);
      }
      if (active.endTimeMs <= current) {
        releaseWakeLock();
        triggerAlarmOnce(active);
      }
    };
    document.addEventListener("visibilitychange", onVisibility);
    return () => document.removeEventListener("visibilitychange", onVisibility);
  }, [releaseWakeLock, triggerAlarmOnce, userId]);

  const refreshDaySummary = useCallback(async (): Promise<DaySummaryResponse | null> => {
    try {
      const fresh = await getDaySummaryApi();
      daySummaryRef.current = fresh;
      setDaySummary(fresh);
      return fresh;
    } catch {
      return null;
    }
  }, []);

  const refreshRewardsState = useCallback(async () => {
    try {
      const [rewardsRes, suggestionRes] = await Promise.all([
        listRewardsApi(),
        getRewardPriceSuggestionApi(),
      ]);
      setRewards(rewardsRes.rewards);
      setPriceSuggestion(suggestionRes);
    } catch {
      // ignore background refresh error
    }
  }, []);

  useEffect(() => {
    let active = true;
    async function fetchRewardsInitial() {
      try {
        const [rewardsRes, redemptionsRes, suggestionRes] = await Promise.all([
          listRewardsApi(),
          listRewardRedemptionsApi(20, 0),
          getRewardPriceSuggestionApi(),
        ]);
        if (!active) return;
        setRewards(rewardsRes.rewards);
        setRedemptions(redemptionsRes.redemptions);
        setPriceSuggestion(suggestionRes);
      } catch (err) {
        if (!active) return;
        toast.error(err instanceof ApiError ? err.message : "Could not load rewards");
      } finally {
        if (active) setRewardsLoading(false);
      }
    }
    void fetchRewardsInitial();
    return () => {
      active = false;
    };
  }, []);

  useEffect(() => {
    let active = true;
    async function fetchData() {
      try {
        const [goalsRes, todosTodayRes] = await Promise.all([
          listGoalsApi(false),
          listTodosApi(),
        ]);
        const resolvedToday = todosTodayRes.date;
        const [ticksRes, activeTodosRes, daySummaryRes] = await Promise.all([
          listTicksApi(resolvedToday, resolvedToday),
          todoTab === "today"
            ? Promise.resolve(todosTodayRes)
            : listTodosApi(addDaysIso(resolvedToday, 1)),
          getDaySummaryApi().catch(() => null),
        ]);
        if (!active) return;
        setTodayDate(resolvedToday);
        setGoals(goalsRes);
        setTicks(ticksRes);
        setTodosData(activeTodosRes);
        if (daySummaryRes) setDaySummary(daySummaryRes);
        updateCoinBalance(activeTodosRes.coin_balance);
      } catch (err) {
        if (!active) return;
        toast.error(err instanceof ApiError ? err.message : "Could not load Today data");
      } finally {
        if (active) setLoading(false);
      }
    }
    void fetchData();
    return () => {
      active = false;
    };
  }, [todoTab, updateCoinBalance]);

  const doneTickByAction = useMemo(() => {
    const map = new Map<string, TickItem>();
    for (const t of ticks) {
      if (t.status === "done") {
        map.set(t.action_id, t);
      }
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
        if (doneTickByAction.has(a.id)) {
          completed += a.duration_minutes;
        }
      }
    }
    const pct = planned > 0 ? Math.min(100, Math.round((completed / planned) * 100)) : 0;
    return { planned, completed, pct };
  }, [goals, doneTickByAction]);

  const visibleGoals = useMemo(
    () =>
      selectedGoalId === "all"
        ? goals
        : goals.filter((g) => g.id === selectedGoalId),
    [goals, selectedGoalId]
  );

  const openHabits = useMemo(
    () =>
      visibleGoals.flatMap((g) =>
        g.actions
          .filter((a) => !a.is_archived && !doneTickByAction.has(a.id))
          .map((a) => ({ action: a, goal: g }))
      ),
    [visibleGoals, doneTickByAction]
  );

  const doneHabitsToday = useMemo(
    () =>
      goals.flatMap((g) =>
        g.actions
          .filter((a) => !a.is_archived && doneTickByAction.has(a.id))
          .map((a) => ({
            action: a,
            goal: g,
            tick: doneTickByAction.get(a.id)!,
          }))
      ),
    [goals, doneTickByAction]
  );

  const openTodos = useMemo(
    () => (todosData?.todos ?? []).filter((t) => !t.is_completed),
    [todosData]
  );

  const doneTodosToday = useMemo(
    () =>
      (todosData?.todos ?? []).filter(
        (t) => t.is_completed && t.completed_at !== null
      ),
    [todosData]
  );

  const doneTodayTotalCount = doneHabitsToday.length + doneTodosToday.length;

  function triggerCoinBurst(amount: number) {
    if (amount <= 0) return;
    const key = (burstIdRef.current += 1);
    setCoinBurst({ key, amount });
    window.setTimeout(() => {
      setCoinBurst((prev) => (prev && prev.key === key ? null : prev));
    }, 1500);
  }

  const clearCountdown = useCallback(() => {
    stopAlarmSound();
    setSoundBlockedAlarm(null);
    saveCountdown(userId, null);
    countdownStartedAtRef.current = 0;
    countdownRef.current = null;
    setCountdown(null);
  }, [userId]);

  async function handleTearHabit(action: ActionItem): Promise<boolean> {
    try {
      const res = await upsertTickApi(action.id, {
        date: todayDate ?? undefined,
        status: "done",
      });
      playTearSound();
      triggerCoinBurst(res.coins_earned);
      updateCoinBalance(res.coin_balance);

      if ((countdownRef.current ?? countdown)?.actionId === action.id) {
        clearCountdown();
      }

      const delay = shouldReduceMotion ? 0 : 280;
      window.setTimeout(() => {
        setTicks((prev) => [...prev.filter((t) => t.action_id !== action.id), res]);
      }, delay);

      void refreshDaySummary().then((freshSummary) => {
        if (!freshSummary?.is_complete) return;
        if (hasShownDayComplete(userId, freshSummary.date)) return;
        markDayCompleteShown(userId, freshSummary.date);
        const openDialogWithVibrate = () => {
          if (!daySummaryRef.current?.is_complete) return;
          setDayCompleteOpen(true);
          if (
            !shouldReduceMotion &&
            typeof navigator !== "undefined" &&
            typeof navigator.vibrate === "function"
          ) {
            try {
              navigator.vibrate(15);
            } catch {
              // Ignore vibration failures
            }
          }
        };
        if (shouldReduceMotion) {
          openDialogWithVibrate();
          return;
        }
        if (dayCompleteTimerRef.current !== null) {
          window.clearTimeout(dayCompleteTimerRef.current);
        }
        dayCompleteTimerRef.current = window.setTimeout(() => {
          dayCompleteTimerRef.current = null;
          openDialogWithVibrate();
        }, 500);
      });
      return true;
    } catch (err) {
      toast.error(
        err instanceof ApiError
          ? err.message
          : "Could not complete action. Check your connection and try again."
      );
      return false;
    }
  }

  async function handleUndoHabit(action: ActionItem) {
    try {
      const res = await undoTickApi(action.id, todayDate ?? undefined);
      setTicks((prev) => prev.filter((t) => t.action_id !== action.id));
      updateCoinBalance(res.coin_balance);
      toast.success(`Undid "${action.title}"`);
      if (dayCompleteTimerRef.current !== null) {
        window.clearTimeout(dayCompleteTimerRef.current);
        dayCompleteTimerRef.current = null;
      }
      const freshSummary = await refreshDaySummary();
      if (!freshSummary?.is_complete) {
        setDayCompleteOpen(false);
      }
    } catch (err) {
      toast.error(err instanceof ApiError ? err.message : "Could not undo tick");
    }
  }

  const startCountdownNow = useCallback(
    (action: ActionItem) => {
      stopAlarmSound();
      setSoundBlockedAlarm(null);
      void unlockSharedAudio();
      const now = Date.now();
      const next: StoredCountdown = {
        actionId: action.id,
        endTimeMs: now + action.duration_minutes * 60_000,
        durationMinutes: action.duration_minutes,
      };
      countdownStartedAtRef.current = now;
      countdownRef.current = next;
      saveCountdown(userId, next, now);
      setCountdown(next);
      setNowMs(now);
    },
    [userId]
  );

  const handleCountdownButtonClick = useCallback(
    (action: ActionItem) => {
      const active = countdownRef.current ?? countdown;
      const currentNow = Date.now();

      if (active && active.actionId === action.id) {
        if (active.endTimeMs <= currentNow) {
          clearCountdown();
          return;
        }
        if (currentNow - countdownStartedAtRef.current < 400) {
          return;
        }
        setStopCountdownCandidate(action);
        return;
      }

      void unlockSharedAudio();

      if (active && active.actionId !== action.id && active.endTimeMs > currentNow) {
        setSwitchCountdownCandidate(action);
        return;
      }

      startCountdownNow(action);
    },
    [clearCountdown, countdown, startCountdownNow]
  );

  async function handleTearTodo(todo: TodoItem): Promise<boolean> {
    try {
      const res = await completeTodoApi(todo.id);
      playTearSound();
      triggerCoinBurst(res.todo.coins_earned);
      updateCoinBalance(res.coin_balance);

      const delay = shouldReduceMotion ? 0 : 280;
      window.setTimeout(() => {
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
      }, delay);
      void refreshDaySummary();
      return true;
    } catch (err) {
      toast.error(
        err instanceof ApiError
          ? err.message
          : "Could not complete to-do. Check your connection and try again."
      );
      return false;
    }
  }

  async function handleToggleTodoLoop(todo: TodoItem) {
    try {
      const updated = await updateTodoApi(todo.id, { is_loop: !todo.is_loop });
      setTodosData((prev) =>
        prev
          ? { ...prev, todos: prev.todos.map((t) => (t.id === todo.id ? updated : t)) }
          : prev
      );
    } catch (err) {
      toast.error(err instanceof ApiError ? err.message : "Could not update loop");
    }
  }

  async function handleCreateTodo(e: FormEvent) {
    e.preventDefault();
    if (!newTodoTitle.trim() || !todayDate) return;
    const targetDate = todoTab === "today" ? todayDate : addDaysIso(todayDate, 1);
    const parsedMins = newTodoMinutes.trim() ? Number(newTodoMinutes) : undefined;
    try {
      const created = await createTodoApi({
        title: newTodoTitle.trim(),
        target_date: targetDate,
        duration_minutes: parsedMins,
        is_loop: newTodoLoop,
      });
      setTodosData((prev) =>
        prev ? { ...prev, todos: [...prev.todos, created] } : prev
      );
      setNewTodoTitle("");
      setNewTodoMinutes("");
      setNewTodoLoop(false);
      setTodoFormOpen(false);
    } catch (err) {
      toast.error(err instanceof ApiError ? err.message : "Could not create to-do");
    }
  }

  async function handleAddActionToGoal(e: FormEvent, goalId: string) {
    e.preventDefault();
    if (!newActionTitle.trim()) return;
    try {
      const created = await addActionApi(goalId, {
        title: newActionTitle.trim(),
        duration_minutes: newActionMinutes,
      });
      setGoals((prev) =>
        prev.map((g) =>
          g.id === goalId ? { ...g, actions: [...g.actions, created] } : g
        )
      );
      setAddingActionGoalId(null);
      setNewActionTitle("");
      setNewActionMinutes(20);
      void refreshDaySummary();
    } catch (err) {
      toast.error(err instanceof ApiError ? err.message : "Could not add action");
    }
  }

  async function handleSaveEditedAction(e: FormEvent) {
    e.preventDefault();
    if (!editingAction || !editActionTitle.trim()) return;
    try {
      const updated = await updateActionApi(editingAction.id, {
        title: editActionTitle.trim(),
        duration_minutes: editActionMinutes,
        coin_reward: editActionCoins,
      });
      setGoals((prev) =>
        prev.map((g) => ({
          ...g,
          actions: g.actions.map((a) => (a.id === updated.id ? updated : a)),
        }))
      );
      setEditingAction(null);
    } catch (err) {
      toast.error(err instanceof ApiError ? err.message : "Could not update action");
    }
  }

  async function handleConfirmDelete() {
    if (!deleteTarget) return;
    try {
      if (deleteTarget.kind === "goal") {
        await archiveGoalApi(deleteTarget.id);
        const deletedGoal = goals.find((g) => g.id === deleteTarget.id);
        const activeId = (countdownRef.current ?? countdown)?.actionId;
        if (activeId && deletedGoal?.actions.some((a) => a.id === activeId)) {
          clearCountdown();
        }
        setGoals((prev) => prev.filter((g) => g.id !== deleteTarget.id));
        if (selectedGoalId === deleteTarget.id) setSelectedGoalId("all");
        void refreshRewardsState();
        void refreshDaySummary();
      } else if (deleteTarget.kind === "action") {
        await archiveActionApi(deleteTarget.id);
        if ((countdownRef.current ?? countdown)?.actionId === deleteTarget.id) {
          clearCountdown();
        }
        setGoals((prev) =>
          prev.map((g) => ({
            ...g,
            actions: g.actions.filter((a) => a.id !== deleteTarget.id),
          }))
        );
        void refreshRewardsState();
        void refreshDaySummary();
      } else if (deleteTarget.kind === "reward") {
        await archiveRewardApi(deleteTarget.id);
        setRewards((prev) => prev.filter((r) => r.id !== deleteTarget.id));
        setRewardsAnnouncement(`Deleted reward ${deleteTarget.title}.`);
        toast.success(`Deleted "${deleteTarget.title}"`);
      } else {
        await deleteTodoApi(deleteTarget.id);
        setTodosData((prev) =>
          prev
            ? { ...prev, todos: prev.todos.filter((t) => t.id !== deleteTarget.id) }
            : prev
        );
      }
      setDeleteTarget(null);
    } catch (err) {
      toast.error(err instanceof ApiError ? err.message : "Could not delete item");
    }
  }

  async function handleCreateReward(payload: CreateRewardRequest) {
    const created = await createRewardApi(payload);
    setRewards((prev) => [created, ...prev]);
    setRewardsAnnouncement(`Added reward ${created.name} for ${created.price} coins.`);
    toast.success(`Added "${created.name}"`);
  }

  async function handleUpdateReward(rewardId: string, payload: UpdateRewardRequest) {
    const updated = await updateRewardApi(rewardId, payload);
    setRewards((prev) => prev.map((r) => (r.id === rewardId ? updated : r)));
    setRewardsAnnouncement(`Updated reward ${updated.name}.`);
    toast.success(`Updated "${updated.name}"`);
  }

  async function handleConfirmRedeem(reward: RewardItem, idempotencyKey: string) {
    try {
      const res = await redeemRewardApi(reward.id, idempotencyKey);
      updateCoinBalance(res.coin_balance);
      setRedemptions((prev) =>
        prev.some((item) => item.id === res.redemption.id)
          ? prev
          : [res.redemption, ...prev]
      );
      setRewardsAnnouncement(
        `Redeemed ${reward.name}. ${res.coin_balance} coins remaining.`
      );
      toast.success(`Redeemed "${reward.name}" (-${res.redemption.cost_at_time} coins)`);
      void refreshRewardsState();
    } catch (err) {
      if (err instanceof ApiError && err.code === "INSUFFICIENT_COINS") {
        try {
          const fresh = await listRewardsApi();
          updateCoinBalance(fresh.coin_balance);
          setRewards(fresh.rewards);
        } catch {
          // keep error display even if refresh fails
        }
      }
      throw err;
    }
  }

  const paidTodoCount = todosData?.paid_today_count ?? 0;
  const todoCoinCap = todosData?.daily_coin_cap ?? 3;
  const atGoalLimit = !isUnlimited && goals.length >= FREE_MAX_GOALS;

  const countdownRemainingMs = countdown ? countdown.endTimeMs - nowMs : 0;
  const countdownMinuteStep = countdown
    ? countdownRemainingMs <= 0
      ? 0
      : Math.max(1, Math.ceil(countdownRemainingMs / 60_000))
    : null;
  const countdownActionName = countdown
    ? goals
        .flatMap((g) => g.actions)
        .find((a) => a.id === countdown.actionId)?.title ?? "habit"
    : null;
  const countdownLiveAnnouncement =
    countdown && countdownMinuteStep !== null && countdownActionName
      ? countdownMinuteStep === 0
        ? `Time is up for ${countdownActionName}`
        : `${countdownMinuteStep} ${countdownMinuteStep === 1 ? "minute" : "minutes"} remaining for ${countdownActionName}`
      : "";

  return (
    <div className="space-y-6">
      <div
        aria-live="polite"
        data-testid="countdown-live-announcement"
        className="sr-only"
      >
        {countdownLiveAnnouncement}
      </div>
      {soundBlockedAlarm && (
        <div
          role="alert"
          data-testid="time-up-banner"
          className="rounded-2xl border border-amber-400/50 bg-amber-500/15 px-4 py-3 flex flex-wrap items-center justify-between gap-3"
        >
          <div className="space-y-0.5">
            <p className="text-sm font-semibold text-amber-100">
              Time is up: {soundBlockedAlarm.title}
            </p>
            <p className="text-xs text-amber-200/80">
              Sound was blocked by your browser. Tap Enable sound to allow alarms.
            </p>
          </div>
          <div className="flex items-center gap-2">
            <button
              type="button"
              onClick={() => void handleEnableSoundAndReplay()}
              data-testid="time-up-enable-sound"
              className="min-h-[38px] px-3 rounded-xl bg-amber-400 text-slate-950 text-xs font-semibold hover:bg-amber-300 transition"
            >
              Enable sound
            </button>
            <button
              type="button"
              onClick={() => {
                stopAlarmSound();
                setSoundBlockedAlarm(null);
              }}
              data-testid="time-up-dismiss"
              className="min-h-[38px] px-3 rounded-xl border border-amber-400/40 text-xs font-semibold text-amber-100 hover:bg-amber-500/20 transition"
            >
              Dismiss
            </button>
          </div>
        </div>
      )}

      {/* Welcome back banner after a zero-score day */}
      {daySummary &&
        shouldShowWelcomeBackBanner(
          daySummary.previous_day_planned_minutes,
          daySummary.previous_day_done_minutes
        ) &&
        !welcomeBackDismissed && (
          <WelcomeBackBanner onDismiss={() => setWelcomeBackDismissed(true)} />
        )}

      {/* You gave X% Bar */}
      <section className="rounded-2xl bg-[var(--bg-surface)] border border-[var(--border-subtle)] p-5 space-y-3 relative">
        <div className="flex items-center justify-between gap-3">
          <div>
            <p className="text-xs uppercase tracking-wider text-[var(--accent-course)] font-semibold">
              Today {todayDate ? `· ${todayDate}` : ""}
            </p>
            <h1 className="text-xl font-bold text-[var(--text-primary)]" data-testid="you-gave-heading">
              You gave {summary.pct}%
            </h1>
          </div>

          <div className="flex items-center gap-2 relative">
            {daySummary?.is_complete && (
              <button
                ref={summaryButtonRef}
                type="button"
                onClick={() => setDayCompleteOpen(true)}
                data-testid="todays-summary-button"
                className="min-h-[44px] px-3.5 rounded-xl bg-emerald-500/15 border border-emerald-400/40 text-xs font-semibold text-emerald-300 hover:bg-emerald-500/25 transition focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-emerald-400"
              >
                Today&apos;s summary
              </button>
            )}
            {coinBurst && (
              <motion.span
                key={coinBurst.key}
                initial={shouldReduceMotion ? { opacity: 1 } : { opacity: 0, y: 6 }}
                animate={shouldReduceMotion ? { opacity: 1 } : { opacity: 1, y: -12 }}
                className="text-xs font-game text-[var(--coin-gold)]"
                data-testid="coin-burst"
                aria-live="polite"
              >
                +{coinBurst.amount}
              </motion.span>
            )}
            <span className="text-xs text-[var(--text-muted)]">
              {summary.completed}/{summary.planned} min
            </span>
          </div>
        </div>

        <div className="h-3 rounded-full bg-[var(--bg-canvas)] overflow-hidden border border-[var(--border-subtle)]">
          <div
            className="h-full rounded-full bg-emerald-500 transition-all"
            style={{ width: `${summary.pct}%` }}
          />
        </div>

        {/* Goal Chips */}
        <div className="flex flex-wrap items-center gap-2 pt-1" data-testid="goal-chips">
          <button
            type="button"
            onClick={() => setSelectedGoalId("all")}
            className={`min-h-[44px] px-3.5 rounded-xl border text-xs font-semibold transition focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-emerald-400 ${
              selectedGoalId === "all"
                ? "bg-emerald-500 text-slate-950 border-emerald-500"
                : "bg-[var(--bg-canvas)] text-[var(--text-muted)] border-[var(--border-subtle)]"
            }`}
          >
            All ({goals.length})
          </button>

          {goals.map((goal) => {
            const selected = selectedGoalId === goal.id;
            const menuOpen = goalMenuId === goal.id;
            return (
              <div key={goal.id} className="relative inline-flex items-center">
                <button
                  type="button"
                  onClick={() => setSelectedGoalId(selected ? "all" : goal.id)}
                  onPointerDown={() => {
                    longPressRef.current = window.setTimeout(() => {
                      setGoalMenuId(goal.id);
                    }, 500);
                  }}
                  onPointerUp={() => {
                    if (longPressRef.current) {
                      window.clearTimeout(longPressRef.current);
                      longPressRef.current = null;
                    }
                  }}
                  onPointerCancel={() => {
                    if (longPressRef.current) {
                      window.clearTimeout(longPressRef.current);
                      longPressRef.current = null;
                    }
                  }}
                  data-testid={`goal-chip-${goal.id}`}
                  className={`min-h-[44px] pl-3 pr-9 rounded-xl border text-xs font-semibold inline-flex items-center gap-2 transition focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-emerald-400 ${
                    selected
                      ? "bg-[var(--bg-elevated)] text-[var(--text-primary)] border-emerald-400"
                      : "bg-[var(--bg-canvas)] text-[var(--text-primary)] border-[var(--border-subtle)]"
                  }`}
                >
                  <span
                    className="h-2.5 w-2.5 rounded-full shrink-0"
                    style={{ backgroundColor: goal.color_hex }}
                  />
                  <span className="max-w-[140px] truncate">{goal.title}</span>
                </button>
                <button
                  type="button"
                  aria-label={`Goal actions for ${goal.title}`}
                  onClick={() => setGoalMenuId(menuOpen ? null : goal.id)}
                  data-testid={`goal-menu-trigger-${goal.id}`}
                  className="absolute right-1 min-h-[36px] min-w-[32px] inline-flex items-center justify-center rounded-lg text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                >
                  <MoreHorizontal className="h-4 w-4" />
                </button>

                {menuOpen && (
                  <div
                    role="menu"
                    className="absolute left-0 top-full mt-1.5 z-30 w-44 rounded-xl bg-[var(--bg-surface)] border border-[var(--border-subtle)] shadow-xl p-1.5 space-y-1"
                  >
                    <button
                      type="button"
                      role="menuitem"
                      onClick={() => {
                        setGoalMenuId(null);
                        setEditingGoal(goal);
                        setGoalSheetOpen(true);
                      }}
                      className="min-h-[40px] w-full px-3 rounded-lg text-left text-xs font-medium hover:bg-[var(--bg-elevated)] flex items-center gap-2"
                    >
                      <Pencil className="h-3.5 w-3.5" /> Edit goal
                    </button>
                    <button
                      type="button"
                      role="menuitem"
                      disabled={
                        !isUnlimited &&
                        goal.actions.filter((a) => !a.is_archived).length >= FREE_MAX_ACTIONS
                      }
                      onClick={() => {
                        setGoalMenuId(null);
                        setAddingActionGoalId(goal.id);
                      }}
                      className="min-h-[40px] w-full px-3 rounded-lg text-left text-xs font-medium hover:bg-[var(--bg-elevated)] flex items-center gap-2 disabled:opacity-40"
                    >
                      <Plus className="h-3.5 w-3.5" /> Add action
                    </button>
                    <button
                      type="button"
                      role="menuitem"
                      onClick={() => {
                        setGoalMenuId(null);
                        setDeleteTarget({ kind: "goal", id: goal.id, title: goal.title });
                      }}
                      data-testid={`goal-delete-${goal.id}`}
                      className="min-h-[40px] w-full px-3 rounded-lg text-left text-xs font-medium text-red-300 hover:bg-red-500/10 flex items-center gap-2"
                    >
                      <Trash2 className="h-3.5 w-3.5" /> Delete goal
                    </button>
                  </div>
                )}
              </div>
            );
          })}

          <button
            type="button"
            disabled={atGoalLimit}
            aria-label="Add goal"
            onClick={() => {
              setEditingGoal(null);
              setGoalSheetOpen(true);
            }}
            data-testid="add-goal-chip-button"
            className="min-h-[44px] min-w-[44px] px-3 rounded-xl border border-dashed border-[var(--border-subtle)] text-xs font-semibold text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:border-emerald-400 disabled:opacity-40 inline-flex items-center justify-center gap-1"
          >
            <Plus className="h-4 w-4" />
            <span>{atGoalLimit ? `${FREE_MAX_GOALS}/${FREE_MAX_GOALS}` : "Goal"}</span>
          </button>
        </div>
      </section>

      {/* Inline Add Action Form when triggered from Goal Menu */}
      {addingActionGoalId && (
        <form
          onSubmit={(e) => void handleAddActionToGoal(e, addingActionGoalId)}
          className="rounded-2xl bg-[var(--bg-surface)] border border-emerald-500/30 p-4 space-y-3"
        >
          <p className="text-xs font-semibold text-[var(--text-primary)]">Add daily action</p>
          <div className="flex flex-col sm:flex-row gap-2">
            <input
              type="text"
              required
              maxLength={255}
              value={newActionTitle}
              onChange={(e) => setNewActionTitle(e.target.value)}
              placeholder="Action title"
              className="flex-1 min-h-[44px] rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] px-3 text-sm"
            />
            <input
              type="number"
              min={1}
              max={600}
              value={newActionMinutes}
              onChange={(e) =>
                setNewActionMinutes(Math.max(1, Math.min(600, Number(e.target.value) || 20)))
              }
              className="w-24 min-h-[44px] rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] px-3 text-sm"
            />
            <button
              type="submit"
              className="min-h-[44px] px-4 rounded-xl bg-emerald-500 text-slate-950 text-xs font-semibold"
            >
              Add
            </button>
            <button
              type="button"
              onClick={() => setAddingActionGoalId(null)}
              className="min-h-[44px] px-3 rounded-xl border border-[var(--border-subtle)] text-xs text-[var(--text-muted)]"
            >
              Cancel
            </button>
          </div>
        </form>
      )}

      {/* Habits Section */}
      <section className="rounded-2xl bg-[var(--bg-surface)] border border-[var(--border-subtle)] p-5 space-y-4">
        <div className="space-y-1">
          <h2 className="text-lg font-bold text-[var(--text-primary)]">
            <MarkerText>
              <Mark type="underline" color="#f87171">
                Be honest with yourself
              </Mark>
            </MarkerText>
          </h2>
          <p className="text-xs text-[var(--text-muted)]">
            Tear off completed actions to earn coins. Countdown alarms play only while this app is open.
          </p>
        </div>

        {loading ? (
          <p className="text-sm text-[var(--text-muted)]">Loading habits...</p>
        ) : openHabits.length === 0 ? (
          <div className="rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] p-5 text-center space-y-2">
            <p className="text-sm text-[var(--text-muted)]">
              {goals.length === 0
                ? "Add a goal using + above to start flying your route."
                : "All visible habits are done for today."}
            </p>
          </div>
        ) : (
          <ul className="space-y-3">
            {openHabits.map(({ action, goal }) => {
              const isTimerForThis = countdown?.actionId === action.id;
              const remainingMs = isTimerForThis && countdown ? countdown.endTimeMs - nowMs : 0;
              const isTimeUp = isTimerForThis && remainingMs <= 0;
              const clockLabel = formatCountdownClock(remainingMs);

              return (
                <li
                  key={action.id}
                  data-testid={`habit-row-${action.id}`}
                  className="space-y-2"
                >
                  {editingAction?.id === action.id ? (
                    <form
                      onSubmit={(e) => void handleSaveEditedAction(e)}
                      className="rounded-xl bg-[var(--bg-canvas)] border border-emerald-500/30 p-3 space-y-2"
                    >
                      <input
                        type="text"
                        required
                        maxLength={255}
                        value={editActionTitle}
                        onChange={(e) => setEditActionTitle(e.target.value)}
                        className="w-full min-h-[42px] rounded-lg bg-[var(--bg-surface)] border border-[var(--border-subtle)] px-3 text-sm"
                      />
                      <div className="grid grid-cols-2 gap-2">
                        <input
                          type="number"
                          min={1}
                          max={600}
                          value={editActionMinutes}
                          onChange={(e) => setEditActionMinutes(Number(e.target.value))}
                          className="min-h-[40px] rounded-lg bg-[var(--bg-surface)] border border-[var(--border-subtle)] px-2.5 text-xs"
                        />
                        <input
                          type="number"
                          min={1}
                          max={50}
                          value={editActionCoins}
                          onChange={(e) => setEditActionCoins(Number(e.target.value))}
                          className="min-h-[40px] rounded-lg bg-[var(--bg-surface)] border border-[var(--border-subtle)] px-2.5 text-xs"
                        />
                      </div>
                      <div className="flex justify-end gap-2">
                        <button
                          type="button"
                          onClick={() => setEditingAction(null)}
                          className="min-h-[38px] px-3 rounded-lg border border-[var(--border-subtle)] text-xs"
                        >
                          Cancel
                        </button>
                        <button
                          type="submit"
                          className="min-h-[38px] px-3 rounded-lg bg-emerald-500 text-slate-950 text-xs font-semibold"
                        >
                          Save
                        </button>
                      </div>
                    </form>
                  ) : (
                    <>
                      <TearButton
                        tone="surface"
                        icon={
                          <span
                            className="h-3 w-3 rounded-full"
                            style={{ backgroundColor: goal.color_hex }}
                          />
                        }
                        label={action.title}
                        description={`${action.duration_minutes} min, +${action.coin_reward} coins`}
                        stubLabel="Tear"
                        confirmedLabel="Done"
                        confirmedDescription={`+${action.coin_reward} coins`}
                        resetAfter={0}
                        stubTestId={`habit-tear-${action.id}`}
                        bodyAction={
                          <button
                            type="button"
                            onClick={() => handleCountdownButtonClick(action)}
                            data-testid={`countdown-btn-${action.id}`}
                            aria-label={
                              isTimeUp
                                ? `Time is up for ${action.title}`
                                : isTimerForThis
                                  ? `${Math.max(1, Math.ceil(remainingMs / 60_000))} min left for ${action.title}, cancel countdown`
                                  : `Start countdown for ${action.title}`
                            }
                            title={
                              isTimeUp
                                ? "Stop alarm"
                                : isTimerForThis
                                  ? "Cancel countdown"
                                  : "Start countdown"
                            }
                            className={`min-h-[44px] inline-flex items-center justify-center rounded-xl border text-xs font-semibold transition motion-reduce:transition-none focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-emerald-400 ${
                              isTimeUp
                                ? `px-2.5 gap-1 bg-red-500/20 border-red-400 text-red-200 ${shouldReduceMotion ? "" : "animate-pulse motion-reduce:animate-none"}`
                                : isTimerForThis
                                  ? "px-2.5 gap-1 bg-amber-500/15 border-amber-400 text-amber-200"
                                  : "min-w-[44px] bg-[var(--bg-canvas)]/70 border-[var(--border-subtle)] text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                            }`}
                          >
                            <Timer className="h-4 w-4 shrink-0" aria-hidden="true" />
                            {(isTimeUp || isTimerForThis) && (
                              <span className="whitespace-nowrap tabular-nums">
                                {isTimeUp ? "Time is up" : clockLabel}
                              </span>
                            )}
                          </button>
                        }
                        onConfirm={() => handleTearHabit(action)}
                      />

                      <div className="flex items-center justify-end gap-1 px-1">
                        <button
                          type="button"
                          aria-label={`Edit ${action.title}`}
                          onClick={() => {
                            setEditingAction(action);
                            setEditActionTitle(action.title);
                            setEditActionMinutes(action.duration_minutes);
                            setEditActionCoins(action.coin_reward);
                          }}
                          className="min-h-[44px] min-w-[44px] inline-flex items-center justify-center rounded-xl text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                        >
                          <Pencil className="h-4 w-4" />
                        </button>
                        <button
                          type="button"
                          aria-label={`Delete ${action.title}`}
                          onClick={() =>
                            setDeleteTarget({
                              kind: "action",
                              id: action.id,
                              title: action.title,
                            })
                          }
                          data-testid={`delete-action-${action.id}`}
                          className="min-h-[44px] min-w-[44px] inline-flex items-center justify-center rounded-xl text-[var(--text-muted)] hover:text-red-300"
                        >
                          <Trash2 className="h-4 w-4" />
                        </button>
                      </div>
                    </>
                  )}
                </li>
              );
            })}
          </ul>
        )}
      </section>

      {/* To-dos Section */}
      <section className="rounded-2xl bg-[var(--bg-surface)] border border-[var(--border-subtle)] p-5 space-y-4">
        <div className="flex flex-col sm:flex-row sm:items-center sm:justify-between gap-3">
          <div>
            <h2 className="text-base font-bold text-[var(--text-primary)]">To-dos</h2>
            <p className="text-xs text-[var(--text-muted)]">
              +5 coins each, first {todoCoinCap} a day ({paidTodoCount}/{todoCoinCap} paid today)
            </p>
          </div>

          <div className="inline-flex rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] p-1">
            <button
              type="button"
              onClick={() => setTodoTab("today")}
              data-testid="todos-tab-today"
              className={`min-h-[40px] px-3.5 rounded-lg text-xs font-semibold transition ${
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
              className={`min-h-[40px] px-3.5 rounded-lg text-xs font-semibold transition ${
                todoTab === "tomorrow"
                  ? "bg-emerald-500 text-slate-950"
                  : "text-[var(--text-muted)]"
              }`}
            >
              Tomorrow
            </button>
          </div>
        </div>

        <ul className="space-y-3">
          {openTodos.map((todo) => {
            const coinDesc =
              paidTodoCount < todoCoinCap ? "+5 coins" : "No coins left today";
            const originLabel = todo.origin_date
              ? ` · from ${formatOriginDate(todo.origin_date)}`
              : "";

            return (
              <li key={todo.id} data-testid={`todo-row-${todo.id}`} className="space-y-1.5">
                <TearButton
                  tone="surface"
                  icon={<Clock className="h-4 w-4 text-emerald-300" />}
                  label={todo.title}
                  description={`${coinDesc}${originLabel}`}
                  stubLabel="Tear"
                  confirmedLabel="Done"
                  confirmedDescription={paidTodoCount < todoCoinCap ? "+5 coins" : "Done"}
                  resetAfter={0}
                  stubTestId={`todo-tear-${todo.id}`}
                  onConfirm={() => handleTearTodo(todo)}
                />
                <div className="flex items-center justify-between px-1">
                  <div className="flex items-center gap-2 text-xs text-[var(--text-muted)]">
                    {todo.is_loop && (
                      <span
                        className="inline-flex items-center gap-1 text-emerald-300"
                        data-testid={`todo-loop-badge-${todo.id}`}
                      >
                        <Repeat className="h-3.5 w-3.5" />
                        <span>Loop</span>
                      </span>
                    )}
                    {todo.origin_date && (
                      <span data-testid={`todo-origin-${todo.id}`}>
                        from {formatOriginDate(todo.origin_date)}
                      </span>
                    )}
                  </div>
                  <div className="flex items-center gap-1">
                    <button
                      type="button"
                      aria-label={todo.is_loop ? "Turn off loop" : "Turn on loop"}
                      onClick={() => void handleToggleTodoLoop(todo)}
                      data-testid={`loop-todo-${todo.id}`}
                      className={`min-h-[44px] min-w-[44px] inline-flex items-center justify-center rounded-xl transition ${
                        todo.is_loop
                          ? "text-emerald-300 bg-emerald-500/10"
                          : "text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                      }`}
                    >
                      <Repeat className="h-4 w-4" />
                    </button>
                    <button
                      type="button"
                      aria-label={`Delete ${todo.title}`}
                      onClick={() =>
                        setDeleteTarget({
                          kind: "to-do",
                          id: todo.id,
                          title: todo.title,
                        })
                      }
                      data-testid={`delete-todo-${todo.id}`}
                      className="min-h-[44px] min-w-[44px] inline-flex items-center justify-center rounded-xl text-[var(--text-muted)] hover:text-red-300"
                    >
                      <Trash2 className="h-4 w-4" />
                    </button>
                  </div>
                </div>
              </li>
            );
          })}
        </ul>

        {todoFormOpen ? (
          <form
            onSubmit={(e) => void handleCreateTodo(e)}
            className="rounded-xl bg-[var(--bg-canvas)] border border-emerald-500/30 p-3.5 space-y-3"
          >
            <input
              type="text"
              required
              maxLength={255}
              value={newTodoTitle}
              onChange={(e) => setNewTodoTitle(e.target.value)}
              placeholder={`Add a to-do for ${todoTab}`}
              data-testid="new-todo-title"
              className="w-full min-h-[44px] rounded-xl bg-[var(--bg-surface)] border border-[var(--border-subtle)] px-3 text-sm text-[var(--text-primary)]"
            />
            <div className="flex flex-wrap items-center justify-between gap-3">
              <div className="flex items-center gap-4">
                <label className="text-xs text-[var(--text-muted)] flex items-center gap-1.5">
                  <span>Minutes:</span>
                  <input
                    type="number"
                    min={1}
                    max={600}
                    placeholder="10"
                    value={newTodoMinutes}
                    onChange={(e) => setNewTodoMinutes(e.target.value)}
                    className="w-16 min-h-[40px] rounded-lg bg-[var(--bg-surface)] border border-[var(--border-subtle)] px-2 text-xs text-[var(--text-primary)]"
                  />
                </label>

                <label className="inline-flex items-center gap-2 text-xs font-medium text-[var(--text-primary)] cursor-pointer min-h-[44px]">
                  <Switch
                    checked={newTodoLoop}
                    onCheckedChange={setNewTodoLoop}
                    data-testid="new-todo-loop-toggle"
                  />
                  <span>Loop</span>
                </label>
              </div>

              <div className="flex gap-2">
                <button
                  type="button"
                  onClick={() => setTodoFormOpen(false)}
                  className="min-h-[44px] px-3.5 rounded-xl border border-[var(--border-subtle)] text-xs text-[var(--text-muted)]"
                >
                  Cancel
                </button>
                <button
                  type="submit"
                  data-testid="submit-todo-button"
                  className="min-h-[44px] px-4 rounded-xl bg-emerald-500 text-slate-950 text-xs font-semibold"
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

      {/* Collapsed Done Today Section */}
      <section className="rounded-2xl bg-[var(--bg-surface)] border border-[var(--border-subtle)] overflow-hidden">
        <button
          type="button"
          aria-expanded={doneOpen}
          onClick={() => setDoneOpen((o) => !o)}
          data-testid="done-today-toggle"
          className="min-h-[52px] w-full px-5 flex items-center justify-between text-sm font-semibold text-[var(--text-primary)] hover:bg-[var(--bg-elevated)]/40 transition"
        >
          <span>Done today ({doneTodayTotalCount})</span>
          {doneOpen ? (
            <ChevronDown className="h-4 w-4 text-[var(--text-muted)]" />
          ) : (
            <ChevronRight className="h-4 w-4 text-[var(--text-muted)]" />
          )}
        </button>

        {doneOpen && (
          <div className="px-5 pb-4 pt-1 space-y-2 border-t border-[var(--border-subtle)]">
            {doneTodayTotalCount === 0 ? (
              <p className="text-xs text-[var(--text-muted)] py-2">
                Nothing completed yet today.
              </p>
            ) : (
              <ul className="space-y-2">
                {doneHabitsToday.map(({ action, tick }) => (
                  <li
                    key={action.id}
                    data-testid={`done-habit-${action.id}`}
                    className="rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] px-3.5 py-2.5 flex items-center justify-between gap-2"
                  >
                    <div className="min-w-0">
                      <p className="text-sm font-medium text-[var(--text-muted)] line-through truncate">
                        {action.title}
                      </p>
                      <p className="text-[11px] text-[var(--coin-gold)] flex items-center gap-1">
                        <CoinIcon size={12} /> +{tick.coins_earned} coins
                      </p>
                    </div>
                    <button
                      type="button"
                      onClick={() => void handleUndoHabit(action)}
                      data-testid={`undo-habit-${action.id}`}
                      className="min-h-[40px] px-3 rounded-lg border border-[var(--border-subtle)] text-xs font-semibold text-[var(--text-primary)] hover:border-red-400 hover:text-red-300 inline-flex items-center gap-1"
                    >
                      <RotateCcw className="h-3.5 w-3.5" /> Undo
                    </button>
                  </li>
                ))}

                {doneTodosToday.map((todo) => (
                  <li
                    key={todo.id}
                    data-testid={`done-todo-${todo.id}`}
                    className="rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] px-3.5 py-2.5 flex items-center justify-between gap-2"
                  >
                    <div className="min-w-0">
                      <p className="text-sm font-medium text-[var(--text-muted)] line-through truncate">
                        {todo.title}
                      </p>
                      <p className="text-[11px] text-[var(--coin-gold)] flex items-center gap-1">
                        <CoinIcon size={12} /> +{todo.coins_earned} coins
                      </p>
                    </div>
                    <span className="text-[11px] text-[var(--text-muted)]">To-do</span>
                  </li>
                ))}
              </ul>
            )}
          </div>
        )}
      </section>

      {/* Rewards Section */}
      <RewardsSection
        rewards={rewards}
        redemptions={redemptions}
        suggestion={priceSuggestion}
        coinBalance={user?.coin_balance ?? 0}
        loading={rewardsLoading}
        liveAnnouncement={rewardsAnnouncement}
        onAddClick={() => {
          setEditingReward(null);
          setRewardSheetOpen(true);
        }}
        onEditClick={(reward) => {
          setEditingReward(reward);
          setRewardSheetOpen(true);
        }}
        onDeleteClick={(reward) =>
          setDeleteTarget({
            kind: "reward",
            id: reward.id,
            title: reward.name,
          })
        }
        onRedeemClick={(reward) => setRedeemTarget(reward)}
      />

      {/* Goal Add / Edit Sheet */}
      <GoalSheet
        open={goalSheetOpen}
        editingGoal={editingGoal}
        isUnlimited={isUnlimited}
        onOpenChange={setGoalSheetOpen}
        onCreateGoal={async (payload) => {
          try {
            const created = await createGoalApi(payload);
            setGoals((prev) => [...prev, created]);
            void refreshRewardsState();
            return true;
          } catch (err) {
            toast.error(err instanceof ApiError ? err.message : "Could not create goal");
            return false;
          }
        }}
        onUpdateGoal={async (goalId, payload) => {
          try {
            const updated = await updateGoalApi(goalId, payload);
            setGoals((prev) => prev.map((g) => (g.id === goalId ? updated : g)));
            return true;
          } catch (err) {
            toast.error(err instanceof ApiError ? err.message : "Could not update goal");
            return false;
          }
        }}
      />

      {/* Reward Add / Edit Sheet */}
      <RewardSheet
        open={rewardSheetOpen}
        editingReward={editingReward}
        suggestion={priceSuggestion}
        isUnlimited={isUnlimited}
        activeRewardCount={rewards.length}
        freeMaxRewards={FREE_MAX_REWARDS}
        onOpenChange={setRewardSheetOpen}
        onCreateReward={handleCreateReward}
        onUpdateReward={handleUpdateReward}
      />

      {/* Reward Redeem Confirmation Dialog */}
      <RedeemDialog
        reward={redeemTarget}
        onOpenChange={(open) => {
          if (!open) setRedeemTarget(null);
        }}
        onConfirmRedeem={handleConfirmRedeem}
      />

      {/* Delete AlertDialog */}
      <DeleteConfirmDialog
        open={deleteTarget !== null}
        kind={deleteTarget?.kind ?? "goal"}
        itemTitle={deleteTarget?.title}
        onOpenChange={(open) => {
          if (!open) setDeleteTarget(null);
        }}
        onConfirm={handleConfirmDelete}
      />

      {/* Stop Running Countdown Confirmation AlertDialog */}
      <AlertDialog
        open={stopCountdownCandidate !== null}
        onOpenChange={(open) => {
          if (!open) setStopCountdownCandidate(null);
        }}
      >
        <AlertDialogContent data-testid="stop-countdown-dialog">
          <AlertDialogHeader>
            <AlertDialogTitle>Stop this countdown?</AlertDialogTitle>
            <AlertDialogDescription>
              A countdown for &ldquo;{stopCountdownCandidate?.title}&rdquo; is still running.
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel autoFocus data-testid="keep-countdown-running">
              Keep running
            </AlertDialogCancel>
            <AlertDialogAction
              variant="destructive"
              onClick={() => {
                clearCountdown();
                setStopCountdownCandidate(null);
              }}
              data-testid="confirm-stop-countdown"
            >
              Stop countdown
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>

      {/* Single Countdown Confirmation AlertDialog */}
      <AlertDialog
        open={switchCountdownCandidate !== null}
        onOpenChange={(open) => {
          if (!open) setSwitchCountdownCandidate(null);
        }}
      >
        <AlertDialogContent data-testid="switch-countdown-dialog">
          <AlertDialogHeader>
            <AlertDialogTitle>Replace running countdown?</AlertDialogTitle>
            <AlertDialogDescription>
              A countdown for &ldquo;{countdownActionTitle}&rdquo; is already running. Stop it and start &ldquo;
              {switchCountdownCandidate?.title}&rdquo;?
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel autoFocus>Keep current</AlertDialogCancel>
            <AlertDialogAction
              onClick={() => {
                if (switchCountdownCandidate) {
                  startCountdownNow(switchCountdownCandidate);
                }
                setSwitchCountdownCandidate(null);
              }}
              data-testid="confirm-switch-countdown"
            >
              Switch countdown
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>

      {/* Day Complete Celebration & Share Card Dialog */}
      <DayCompleteDialog
        open={dayCompleteOpen}
        onOpenChange={setDayCompleteOpen}
        summary={daySummary}
        goalNames={goals.filter((g) => !g.is_archived).map((g) => g.title)}
        returnFocusToRef={summaryButtonRef}
      />
    </div>
  );
}
