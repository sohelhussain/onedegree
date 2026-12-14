export const SOUND_STORAGE_KEY = "onedegree_sound_enabled";
export const COUNTDOWN_STORAGE_PREFIX = "onedegree_active_countdown:";
export const COUNTDOWN_ALARMED_PREFIX = "onedegree_alarmed_end_ms:";
export const LEGACY_COUNTDOWN_STORAGE_KEY = "onedegree_active_countdown";
export const LEGACY_COUNTDOWN_ALARMED_KEY = "onedegree_alarmed_end_ms";

export const MAX_COUNTDOWN_FUTURE_MS = 24 * 60 * 60 * 1000;
export const MIN_COUNTDOWN_DURATION_MINUTES = 1;
export const MAX_COUNTDOWN_DURATION_MINUTES = 600;

export interface StoredCountdown {
  actionId: string;
  endTimeMs: number;
  durationMinutes: number;
}

export interface StorageLike {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
  removeItem(key: string): void;
  key?(index: number): string | null;
  length?: number;
}

function getDefaultStorage(): StorageLike | undefined {
  if (typeof window === "undefined") return undefined;
  try {
    return window.localStorage;
  } catch {
    return undefined;
  }
}

export function getCountdownStorageKey(userId: string): string {
  return `${COUNTDOWN_STORAGE_PREFIX}${userId}`;
}

export function getCountdownAlarmedKey(userId: string): string {
  return `${COUNTDOWN_ALARMED_PREFIX}${userId}`;
}

export function isValidCountdownData(
  candidate: unknown,
  nowMs: number = Date.now()
): candidate is StoredCountdown {
  if (!candidate || typeof candidate !== "object") return false;
  const obj = candidate as Record<string, unknown>;
  const actionId = typeof obj.actionId === "string" ? obj.actionId.trim() : "";
  const endTimeMs = obj.endTimeMs;
  const durationMinutes = obj.durationMinutes;

  if (actionId.length === 0 || actionId.length > 128) return false;
  if (
    typeof durationMinutes !== "number" ||
    !Number.isFinite(durationMinutes) ||
    durationMinutes < MIN_COUNTDOWN_DURATION_MINUTES ||
    durationMinutes > MAX_COUNTDOWN_DURATION_MINUTES
  ) {
    return false;
  }
  if (
    typeof endTimeMs !== "number" ||
    !Number.isFinite(endTimeMs) ||
    endTimeMs <= nowMs ||
    endTimeMs > nowMs + MAX_COUNTDOWN_FUTURE_MS
  ) {
    return false;
  }
  return true;
}

export function isSoundEnabled(): boolean {
  if (typeof window === "undefined") return true;
  try {
    return window.localStorage.getItem(SOUND_STORAGE_KEY) !== "false";
  } catch {
    return true;
  }
}

export function setSoundEnabled(enabled: boolean): void {
  if (typeof window === "undefined") return;
  try {
    window.localStorage.setItem(SOUND_STORAGE_KEY, enabled ? "true" : "false");
  } catch {
    // ignore storage errors
  }
}

export function loadCountdown(
  userId: string | null | undefined,
  nowMs: number = Date.now(),
  storage: StorageLike | undefined = getDefaultStorage()
): StoredCountdown | null {
  if (!userId || !storage) return null;
  const key = getCountdownStorageKey(userId);
  try {
    const raw = storage.getItem(key);
    if (!raw) return null;
    const parsed: unknown = JSON.parse(raw);
    if (!isValidCountdownData(parsed, nowMs)) {
      storage.removeItem(key);
      return null;
    }
    return {
      actionId: parsed.actionId,
      endTimeMs: parsed.endTimeMs,
      durationMinutes: parsed.durationMinutes,
    };
  } catch {
    try {
      storage.removeItem(key);
    } catch {
      // ignore storage errors
    }
    return null;
  }
}

export function formatCountdownClock(remainingMs: number): string {
  if (!Number.isFinite(remainingMs) || remainingMs <= 0) {
    return "00:00";
  }
  const totalSeconds = Math.max(0, Math.ceil(remainingMs / 1000));
  const hours = Math.floor(totalSeconds / 3600);
  const mins = Math.floor((totalSeconds % 3600) / 60);
  const secs = totalSeconds % 60;
  const mm = String(mins).padStart(2, "0");
  const ss = String(secs).padStart(2, "0");
  return hours > 0 ? `${hours}:${mm}:${ss}` : `${mm}:${ss}`;
}

export function saveCountdown(
  userId: string | null | undefined,
  data: StoredCountdown | null,
  nowMs: number = Date.now(),
  storage: StorageLike | undefined = getDefaultStorage()
): void {
  if (!userId || !storage) return;
  const key = getCountdownStorageKey(userId);
  try {
    if (!data) {
      storage.removeItem(key);
      return;
    }
    const payload: StoredCountdown = {
      actionId: data.actionId,
      endTimeMs: data.endTimeMs,
      durationMinutes: data.durationMinutes,
    };
    if (!isValidCountdownData(payload, nowMs)) {
      storage.removeItem(key);
      return;
    }
    storage.setItem(key, JSON.stringify(payload));
  } catch {
    // ignore storage errors
  }
}

export function hasAlarmedForEnd(
  userId: string | null | undefined,
  endTimeMs: number,
  storage: StorageLike | undefined = getDefaultStorage()
): boolean {
  if (!userId || !storage) return false;
  try {
    return storage.getItem(getCountdownAlarmedKey(userId)) === String(endTimeMs);
  } catch {
    return false;
  }
}

