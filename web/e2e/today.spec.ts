import { expect, Page, test } from "@playwright/test";
import { execFileSync } from "node:child_process";
import crypto from "node:crypto";
import fs from "node:fs";
import { openAvatarSheet } from "./toast-helpers";

const OUTBOX_PATH =
  process.env.MAIL_OUTBOX_PATH || "/tmp/onedegree-mail-outbox.jsonl";
const API_BASE = process.env.NEXT_PUBLIC_API_URL || "http://localhost:8080/v1";

interface OutboxEntry {
  to: string;
  type: string;
  url: string;
}

function makeSyntheticEmail(): string {
  const rand = crypto.randomBytes(5).toString("hex");
  return `e2e-today-${rand}@example.test`;
}

function outboxLineCount(): number {
  if (!fs.existsSync(OUTBOX_PATH)) return 0;
  return fs
    .readFileSync(OUTBOX_PATH, "utf8")
    .split("\n")
    .filter((l) => l.trim().length > 0).length;
}

async function waitForVerificationUrl(
  email: string,
  afterIndex: number
): Promise<string> {
  const deadline = Date.now() + 12_000;
  while (Date.now() < deadline) {
    if (fs.existsSync(OUTBOX_PATH)) {
      const lines = fs
        .readFileSync(OUTBOX_PATH, "utf8")
        .split("\n")
        .map((l) => l.trim())
        .filter(Boolean);
      for (let i = lines.length - 1; i >= afterIndex; i--) {
        try {
          const parsed = JSON.parse(lines[i]) as OutboxEntry;
          if (
            parsed.to.toLowerCase() === email.toLowerCase() &&
            parsed.type === "verification"
          ) {
            return parsed.url;
          }
        } catch {
          // ignore
        }
      }
    }
    await new Promise((r) => setTimeout(r, 200));
  }
  throw new Error(`Timed out waiting for verification email for ${email}`);
}

function runLocalSql(sql: string) {
  execFileSync(
    "docker",
    [
      "exec",
      "onedegree-postgres",
      "psql",
      "-U",
      "postgres",
      "-d",
      "onedegree",
      "-c",
      sql,
    ],
    { stdio: "pipe" }
  );
}

interface AudioPlayRecord {
  instanceId: number;
  src: string;
  paused: boolean;
  muted: boolean;
  currentTime: number;
}

interface AudioInstanceRecord {
  id: number;
  src: string;
  preload: string;
  playCalls: { muted: boolean; currentTime: number }[];
}

async function installAudioStub(
  page: Page,
  options?: { rejectUnmutedAlarm?: boolean }
) {
  const rejectUnmutedAlarm = Boolean(options?.rejectUnmutedAlarm);
  await page.addInitScript((rejectAlarm: boolean) => {
    const plays: AudioPlayRecord[] = [];
    const instances: AudioInstanceRecord[] = [];
    let nextId = 1;

    (window as unknown as { __audioPlays: typeof plays }).__audioPlays = plays;
    (
      window as unknown as { __audioInstances: typeof instances }
    ).__audioInstances = instances;

    class MockAudio {
      src: string;
      loop = false;
      muted = false;
      preload = "";
      currentTime = 0;
      private inst: AudioInstanceRecord;

      constructor(src: string) {
        this.src = src;
        this.inst = { id: nextId++, src, preload: "", playCalls: [] };
        instances.push(this.inst);
      }

      load() {
        this.inst.preload = this.preload;
      }

      addEventListener() {}

      play() {
        this.inst.preload = this.preload;
        const call = { muted: this.muted, currentTime: this.currentTime };
        this.inst.playCalls.push(call);
        plays.push({
          instanceId: this.inst.id,
          src: this.src,
          paused: false,
          muted: this.muted,
          currentTime: this.currentTime,
        });
        if (rejectAlarm && this.src.includes("alarm") && !this.muted) {
          return Promise.reject(new DOMException("NotAllowedError", "NotAllowedError"));
        }
        return Promise.resolve();
      }

      pause() {
        const last = plays.findLast((p) => p.instanceId === this.inst.id);
        if (last) last.paused = true;
      }
    }

    (window as unknown as { Audio: typeof MockAudio }).Audio = MockAudio;
  }, rejectUnmutedAlarm);
}

