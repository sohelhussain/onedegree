import { describe, it } from "node:test";
import assert from "node:assert/strict";
import {
  clearCountdownStorage,
  formatCountdownClock,
  getCountdownAlarmedKey,
  getCountdownStorageKey,
  hasAlarmedForEnd,
  loadCountdown,
  markAlarmedForEnd,
  MAX_COUNTDOWN_FUTURE_MS,
  saveCountdown,
  SOUND_STORAGE_KEY,
  type StorageLike,
} from "./sound-and-timer.ts";

class MemoryStorage implements StorageLike {
  private map = new Map<string, string>();

  get length(): number {
    return this.map.size;
  }

  key(index: number): string | null {
    return Array.from(this.map.keys())[index] ?? null;
  }

  getItem(key: string): string | null {
    return this.map.get(key) ?? null;
  }

  setItem(key: string, value: string): void {
    this.map.set(key, value);
  }

  removeItem(key: string): void {
    this.map.delete(key);
  }
}

describe("countdown storage validation and user keying", () => {
  const now = 1_700_000_000_000;

  it("stores only actionId, endTimeMs, and durationMinutes keyed by user id", () => {
    const storage = new MemoryStorage();
    const end = now + 20 * 60_000;

    saveCountdown(
      "user-1",
      { actionId: "act-1", endTimeMs: end, durationMinutes: 20 },
      now,
      storage
    );

    const raw = storage.getItem(getCountdownStorageKey("user-1"));
    assert.ok(raw);
    const parsed = JSON.parse(raw) as Record<string, unknown>;
    assert.deepEqual(Object.keys(parsed).sort(), [
      "actionId",
      "durationMinutes",
      "endTimeMs",
    ]);
    assert.equal(loadCountdown("user-2", now, storage), null);
    assert.deepEqual(loadCountdown("user-1", now, storage), {
      actionId: "act-1",
      endTimeMs: end,
      durationMinutes: 20,
    });
  });

  it("rejects and removes expired or >24h endTimeMs", () => {
    const storage = new MemoryStorage();
    const key = getCountdownStorageKey("user-1");

    storage.setItem(
      key,
      JSON.stringify({ actionId: "act-1", endTimeMs: now - 1000, durationMinutes: 10 })
    );
    assert.equal(loadCountdown("user-1", now, storage), null);
    assert.equal(storage.getItem(key), null);

    storage.setItem(
      key,
      JSON.stringify({
        actionId: "act-1",
        endTimeMs: now + MAX_COUNTDOWN_FUTURE_MS + 1000,
        durationMinutes: 10,
      })
    );
    assert.equal(loadCountdown("user-1", now, storage), null);
    assert.equal(storage.getItem(key), null);
  });

  it("rejects and removes out-of-range durationMinutes or malformed JSON", () => {
    const storage = new MemoryStorage();
    const key = getCountdownStorageKey("user-1");

    for (const badDuration of [0, -5, 601]) {
      storage.setItem(
        key,
        JSON.stringify({
          actionId: "act-1",
          endTimeMs: now + 10 * 60_000,
          durationMinutes: badDuration,
        })
      );
      assert.equal(loadCountdown("user-1", now, storage), null);
      assert.equal(storage.getItem(key), null);
    }

    storage.setItem(key, "{not-valid-json");
    assert.equal(loadCountdown("user-1", now, storage), null);
    assert.equal(storage.getItem(key), null);
  });

  it("clears all countdown and alarm keys on logout without removing sound preference", () => {
    const storage = new MemoryStorage();
    const end = now + 15 * 60_000;

    storage.setItem(SOUND_STORAGE_KEY, "true");
    saveCountdown(
      "user-1",
      { actionId: "act-1", endTimeMs: end, durationMinutes: 15 },
      now,
      storage
    );
    markAlarmedForEnd("user-1", end, storage);
    assert.equal(hasAlarmedForEnd("user-1", end, storage), true);

    clearCountdownStorage("user-1", storage);

    assert.equal(storage.getItem(getCountdownStorageKey("user-1")), null);
    assert.equal(storage.getItem(getCountdownAlarmedKey("user-1")), null);
    assert.equal(storage.getItem(SOUND_STORAGE_KEY), "true");
  });

  it("formats remaining ms as live MM:SS / H:MM:SS second-by-second clock", () => {
    assert.equal(formatCountdownClock(0), "00:00");
    assert.equal(formatCountdownClock(59_000), "00:59");
    assert.equal(formatCountdownClock(60_000), "01:00");
    assert.equal(formatCountdownClock(3_599_000), "59:59");
    assert.equal(formatCountdownClock(5_999_000), "1:39:59");
    assert.equal(formatCountdownClock(-1), "00:00");
    assert.equal(formatCountdownClock(-2500), "00:00");
    assert.equal(formatCountdownClock(Number.NaN), "00:00");
    assert.equal(formatCountdownClock(Number.POSITIVE_INFINITY), "00:00");
    assert.equal(formatCountdownClock(Number.NEGATIVE_INFINITY), "00:00");
    assert.equal(formatCountdownClock(900_000), "15:00");
    assert.equal(formatCountdownClock(895_000), "14:55");
    assert.equal(formatCountdownClock(595_000), "09:55");
    assert.equal(formatCountdownClock(59_100), "01:00");
    assert.equal(formatCountdownClock(5_000), "00:05");
    assert.equal(formatCountdownClock(3_665_000), "1:01:05");
  });
});