export function markAlarmedForEnd(
  userId: string | null | undefined,
  endTimeMs: number,
  storage: StorageLike | undefined = getDefaultStorage()
): void {
  if (!userId || !storage) return;
  try {
    storage.setItem(getCountdownAlarmedKey(userId), String(endTimeMs));
  } catch {
    // ignore storage errors
  }
}

export function clearCountdownStorage(
  userId?: string | null,
  storage: StorageLike | undefined = getDefaultStorage()
): void {
  stopAlarmSound();
  if (!storage) return;
  try {
    storage.removeItem(LEGACY_COUNTDOWN_STORAGE_KEY);
    storage.removeItem(LEGACY_COUNTDOWN_ALARMED_KEY);
    if (userId) {
      storage.removeItem(getCountdownStorageKey(userId));
      storage.removeItem(getCountdownAlarmedKey(userId));
    }
    if (typeof storage.key === "function" && typeof storage.length === "number") {
      const toDelete: string[] = [];
      for (let i = 0; i < storage.length; i++) {
        const k = storage.key(i);
        if (
          k &&
          (k.startsWith(COUNTDOWN_STORAGE_PREFIX) ||
            k.startsWith(COUNTDOWN_ALARMED_PREFIX))
        ) {
          toDelete.push(k);
        }
      }
      for (const k of toDelete) {
        storage.removeItem(k);
      }
    }
  } catch {
    // ignore storage errors
  }
}

let tearAudio: HTMLAudioElement | null = null;
let alarmAudio: HTMLAudioElement | null = null;
let soundsUnlocked = false;
let alarmStopTimer: number | null = null;

function createSharedAudio(src: string, loop = false): HTMLAudioElement | null {
  if (typeof window === "undefined" || typeof window.Audio !== "function") {
    return null;
  }
  try {
    const audio = new window.Audio(src);
    audio.preload = "auto";
    audio.loop = loop;
    if (typeof audio.load === "function") {
      audio.load();
    }
    return audio;
  } catch {
    return null;
  }
}

export function initSharedAudio(): {
  tear: HTMLAudioElement | null;
  alarm: HTMLAudioElement | null;
} {
  if (typeof window === "undefined") {
    return { tear: null, alarm: null };
  }
  if (!tearAudio) {
    tearAudio = createSharedAudio("/sounds/tear.mp3", false);
  }
  if (!alarmAudio) {
    alarmAudio = createSharedAudio("/sounds/alarm.mp3", true);
  }
  return { tear: tearAudio, alarm: alarmAudio };
}

function unlockElementInGesture(audio: HTMLAudioElement | null): Promise<boolean> {
  if (!audio) return Promise.resolve(false);
  try {
    audio.muted = true;
    const p = audio.play();
    if (p && typeof p.then === "function") {
      return p.then(
        () => {
          // Only pause/reset if an active unmuted sound hasn't already taken over
          if (audio.muted) {
            try {
              audio.pause();
              audio.currentTime = 0;
            } catch {
              // ignore
            }
            audio.muted = false;
          }
          return true;
        },
        () => {
          if (audio.muted) {
            audio.muted = false;
          }
          return false;
        }
      );
    }
    try {
      audio.pause();
      audio.currentTime = 0;
    } catch {
      // ignore
    }
    audio.muted = false;
    return Promise.resolve(true);
  } catch {
    audio.muted = false;
    return Promise.resolve(false);
  }
}

export async function unlockSharedAudio(force = false): Promise<boolean> {
  if (typeof window === "undefined") return false;
  if (soundsUnlocked && !force) return true;
  const { tear, alarm } = initSharedAudio();
  const [tearOk, alarmOk] = await Promise.all([
    unlockElementInGesture(tear),
    unlockElementInGesture(alarm),
  ]);
  if (tearOk && alarmOk) {
    soundsUnlocked = true;
  }
  return tearOk || alarmOk;
}

export function playTearSound(): void {
  if (!isSoundEnabled() || typeof window === "undefined") return;
  const { tear } = initSharedAudio();
  if (!tear) return;
  try {
    tear.muted = false;
    tear.currentTime = 0;
    const p = tear.play();
    if (p && typeof p.catch === "function") {
      p.catch(() => {});
    }
  } catch {
    // Missing sound file or autoplay blocked: ignore cleanly
  }
}

export function stopAlarmSound(): void {
  if (alarmStopTimer !== null && typeof window !== "undefined") {
    window.clearTimeout(alarmStopTimer);
    alarmStopTimer = null;
  }
  if (alarmAudio) {
    try {
      alarmAudio.pause();
      alarmAudio.currentTime = 0;
    } catch {
      // ignore
    }
  }
}

export async function playAlarmSound(): Promise<boolean> {
  stopAlarmSound();
  if (!isSoundEnabled() || typeof window === "undefined") return true;

  const { alarm } = initSharedAudio();
  if (!alarm) return false;

  try {
    alarm.muted = false;
    alarm.loop = true;
    alarm.currentTime = 0;
    const p = alarm.play();
    let ok = true;
    if (p && typeof p.then === "function") {
      ok = await p.then(
        () => true,
        () => false
      );
    }
    if (!ok) {
      return false;
    }
    alarmStopTimer = window.setTimeout(() => {
      stopAlarmSound();
    }, 30_000);
    return true;
  } catch {
    return false;
  }
}