async function signUpAndLandOnToday(page: Page, email: string, password: string) {
  const idx = outboxLineCount();
  await page.goto("/register", { waitUntil: "networkidle" });
  await page.locator("#reg-name").fill("Pilot Tester");
  await page.locator("#reg-email").fill(email);
  await page.locator("#reg-password").fill(password);
  await page.getByRole("button", { name: "Create account" }).click();
  await page.waitForURL(/\/check-email/);

  const verifyUrl = await waitForVerificationUrl(email, idx);
  await page.goto(verifyUrl, { waitUntil: "networkidle" });
  await page.locator("#verify-password").fill(password);
  await page.getByRole("button", { name: "Verify email" }).click();
  await page.waitForURL(/\/today/);
}

test.describe("Today screen v2 e2e", () => {
  const createdEmails: string[] = [];

  test.afterAll(() => {
    for (const email of createdEmails) {
      try {
        const safe = email.replace(/'/g, "''");
        runLocalSql(`DELETE FROM users WHERE email = '${safe}';`);
      } catch {
        // ignore cleanup failure if user was never inserted
      }
    }
  });

  test("full flow on 390x844 phone and 1280x800 desktop (pointer drag, keyboard, undo, double-confirm, offline, countdown, delete dialog, carry-over, loop, footer, avatar sheet, XSS)", async ({
    page,
  }) => {
    const email = makeSyntheticEmail();
    const password = `QaPass!${crypto.randomBytes(6).toString("hex")}9`;
    createdEmails.push(email);

    const consoleErrors: string[] = [];
    const googlePhotoRequests: string[] = [];
    const dialogAlerts: string[] = [];

    page.on("console", (msg) => {
      if (msg.type() === "error") {
        consoleErrors.push(msg.text());
      }
    });
    page.on("dialog", (dialog) => {
      dialogAlerts.push(dialog.message());
      void dialog.dismiss();
    });
    page.on("request", (req) => {
      const url = req.url();
      if (url.includes("googleusercontent.com")) {
        googlePhotoRequests.push(url);
      }
    });

    await installAudioStub(page);
    await page.setViewportSize({ width: 390, height: 844 });

    await signUpAndLandOnToday(page, email, password);
    // Reset console errors from unauthenticated /auth/refresh probe during signup/verify
    consoleErrors.length = 0;

    // Seed a carried-over non-loop todo from 2 days ago directly for this user
    const safeEmail = email.replace(/'/g, "''");
    runLocalSql(`
      INSERT INTO todos (user_id, title, target_date, coin_reward, is_loop, duration_minutes)
      SELECT id, 'Old unpaid task', CURRENT_DATE - INTERVAL '2 days', 5, FALSE, 15
      FROM users WHERE email = '${safeEmail}';
    `);

    // 1. Footer has exactly 3 tabs: Today, Progress, Pro
    const navLinks = page.getByTestId("bottom-nav").locator("a");
    await expect(navLinks).toHaveCount(3);
    await expect(navLinks.nth(0)).toHaveText(/Today/);
    await expect(navLinks.nth(1)).toHaveText(/Progress/);
    await expect(navLinks.nth(2)).toHaveText(/Pro/);

    // /goals and /rewards redirect to /today; /pro renders placeholder
    await page.goto("/goals");
    await expect(page).toHaveURL(/\/today/);
    await page.goto("/rewards");
    await expect(page).toHaveURL(/\/today/);
    await page.goto("/pro");
    await expect(page.getByText(/Coming soon/i)).toBeVisible();
    await page.goto("/today", { waitUntil: "networkidle" });

    // 2. Carried todo displays "from <date>"
    await expect(page.getByText("Old unpaid task")).toBeVisible();
    await expect(page.locator('[data-testid^="todo-origin-"]').first()).toContainText(/from /);

    // 3. Create goal with XSS payload + 2 actions via GoalSheet
    await page.getByTestId("add-goal-chip-button").click();
    await expect(page.getByTestId("goal-sheet")).toBeVisible();
    await page
      .getByTestId("goal-sheet-title-input")
      .fill(`<img src=x onerror=alert(1)> Flight`);
    await page.getByTestId("goal-sheet-action-title-0").fill("Pointer habit");
    await page.getByTestId("goal-sheet-action-minutes-0").fill("20");
    await page.getByRole("button", { name: "Add action" }).click();
    await page.getByTestId("goal-sheet-action-title-1").fill("Keyboard habit");
    await page.getByTestId("goal-sheet-action-minutes-1").fill("30");
    await page.getByTestId("goal-sheet-submit").click();

    await expect(page.getByTestId("goal-sheet")).toHaveCount(0);
    await expect(page.getByText(`<img src=x onerror=alert(1)> Flight`)).toBeVisible();
    expect(dialogAlerts).toEqual([]);

    await expect(page.getByText("Pointer habit")).toBeVisible();
    await expect(page.getByText("Keyboard habit")).toBeVisible();

    // 4. Pointer drag tear on "Pointer habit"
    const pointerStub = page.getByRole("button", { name: /^Pointer habit:/ });
    const box = await pointerStub.boundingBox();
    expect(box).not.toBeNull();
    if (box) {
      await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
      await page.mouse.down();
      await page.mouse.move(box.x + box.width + 60, box.y + box.height + 90, {
        steps: 12,
      });
      await page.waitForTimeout(200);
      await page.mouse.up();
    }
    await expect(page.getByText("Pointer habit")).toHaveCount(0);
    await expect(page.getByTestId("topbar-coin-balance")).toHaveText("10");

    // 5. Done today (1) and Undo restores habit & reverses coins
    await page.getByTestId("done-today-toggle").click();
    await expect(page.getByText("Done today (1)")).toBeVisible();
    await page.getByRole("button", { name: /Undo/i }).first().click();
    await expect(
      page.locator('[data-testid^="habit-row-"]', { hasText: "Pointer habit" })
    ).toBeVisible();
    await expect(page.getByTestId("topbar-coin-balance")).toHaveText("0");
    await page.getByTestId("done-today-toggle").click();

    // 6. Rapid double confirm via keyboard sends ONE request
    let tickRequests = 0;
    const tickListener = (req: { url: () => string; method: () => string }) => {
      if (req.url().includes("/tick") && req.method() === "PUT") {
        tickRequests++;
      }
    };
    page.on("request", tickListener);
    const kbStub = page.getByRole("button", { name: /^Keyboard habit:/ });
    await kbStub.focus();
    await page.keyboard.press("Enter");
    await page.keyboard.press("Enter");
    await expect(
      page.locator('[data-testid^="habit-row-"]', { hasText: "Keyboard habit" })
    ).toHaveCount(0);
    expect(tickRequests).toBe(1);
    page.off("request", tickListener);
    await expect(page.getByTestId("topbar-coin-balance")).toHaveText("15");

    // 7. Offline failure returns the row & shows error
    await page.route("**/v1/actions/*/tick", (route) => route.abort());
    const offlineStub = page.getByRole("button", { name: /^Pointer habit:/ });
    await offlineStub.focus();
    await page.keyboard.press("Enter");
    await expect(page.getByText(/Could not complete action/i)).toBeVisible();
    await expect(
      page.locator('[data-testid^="habit-row-"]', { hasText: "Pointer habit" })
    ).toBeVisible();
    await page.unroute("**/v1/actions/*/tick");
    // Reset console errors from intentional offline abort test
    consoleErrors.length = 0;

    // 8. Tear carried todo -> earns +5 coins (balance 20)
    const carriedStub = page.getByRole("button", { name: /^Old unpaid task:/ });
    await carriedStub.focus();
    await page.keyboard.press("Enter");
    await expect(
      page.locator('[data-testid^="todo-row-"]', { hasText: "Old unpaid task" })
    ).toHaveCount(0);
    await expect(page.getByTestId("topbar-coin-balance")).toHaveText("20");

    // Verify tear audio stub recorded unmuted plays on single shared element before reload
    const tearAudioState = await page.evaluate(() => {
      const plays =
        (window as unknown as { __audioPlays?: { src: string; muted: boolean }[] })
          .__audioPlays ?? [];
      const instances =
        (window as unknown as { __audioInstances?: { src: string }[] })
          .__audioInstances ?? [];
      return {
        unmutedTearPlays: plays.filter((p) => p.src.includes("tear") && !p.muted).length,
        tearInstanceCount: instances.filter((i) => i.src.includes("tear")).length,
      };
    });
    expect(tearAudioState.tearInstanceCount).toBe(1);
    expect(tearAudioState.unmutedTearPlays).toBeGreaterThanOrEqual(2);

    // 9. Add looped todo and verify it appears on Tomorrow tab
    await page.getByTestId("open-add-todo-button").click();
    await page.getByTestId("new-todo-title").fill("Daily briefing");
    await page.getByTestId("new-todo-loop-toggle").click();
    await page.getByTestId("submit-todo-button").click();
    await expect(page.getByText("Daily briefing")).toBeVisible();

    await page.getByTestId("todos-tab-tomorrow").click();
    await expect(page.getByText("Daily briefing")).toBeVisible();
    await page.getByTestId("todos-tab-today").click();

    // 10. Delete AlertDialog (Cancel keeps, Delete removes + network DELETE once, no error toast)
    await page.getByRole("button", { name: /Delete Daily briefing/i }).click();
    await expect(page.getByTestId("delete-confirm-dialog")).toBeVisible();
    await expect(page.getByTestId("delete-confirm-cancel")).toBeFocused();
    await page.getByTestId("delete-confirm-cancel").click();
    await expect(page.getByText("Daily briefing")).toBeVisible();

    let todoDeleteCount = 0;
    const deleteListener = (req: { url: () => string; method: () => string }) => {
      if (req.url().includes("/v1/todos/") && req.method() === "DELETE") {
        todoDeleteCount++;
      }
    };
    page.on("request", deleteListener);
    await page.getByRole("button", { name: /Delete Daily briefing/i }).click();
    await page.getByTestId("delete-confirm-submit").click();
    await expect(page.getByText("Daily briefing")).toHaveCount(0);
    expect(todoDeleteCount).toBe(1);
    await expect(page.getByText(/Could not delete item/i)).toHaveCount(0);
    page.off("request", deleteListener);

    // 10b. Verify action archive & goal archive via Delete AlertDialog (and add a fresh habit for countdown)
    await page.getByTestId("add-goal-chip-button").click();
    await page.getByTestId("goal-sheet-title-input").fill("Temp Goal");
    await page.getByTestId("goal-sheet-action-title-0").fill("Temp Action");
    await page.getByTestId("goal-sheet-submit").click();
    await expect(page.getByText("Temp Action")).toBeVisible();

    await page.getByTestId("goal-menu-trigger-" + (await page.locator('[data-testid^="goal-chip-"]').last().getAttribute("data-testid"))!.replace("goal-chip-", "")).click();
    await page.locator('[data-testid^="goal-delete-"]').last().click();
    await expect(page.getByTestId("delete-confirm-dialog")).toBeVisible();
    await page.getByTestId("delete-confirm-submit").click();
    await expect(page.getByText("Temp Action")).toHaveCount(0);

    // 11. Desktop 1280x800 layout + Avatar Sheet + Sound switch
    await page.setViewportSize({ width: 1280, height: 800 });
    await openAvatarSheet(page);
    await expect(page.getByTestId("avatar-sheet")).toBeVisible();
    await expect(page.getByTestId("sheet-user-name")).toHaveText("Pilot Tester");
    await expect(page.getByTestId("sheet-user-email")).toHaveText(email);
    await expect(page.getByTestId("sheet-plan-badge")).toHaveText("Free");
    await page.getByTestId("sheet-sound-switch").click();
    await page.getByTestId("sheet-sound-switch").click();
    await page.keyboard.press("Escape");
    await expect(page.getByTestId("avatar-sheet")).toHaveCount(0);

    // 12. Countdown with page.clock: compact button inside TearButton row with >=44px target,
    // stored keyed by user without title, reload keeps remaining time,
    // expiry reuses single shared alarm element without constructing a new one
    await page.clock.install();
    const firstCountdownBtn = page.getByRole("button", { name: /Start countdown/i }).first();
    const countdownBox = await firstCountdownBtn.boundingBox();
    expect(countdownBox?.height ?? 0).toBeGreaterThanOrEqual(44);
    expect(countdownBox?.width ?? 0).toBeGreaterThanOrEqual(44);
    await firstCountdownBtn.click();
    await expect(page.getByText(/^(?:20:00|19:\d{2})$/)).toBeVisible();

    const storedState = await page.evaluate(() => {
      const keys = Object.keys(window.localStorage).filter((k) =>
        k.startsWith("onedegree_active_countdown:")
      );
      const val = keys.length === 1 ? JSON.parse(window.localStorage.getItem(keys[0]) ?? "{}") : null;
      return { keys, valKeys: val ? Object.keys(val).sort() : [] };
    });
    expect(storedState.keys).toHaveLength(1);
    expect(storedState.valKeys).toEqual(["actionId", "durationMinutes", "endTimeMs"]);

    await page.reload({ waitUntil: "networkidle" });
    await expect(
      page.locator('[data-testid^="countdown-btn-"]').first()
    ).toContainText(/^\d{2}:\d{2}$/);
    await page.clock.fastForward("21:00");
    await expect(
      page.locator('[data-testid^="countdown-btn-"]').first()
    ).toHaveText(/Time is up/);
    await expect(page.getByText("Time is up: Pointer habit")).toBeVisible();

    const alarmAudioCheck = await page.evaluate(() => {
      const instances =
        (
          window as unknown as {
            __audioInstances?: {
              id: number;
              src: string;
              preload: string;
              playCalls: { muted: boolean; currentTime: number }[];
            }[];
          }
        ).__audioInstances ?? [];
      const alarmInstances = instances.filter((i) => i.src.includes("alarm"));
      const plays =
        (
          window as unknown as {
            __audioPlays?: { instanceId: number; src: string; muted: boolean }[];
          }
        ).__audioPlays ?? [];
      const unmutedAlarmPlays = plays.filter(
        (p) => p.src.includes("alarm") && !p.muted
      );
      return {
        alarmInstanceCount: alarmInstances.length,
        preload: alarmInstances[0]?.preload ?? "",
        sharedId: alarmInstances[0]?.id ?? -1,
        unmutedAlarmPlayInstanceIds: unmutedAlarmPlays.map((p) => p.instanceId),
      };
    });
    expect(alarmAudioCheck.alarmInstanceCount).toBe(1);
    expect(alarmAudioCheck.preload).toBe("auto");
    expect(alarmAudioCheck.unmutedAlarmPlayInstanceIds).toEqual([
      alarmAudioCheck.sharedId,
    ]);

    // 13. Dismiss active 30s alarm toast (frozen under page.clock), then logout clears countdown keys
    await page
      .locator("[data-sonner-toast]")
      .getByRole("button", { name: "Stop alarm" })
      .click();
    await openAvatarSheet(page);
    await page.getByTestId("sheet-signout-button").click();
    await page.waitForURL(/\/login/);
    const leftoverCountdownKeys = await page.evaluate(() =>
      Object.keys(window.localStorage).filter(
        (k) =>
          k.startsWith("onedegree_active_countdown") ||
          k.startsWith("onedegree_alarmed_end_ms")
      )
    );
    expect(leftoverCountdownKeys).toEqual([]);

    expect(googlePhotoRequests).toEqual([]);
    expect(dialogAlerts).toEqual([]);
    expect(consoleErrors).toEqual([]);
  });

  test("rejected alarm play() shows Time is up banner, and reduced motion tears instantly", async ({
    page,
  }) => {
    const email = makeSyntheticEmail();
    const password = `QaPass!${crypto.randomBytes(6).toString("hex")}9`;
    createdEmails.push(email);

    await installAudioStub(page, { rejectUnmutedAlarm: true });
    await signUpAndLandOnToday(page, email, password);

    await page.getByTestId("add-goal-chip-button").click();
    await page.getByTestId("goal-sheet-title-input").fill("Blocked Audio Goal");
    await page.getByTestId("goal-sheet-action-title-0").fill("Pre-flight check");
    await page.getByTestId("goal-sheet-action-minutes-0").fill("10");
    await page.getByRole("button", { name: "Add action" }).click();
    await page.getByTestId("goal-sheet-action-title-1").fill("Removable habit");
    await page.getByTestId("goal-sheet-submit").click();
    await expect(page.getByText("Pre-flight check")).toBeVisible();

    await page.clock.install();
    await page.getByRole("button", { name: /Start countdown/i }).first().click();
    await expect(page.getByText(/^(?:10:00|09:\d{2})$/)).toBeVisible();

    await page.clock.fastForward("11:00");
    await expect(page.getByTestId("time-up-banner")).toBeVisible();
    await expect(page.getByTestId("time-up-banner")).toContainText(
      "Time is up: Pre-flight check"
    );
    await expect(
      page.locator('[data-sonner-toast]').getByRole("button", { name: "Enable sound" })
    ).toBeVisible();

    // Verify reduced motion path disables pulse animation, completes tear instantly and deletes action cleanly
    await page.emulateMedia({ reducedMotion: "reduce" });
    const expiredAnim = await page
      .locator('[data-testid^="countdown-btn-"]')
      .first()
      .evaluate((el) => getComputedStyle(el).animationName);
    expect(expiredAnim).toBe("none");
    const stub = page.getByRole("button", { name: /^Pre-flight check:/ });
    await stub.press("Space");
    await expect(
      page.locator('[data-testid^="habit-row-"]', { hasText: "Pre-flight check" })
    ).toHaveCount(0);
    await expect(page.getByTestId("topbar-coin-balance")).toHaveText("5");

    await page.getByRole("button", { name: /^Delete Removable habit$/ }).click();
    await page.getByTestId("delete-confirm-submit").click();
    await expect(page.getByText("Removable habit")).toHaveCount(0);
  });
});

test.describe("Today countdown persistence and confirmation regressions", () => {
  const RUN_ID = `${Date.now()}_${Math.floor(Math.random() * 10000)}`;
  const EMAIL = `e2e_countdown_${RUN_ID}@example.test`;
  const PASS_PLAIN = "ProgressPass123!";
  const PASS_HASH =
    "$argon2id$v=19$m=19456,t=2,p=1$0ox3Wm9o8Po4M9tRz4Xy/A$cgl7TmgQmzwFiqJda5DZx9+5YN/zRKHkzkKZmBjLfAE";

  test.beforeAll(() => {
    const safeEmail = EMAIL.replace(/'/g, "''");
    runLocalSql(`
      WITH u AS (
        INSERT INTO users (email, password_hash, full_name, timezone, role, is_premium, email_verified_at)
        VALUES ('${safeEmail}', '${PASS_HASH}', 'Countdown Pilot', 'UTC', 'user', FALSE, now())
        RETURNING id
      ),
      g1 AS (
        INSERT INTO goals (user_id, title, color_hex)
        SELECT id, 'Focus Alpha', '#10b981' FROM u
        RETURNING id, user_id
      ),
      g2 AS (
        INSERT INTO goals (user_id, title, color_hex)
        SELECT id, 'Focus Beta', '#3b82f6' FROM u
        RETURNING id, user_id
      )
      INSERT INTO daily_actions (goal_id, user_id, title, duration_minutes, coin_reward)
      SELECT g1.id, g1.user_id, 'Habit Alpha', 15, 10 FROM g1
      UNION ALL
      SELECT g2.id, g2.user_id, 'Habit Beta', 10, 5 FROM g2;
    `);
  });

  test.afterAll(() => {
    const safeEmail = EMAIL.replace(/'/g, "''");
    runLocalSql(`DELETE FROM users WHERE email = '${safeEmail}';`);
  });

  test("timer stays in pressed row, survives tabs/chips/reload/visibility, asks before stopping, and clears on delete/tear", async ({
    page,
  }) => {
    const consoleErrors: string[] = [];
    page.on("console", (msg) => {
      if (msg.type() === "error") consoleErrors.push(msg.text());
    });

    await page.clock.install({ time: new Date("2026-12-10T10:00:00Z") });
    await page.setViewportSize({ width: 390, height: 844 });

    await page.goto("/login");
    await page.getByRole("tab", { name: "Email" }).click();
    await page.locator("#login-email").fill(EMAIL);
    await page.locator("#login-password").fill(PASS_PLAIN);
    await page.locator('form button[type="submit"]').click();
    await page.waitForURL(/\/today/, { timeout: 15_000 });

    const rowAlpha = page.locator('[data-testid^="habit-row-"]', { hasText: "Habit Alpha" });
    const rowBeta = page.locator('[data-testid^="habit-row-"]', { hasText: "Habit Beta" });
    await expect(rowAlpha).toBeVisible();
    await expect(rowBeta).toBeVisible();
    consoleErrors.length = 0;

    const betaTimerBtn = rowBeta.locator('[data-testid^="countdown-btn-"]');
    const alphaTimerBtn = rowAlpha.locator('[data-testid^="countdown-btn-"]');
    const betaActionId = (await betaTimerBtn.getAttribute("data-testid"))!.replace("countdown-btn-", "");

    // 1. Rapid double tap on Start triggers one countdown in Beta only; aria-live announces minute step
    await betaTimerBtn.dblclick();
    await expect(betaTimerBtn).toContainText("10:00");
    await expect(alphaTimerBtn).not.toContainText(/\d:\d{2}/);
    await expect(alphaTimerBtn).toHaveAttribute("aria-label", "Start countdown for Habit Alpha");
    const liveRegion = page.getByTestId("countdown-live-announcement");
    await expect(liveRegion).toHaveText("10 minutes remaining for Habit Beta");

    const storedInitial = await page.evaluate(() => {
      for (let i = 0; i < localStorage.length; i++) {
        const k = localStorage.key(i);
        if (k?.startsWith("onedegree_active_countdown:")) {
          return JSON.parse(localStorage.getItem(k) || "null");
        }
      }
      return null;
    });
    expect(storedInitial?.actionId).toBe(betaActionId);
    const originalEndMs: number = storedInitial.endTimeMs;

    // 2. Ticks live each second (09:59 -> 09:58 -> 09:57) while aria-live stays quiet until minute boundary (09:00)
    await page.clock.runFor(1_000);
    await expect(betaTimerBtn).toContainText(/^09:5[89]$/);
    await expect(liveRegion).toHaveText("10 minutes remaining for Habit Beta");
    await page.clock.runFor(1_000);
    await expect(betaTimerBtn).toContainText(/^09:5[678]$/);
    await expect(liveRegion).toHaveText("10 minutes remaining for Habit Beta");
    await page.clock.runFor(58_000);
    await expect(betaTimerBtn).toContainText(/^(?:09:00|08:5\d)$/);
    await expect(liveRegion).toHaveText("9 minutes remaining for Habit Beta");
    await page.clock.runFor(2 * 60_000);
    await expect(betaTimerBtn).toContainText(/^(?:07:00|06:\d{2})$/);
    await expect(liveRegion).toHaveText("7 minutes remaining for Habit Beta");

    await page.getByTestId("todos-tab-tomorrow").click();
    await page.getByTestId("todos-tab-today").click();
    await page.getByRole("button", { name: /Focus Beta/i }).first().click();
    await page.getByTestId("goal-chips").locator("button").first().click();

    await page.evaluate(() => {
      document.dispatchEvent(new Event("visibilitychange"));
    });
    await expect(betaTimerBtn).toContainText(/^(?:07:00|06:\d{2})$/);

    await page.reload();
    await expect(rowBeta).toBeVisible();
    await expect(betaTimerBtn).toContainText(/^(?:07:00|06:\d{2})$/);

    const storedAfterReload = await page.evaluate(() => {
      for (let i = 0; i < localStorage.length; i++) {
        const k = localStorage.key(i);
        if (k?.startsWith("onedegree_active_countdown:")) {
          return JSON.parse(localStorage.getItem(k) || "null");
        }
      }
      return null;
    });
    expect(storedAfterReload?.endTimeMs).toBe(originalEndMs);

    // 3. Pressing a running timer asks "Stop this countdown?" and Keep running preserves endTimeMs
    await betaTimerBtn.click();
    await expect(page.getByTestId("stop-countdown-dialog")).toBeVisible();
    await expect(page.getByText("Stop this countdown?")).toBeVisible();
    await page.getByTestId("keep-countdown-running").click();
    await expect(betaTimerBtn).toContainText(/^(?:07:00|06:\d{2})$/);

    // 4. Starting Alpha while Beta is running prompts to replace
    await alphaTimerBtn.click();
    await expect(page.getByTestId("switch-countdown-dialog")).toBeVisible();
    await page.getByRole("button", { name: "Keep current" }).click();
    await expect(betaTimerBtn).toContainText(/^(?:07:00|06:\d{2})$/);

    // 5. Confirming Stop clears Beta countdown cleanly
    await betaTimerBtn.click();
    await page.getByTestId("confirm-stop-countdown").click();
    await expect(betaTimerBtn).not.toContainText(/\d:\d{2}/);
    await expect(betaTimerBtn).toHaveAttribute("aria-label", "Start countdown for Habit Beta");

    // 6. One tap on Beta runs the start handler / writes countdown storage exactly once and never triggers tear
    await page.evaluate(() => {
      (window as unknown as { __cdSetCalls?: number }).__cdSetCalls = 0;
      const origSet = Storage.prototype.setItem;
      if (!(window as unknown as { __cdWrapped?: boolean }).__cdWrapped) {
        (window as unknown as { __cdWrapped?: boolean }).__cdWrapped = true;
        Storage.prototype.setItem = function (k: string, v: string) {
          if (k.startsWith("onedegree_active_countdown:")) {
            (window as unknown as { __cdSetCalls: number }).__cdSetCalls += 1;
          }
          return origSet.call(this, k, v);
        };
      }
    });
    let tearRequests = 0;
    const tearWatcher = (req: { url: () => string; method: () => string }) => {
      if (req.url().includes("/tick") && req.method() === "PUT") {
        tearRequests += 1;
      }
    };
    page.on("request", tearWatcher);
    await betaTimerBtn.click();
    await expect(betaTimerBtn).toContainText(/^(?:10:00|09:5\d)$/);
    const oneTapCount = await page.evaluate(
      () => (window as unknown as { __cdSetCalls?: number }).__cdSetCalls ?? 0
    );
    expect(oneTapCount).toBe(1);
    expect(tearRequests).toBe(0);
    page.off("request", tearWatcher);

    // Delete Beta -> clears saved countdown
    await page.getByRole("button", { name: /^Delete Habit Beta$/ }).click();
    await page.getByTestId("delete-confirm-submit").click();
    await expect(rowBeta).toHaveCount(0);

    const storedAfterDelete = await page.evaluate(() => {
      for (let i = 0; i < localStorage.length; i++) {
        const k = localStorage.key(i);
        if (k?.startsWith("onedegree_active_countdown:")) {
          return JSON.parse(localStorage.getItem(k) || "null");
        }
      }
      return null;
    });
    expect(storedAfterDelete).toBeNull();

    // 7. Start on Alpha then tear Alpha via keyboard -> clears saved countdown
    const alphaActionId = (await alphaTimerBtn.getAttribute("data-testid"))!.replace("countdown-btn-", "");
    await alphaTimerBtn.click();
    await expect(alphaTimerBtn).toContainText(/^(?:15:00|14:5\d)$/);
    const tearBtn = page.getByTestId(`habit-tear-${alphaActionId}`);
    await tearBtn.focus();
    await page.keyboard.press("Enter");
    await expect(rowAlpha).toHaveCount(0);

    const storedAfterTear = await page.evaluate(() => {
      for (let i = 0; i < localStorage.length; i++) {
        const k = localStorage.key(i);
        if (k?.startsWith("onedegree_active_countdown:")) {
          return JSON.parse(localStorage.getItem(k) || "null");
        }
      }
      return null;
    });
    expect(storedAfterTear).toBeNull();

    // Clean check with toast helper (dismiss Day-complete dialog if auto-opened on tearing last habit)
    const dayCompleteDone = page.getByTestId("day-complete-done-button");
    if (await dayCompleteDone.isVisible()) {
      await dayCompleteDone.click();
    }
    await openAvatarSheet(page);
    await page.keyboard.press("Escape");
    expect(consoleErrors).toEqual([]);
  });
});

// Keep API_BASE referenced cleanly if unused
void API_BASE;
