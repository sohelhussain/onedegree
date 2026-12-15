import { execFileSync } from "node:child_process";
import { expect, test, type Page } from "@playwright/test";
import { openAvatarSheet, waitForToastsGone } from "./toast-helpers";

const TEST_PASS_PLAIN = "ProgressPass123!";
const TEST_PASS_HASH =
  "$argon2id$v=19$m=19456,t=2,p=1$0ox3Wm9o8Po4M9tRz4Xy/A$cgl7TmgQmzwFiqJda5DZx9+5YN/zRKHkzkKZmBjLfAE";

function runLocalSql(sql: string): string {
  const hostCheck =
    process.env.DATABASE_URL ||
    "postgres://postgres:postgres@localhost:5432/onedegree";
  if (!/localhost|127\.0\.0\.1/.test(hostCheck)) {
    throw new Error("Refusing non-local DATABASE_URL in E2E SQL helper");
  }
  return execFileSync(
    "docker",
    [
      "exec",
      "onedegree-postgres",
      "psql",
      "-U",
      "postgres",
      "-d",
      "onedegree",
      "-At",
      "-v",
      "ON_ERROR_STOP=1",
      "-c",
      sql,
    ],
    { encoding: "utf-8" }
  ).trim();
}

function sqlLit(val: string): string {
  return `'${val.replace(/'/g, "''")}'`;
}

async function tearHabit(page: Page, actionId?: string) {
  const locator = actionId
    ? page.getByTestId(`habit-tear-${actionId}`)
    : page.locator('[data-testid^="habit-tear-"]').first();
  await expect(locator).toBeVisible();
  await locator.focus();
  await page.keyboard.press("Space");
}

async function loginEmail(page: Page, email: string) {
  await page.goto("/login");
  await page.getByRole("tab", { name: "Email" }).click();
  await page.locator("#login-email").fill(email);
  await page.locator("#login-password").fill(TEST_PASS_PLAIN);
  await page.locator('form button[type="submit"]').click();
  await page.waitForURL(/\/today/, { timeout: 15_000 });
}

