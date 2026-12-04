export const SOUND_STORAGE_KEY = "onedegree_sound_enabled";
export const COUNTDOWN_STORAGE_KEY = "onedegree_active_countdown";
export const COUNTDOWN_ALARMED_KEY = "onedegree_alarmed_end_ms";

export interface StoredCountdown {
  actionId: string;
  actionTitle: string;
  endTimeMs: number;
  durationMinutes: number;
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

export function loadCountdown(): StoredCountdown | null {
  if (typeof window === "undefined") return null;
  try {
    const raw = window.localStorage.getItem(COUNTDOWN_STORAGE_KEY);
    if (!raw) return null;
    const parsed = JSON.parse(raw) as StoredCountdown;
    if (
      typeof parsed?.actionId === "string" &&
      typeof parsed?.actionTitle === "string" &&
      typeof parsed?.endTimeMs === "number" &&
      typeof parsed?.durationMinutes === "number"
    ) {
      return parsed;
    }
    return null;
  } catch {
    return null;
  }
}

export function saveCountdown(data: StoredCountdown | null): void {
  if (typeof window === "undefined") return;
  try {
    if (!data) {
      window.localStorage.removeItem(COUNTDOWN_STORAGE_KEY);
    } else {
      window.localStorage.setItem(COUNTDOWN_STORAGE_KEY, JSON.stringify(data));
    }
  } catch {
    // ignore storage errors
  }
}

export function hasAlarmedForEnd(endTimeMs: number): boolean {
  if (typeof window === "undefined") return false;
  try {
    return window.localStorage.getItem(COUNTDOWN_ALARMED_KEY) === String(endTimeMs);
  } catch {
    return false;
  }
}

export function markAlarmedForEnd(endTimeMs: number): void {
  if (typeof window === "undefined") return;
  try {
    window.localStorage.setItem(COUNTDOWN_ALARMED_KEY, String(endTimeMs));
  } catch {
    // ignore storage errors
  }
}

export function playTearSound(): void {
  if (!isSoundEnabled() || typeof window === "undefined") return;
  try {
    const audio = new window.Audio("/sounds/tear.mp3");
    const p = audio.play();
    if (p && typeof p.catch === "function") {
      p.catch(() => {});
    }
  } catch {
    // Missing sound file or autoplay blocked: ignore cleanly
  }
}

let activeAlarmAudio: HTMLAudioElement | null = null;
let alarmStopTimer: number | null = null;

export function stopAlarmSound(): void {
  if (alarmStopTimer !== null && typeof window !== "undefined") {
    window.clearTimeout(alarmStopTimer);
    alarmStopTimer = null;
  }
  if (activeAlarmAudio) {
    try {
      activeAlarmAudio.pause();
      activeAlarmAudio.currentTime = 0;
    } catch {
      // ignore
    }
    activeAlarmAudio = null;
  }
}

export function playAlarmSound(): void {
  stopAlarmSound();
  if (!isSoundEnabled() || typeof window === "undefined") return;

  try {
    const audio = new window.Audio("/sounds/alarm.mp3");
    audio.loop = true;
    activeAlarmAudio = audio;
    const p = audio.play();
    if (p && typeof p.catch === "function") {
      p.catch(() => {});
    }
    alarmStopTimer = window.setTimeout(() => {
      stopAlarmSound();
    }, 30_000);
  } catch {
    // Missing sound file or autoplay blocked: ignore cleanly
  }
}