test.describe("Day complete celebration, welcome back, and share card", () => {
  const RUN_ID = `${Date.now()}_${Math.floor(Math.random() * 10000)}`;
  const FLOW_EMAIL = `e2e_daycomplete_flow_${RUN_ID}@example.test`;
  const ZERO_EMAIL = `e2e_daycomplete_zero_${RUN_ID}@example.test`;

  let goalAlphaId = "";
  let goalBetaId = "";
  let alphaActionId = "";
  let betaActionId = "";

  test.beforeAll(() => {
    // FLOW user: created 5 days ago, 2 prior course days + 0 score yesterday -> Day 3 when completing today!
    // Goal Beta has an XSS payload title to verify Canvas renders literal plain text with zero alert execution.
    const out = runLocalSql(`
      WITH u AS (
        INSERT INTO users (email, password_hash, full_name, timezone, role, is_premium, email_verified_at, coin_balance, created_at)
        VALUES (${sqlLit(FLOW_EMAIL)}, ${sqlLit(TEST_PASS_HASH)}, 'Course Pilot', 'UTC', 'user', FALSE, now(), 25, now() - interval '5 days')
        RETURNING id
      ),
      g1 AS (
        INSERT INTO goals (user_id, title, color_hex, created_at)
        SELECT id, 'Flight Prep', '#10b981', now() - interval '5 days' FROM u
        RETURNING id, user_id
      ),
      g2 AS (
        INSERT INTO goals (user_id, title, color_hex, created_at)
        SELECT id, '<img src=x onerror=alert(1)>', '#3b82f6', now() - interval '5 days' FROM u
        RETURNING id, user_id
      ),
      a1 AS (
        INSERT INTO daily_actions (goal_id, user_id, title, duration_minutes, coin_reward, created_at)
        SELECT id, user_id, 'Morning Briefing', 15, 10, now() - interval '5 days' FROM g1
        RETURNING id, user_id
      ),
      a2 AS (
        INSERT INTO daily_actions (goal_id, user_id, title, duration_minutes, coin_reward, created_at)
        SELECT id, user_id, 'Logbook Check', 20, 15, now() - interval '5 days' FROM g2
        RETURNING id, user_id
      ),
      seed_logs AS (
        INSERT INTO action_logs (user_id, action_id, log_date, status, coins_earned)
        SELECT user_id, id, (now() AT TIME ZONE 'UTC')::date - 4, 'done', 10 FROM a1
        UNION ALL
        SELECT user_id, id, (now() AT TIME ZONE 'UTC')::date - 4, 'done', 15 FROM a2
        UNION ALL
        SELECT user_id, id, (now() AT TIME ZONE 'UTC')::date - 3, 'done', 10 FROM a1
        UNION ALL
        SELECT user_id, id, (now() AT TIME ZONE 'UTC')::date - 3, 'done', 15 FROM a2
      ),
      u_zero AS (
        INSERT INTO users (email, password_hash, full_name, timezone, role, is_premium, email_verified_at, created_at)
        VALUES (${sqlLit(ZERO_EMAIL)}, ${sqlLit(TEST_PASS_HASH)}, 'Resting Pilot', 'UTC', 'user', FALSE, now(), now() - interval '3 days')
        RETURNING id
      ),
      gz AS (
        INSERT INTO goals (user_id, title, color_hex, created_at)
        SELECT id, 'Return Step', '#10b981', now() - interval '3 days' FROM u_zero
        RETURNING id, user_id
      ),
      az AS (
        INSERT INTO daily_actions (goal_id, user_id, title, duration_minutes, coin_reward, created_at)
        SELECT id, user_id, 'Ten min walk', 10, 10, now() - interval '3 days' FROM gz
      )
      SELECT g1.id::text || '|' || g2.id::text || '|' || a1.id::text || '|' || a2.id::text
      FROM g1, g2, a1, a2;
    `);
    [goalAlphaId, goalBetaId, alphaActionId, betaActionId] = out.split("|");
  });

  test.afterAll(() => {
    runLocalSql(
      `DELETE FROM users WHERE email IN (${sqlLit(FLOW_EMAIL)}, ${sqlLit(ZERO_EMAIL)});`
    );
  });

  test("phone 390x844: filtered chip, Day N auto-open once, reload, undo/re-complete, share, download, switches, XSS, zero network, keyboard", async ({
    page,
  }) => {
    await page.setViewportSize({ width: 390, height: 844 });

    const consoleErrors: string[] = [];
    const alertsFired: string[] = [];
    const externalRequests: string[] = [];

    page.on("console", (msg) => {
      if (msg.type() === "error") consoleErrors.push(msg.text());
    });
    page.on("pageerror", (err) => consoleErrors.push(err.message));
    page.on("dialog", (d) => {
      alertsFired.push(d.message());
      void d.dismiss();
    });

    await loginEmail(page, FLOW_EMAIL);
    await expect(page.getByTestId("you-gave-heading")).toBeVisible();
    consoleErrors.length = 0;

    // Filter to Goal 1 only and tear its habit: Goal 2 still has an open habit, so day-complete MUST NOT open.
    await page.getByTestId(`goal-chip-${goalAlphaId}`).click();
    await tearHabit(page, alphaActionId);
    await expect(page.getByTestId(`habit-row-${alphaActionId}`)).toHaveCount(0);
    await page.waitForTimeout(700);
    await expect(page.getByTestId("day-complete-dialog")).toHaveCount(0);
    await expect(page.getByTestId("todays-summary-button")).toHaveCount(0);

    // Switch to Goal 2 and tear the final remaining planned habit -> Day 3 complete opens automatically!
    await page.getByTestId(`goal-chip-${goalBetaId}`).click();
    await tearHabit(page, betaActionId);
    await expect(page.getByTestId(`habit-row-${betaActionId}`)).toHaveCount(0);

    const dialog = page.getByTestId("day-complete-dialog");
    await expect(dialog).toBeVisible({ timeout: 5_000 });
    await expect(page.getByTestId("day-complete-title")).toHaveText("Day 3 complete");
    await expect(page.getByTestId("day-complete-live")).toContainText(
      "Day 3 complete. 2 of 2 habits."
    );
    await expect(page.getByTestId("day-complete-habits-stat")).toHaveText("2/2");
    await expect(page.getByTestId("day-complete-minutes-stat")).toHaveText("35m");
    await expect(page.getByTestId("day-complete-streak-stat")).toHaveText("1");
    await expect(page.getByTestId("day-complete-next-stamp")).toContainText(
      "Next stamp at day 7 (in 4 days)"
    );

    // Focus started on the dialog title; keyboard Esc closes and restores focus to Today's summary button.
    await expect(page.getByTestId("day-complete-title")).toBeFocused();
    await page.keyboard.press("Tab");
    await page.keyboard.press("Escape");
    await expect(dialog).toHaveCount(0);

    // Reload does NOT auto-open again, while "Today's summary" button stays visible and reopens it.
    await page.reload();
    await expect(page.getByTestId("you-gave-heading")).toBeVisible();
    await page.waitForTimeout(600);
    await expect(dialog).toHaveCount(0);

    const summaryBtn = page.getByTestId("todays-summary-button");
    await expect(summaryBtn).toBeVisible();
    await summaryBtn.click();
    await expect(dialog).toBeVisible();
    await expect(page.getByTestId("day-complete-title")).toBeFocused();

    // Keyboard Esc closes and returns focus to "Today's summary" button.
    await page.keyboard.press("Escape");
    await expect(dialog).toHaveCount(0);
    await expect(summaryBtn).toBeFocused();

    // Open Share panel and test switches persistence, XSS safety, zero external network requests, Share stub, and download fallback.
    await summaryBtn.click();
    await page.getByTestId("share-this-day-button").click();
    await expect(page.getByTestId("day-complete-share-panel")).toBeVisible();

    const previewImg = page.getByTestId("share-card-preview-img");
    await expect(previewImg).toBeVisible({ timeout: 5_000 });
    await expect(previewImg).toHaveAttribute("alt", "Share card preview: Day 3, streak 1");

    // Toggle "Show goal names" and "Show coins" ON -> triggers canvas render including the <img src=x onerror=alert(1)> goal title cleanly.
    await page.getByTestId("share-switch-goals").click();
    await page.getByTestId("share-switch-coins").click();
    await expect(page.getByTestId("share-switch-goals")).toHaveAttribute(
      "aria-checked",
      "true"
    );
    await expect(page.getByTestId("share-switch-coins")).toHaveAttribute(
      "aria-checked",
      "true"
    );
    await expect(previewImg).toBeVisible();
    expect(alertsFired).toEqual([]);

    // Route-abort any non-localhost request while sharing and saving.
    await page.route("**/*", (route) => {
      const url = route.request().url();
      if (
        url.startsWith("http://localhost") ||
        url.startsWith("http://127.0.0.1") ||
        url.startsWith("blob:") ||
        url.startsWith("data:")
      ) {
        return route.continue();
      }
      externalRequests.push(url);
      return route.abort();
    });

    // Stub navigator.canShare & navigator.share and verify synchronous invocation with one PNG File inside click.
    await page.evaluate(() => {
      const captured: Array<{ name: string; type: string; size: number; text: string }> = [];
      (window as unknown as { __sharedPayloads: typeof captured }).__sharedPayloads =
        captured;
      Object.defineProperty(navigator, "canShare", {
        configurable: true,
        value: (data?: ShareData) => Boolean(data?.files && data.files.length === 1),
      });
      Object.defineProperty(navigator, "share", {
        configurable: true,
        value: async (data?: ShareData) => {
          const f = data?.files?.[0];
          if (f) {
            captured.push({
              name: f.name,
              type: f.type,
              size: f.size,
              text: data?.text || "",
            });
          }
        },
      });
    });

    await page.getByTestId("share-card-action-button").click();
    const sharedPayloads = await page.evaluate(
      () =>
        (
          window as unknown as {
            __sharedPayloads: Array<{
              name: string;
              type: string;
              size: number;
              text: string;
            }>;
          }
        ).__sharedPayloads
    );
    expect(sharedPayloads.length).toBe(1);
    expect(sharedPayloads[0].type).toBe("image/png");
    expect(sharedPayloads[0].name).toBe("1degree-day-3.png");
    expect(sharedPayloads[0].size).toBeGreaterThan(500);
    expect(sharedPayloads[0].text).toContain("Day 3");

    // Save image triggers download named 1degree-day-3.png.
    const [saveDownload] = await Promise.all([
      page.waitForEvent("download"),
      page.getByTestId("save-image-button").click(),
    ]);
    expect(saveDownload.suggestedFilename()).toBe("1degree-day-3.png");

    // Force navigator.canShare -> false so "Share" falls back to downloading 1degree-day-3.png.
    await page.evaluate(() => {
      Object.defineProperty(navigator, "canShare", {
        configurable: true,
        value: () => false,
      });
    });
    const [fallbackDownload] = await Promise.all([
      page.waitForEvent("download"),
      page.getByTestId("share-card-action-button").click(),
    ]);
    expect(fallbackDownload.suggestedFilename()).toBe("1degree-day-3.png");
    expect(externalRequests).toEqual([]);
    await page.unrouteAll();

    // Reload and verify switch persistence, then close/check undo & re-complete behavior.
    await page.reload();
    await page.getByTestId("todays-summary-button").click();
    await page.getByTestId("share-this-day-button").click();
    await expect(page.getByTestId("share-switch-goals")).toHaveAttribute(
      "aria-checked",
      "true"
    );
    await expect(page.getByTestId("share-switch-coins")).toHaveAttribute(
      "aria-checked",
      "true"
    );
    await expect(page.getByTestId("share-switch-streak")).toHaveAttribute(
      "aria-checked",
      "true"
    );
    await page.keyboard.press("Escape");

    // Undo one completed habit -> summary button disappears, and re-completing does NOT auto-open again.
    await waitForToastsGone(page);
    await page.getByRole("button", { name: /^Done today/i }).click();
    await page.getByRole("button", { name: "Undo", exact: true }).first().click();
    await expect(page.getByTestId("todays-summary-button")).toHaveCount(0);

    // Re-tear via "All" chip -> completes again, summary button returns, dialog does NOT auto-open twice.
    await page.getByRole("button", { name: /^All \(/ }).click();
    await tearHabit(page);
    await page.waitForTimeout(700);
    await expect(page.getByTestId("day-complete-dialog")).toHaveCount(0);
    await expect(page.getByTestId("todays-summary-button")).toBeVisible();

    // Logout clears day-complete shown key from localStorage.
    await openAvatarSheet(page);
    await page.getByRole("button", { name: /Sign out/i }).click();
    await page.waitForURL(/\/login/);
    const remainingShownKeys = await page.evaluate(() => {
      const keys: string[] = [];
      for (let i = 0; i < localStorage.length; i += 1) {
        const k = localStorage.key(i);
        if (k?.startsWith("onedegree:day-complete-shown:")) keys.push(k);
      }
      return keys;
    });
    expect(remainingShownKeys).toEqual([]);
    expect(consoleErrors).toEqual([]);
  });

  test("laptop 1280x800 + reduced motion + welcome-back banner without guilt wording", async ({
    page,
  }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
    await page.emulateMedia({ reducedMotion: "reduce" });

    const consoleErrors: string[] = [];
    page.on("console", (msg) => {
      if (msg.type() === "error") consoleErrors.push(msg.text());
    });
    page.on("pageerror", (err) => consoleErrors.push(err.message));

    await loginEmail(page, ZERO_EMAIL);
    const banner = page.getByTestId("welcome-back-banner");
    await expect(banner).toBeVisible();
    consoleErrors.length = 0;
    await expect(banner).toContainText("Welcome back. One small step today.");
    const bannerText = (await banner.textContent()) || "";
    expect(bannerText.toLowerCase()).not.toMatch(/fail|guilt|sorry|missed|bad|lazy|shame/);

    await page.getByTestId("welcome-back-dismiss").click();
    await expect(banner).toHaveCount(0);

    // Tear the only habit under reduced motion: opens immediately and stamp-ring has no transition duration.
    await tearHabit(page);
    await expect(page.getByTestId("day-complete-dialog")).toBeVisible();
    await expect(page.getByTestId("day-complete-title")).toHaveText("Day 1 complete");

    const stampAnim = await page
      .getByTestId("day-complete-stamp-ring")
      .evaluate((el) => getComputedStyle(el).animationName);
    expect(stampAnim).toBe("none");

    await page.getByTestId("day-complete-done-button").click();
    await expect(page.getByTestId("day-complete-dialog")).toHaveCount(0);
    expect(consoleErrors).toEqual([]);
  });
});
