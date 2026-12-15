import { execFileSync } from "node:child_process";
import { expect, test } from "@playwright/test";
import { openAvatarSheet, waitForToastsGone } from "./toast-helpers";

const TEST_PASS_PLAIN = "ProgressPass123!";
const TEST_PASS_HASH =
  "$argon2id$v=19$m=19456,t=2,p=1$0ox3Wm9o8Po4M9tRz4Xy/A$cgl7TmgQmzwFiqJda5DZx9+5YN/zRKHkzkKZmBjLfAE";

function runLocalSql(sql: string) {
  const hostCheck =
    process.env.DATABASE_URL ||
    "postgres://postgres:postgres@localhost:5432/onedegree";
  if (!/localhost|127\.0\.0\.1/.test(hostCheck)) {
    throw new Error("Refusing non-local DATABASE_URL in E2E SQL helper");
  }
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
      "-v",
      "ON_ERROR_STOP=1",
      "-c",
      sql,
    ],
    { stdio: "pipe" }
  );
}

function sqlLit(val: string): string {
  return `'${val.replace(/'/g, "''")}'`;
}

test.describe("CSP & security headers compliance", () => {
  const RUN_ID = `${Date.now()}_${Math.floor(Math.random() * 10000)}`;
  const EMAIL = `e2e_csp_${RUN_ID}@example.test`;

  test.beforeAll(() => {
    runLocalSql(`
      WITH u AS (
        INSERT INTO users (email, password_hash, full_name, timezone, role, is_premium, email_verified_at, coin_balance)
        VALUES (${sqlLit(EMAIL)}, ${sqlLit(TEST_PASS_HASH)}, 'CSP Pilot', 'UTC', 'user', FALSE, now(), 50)
        RETURNING id
      ),
      g AS (
        INSERT INTO goals (user_id, title, color_hex)
        SELECT id, 'Daily Focus', '#10b981' FROM u
        RETURNING id, user_id
      ),
      a AS (
        INSERT INTO daily_actions (goal_id, user_id, title, duration_minutes, coin_reward)
        SELECT id, user_id, 'CSP Sprint', 10, 10 FROM g
      )
      INSERT INTO rewards (user_id, title, category, coin_cost)
      SELECT id, 'Green tea', 'food', 25 FROM u;
    `);
  });

  test.afterAll(() => {
    runLocalSql(`DELETE FROM users WHERE email = ${sqlLit(EMAIL)};`);
  });

  test("zero CSP violations across login, Today, tear, countdown with sound, rewards, avatar sheet, Progress, and Pro", async ({
    page,
  }) => {
    const cspMessages: string[] = [];
    page.on("console", (msg) => {
      const text = msg.text();
      if (text.includes("Content Security Policy") || text.includes("Refused to")) {
        cspMessages.push(`[console.${msg.type()}] ${text}`);
      }
    });
    page.on("pageerror", (err) => {
      if (
        err.message.includes("Content Security Policy") ||
        err.message.includes("Refused to")
      ) {
        cspMessages.push(`[pageerror] ${err.message}`);
      }
    });

    // 1. /login headers + strict CSP check
    const loginResp = await page.goto("/login");
    expect(loginResp).not.toBeNull();
    const headers = loginResp!.headers();
    const csp = headers["content-security-policy"] || "";
    expect(csp).toContain("default-src 'self'");
    expect(csp).not.toContain("googleusercontent.com");
    expect(headers["strict-transport-security"]).toBeUndefined();
    if (process.env.PW_EXPECT_PROD_CSP === "1") {
      expect(csp).not.toContain("'unsafe-eval'");
    }

    await page.getByRole("tab", { name: "Email" }).click();
    await page.locator("#login-email").fill(EMAIL);
    await page.locator("#login-password").fill(TEST_PASS_PLAIN);
    await page.locator('form button[type="submit"]').click();
    await page.waitForURL(/\/today/, { timeout: 15_000 });

    // 2. Today + Avatar sheet + sound toggle
    await expect(page.getByTestId("you-gave-heading")).toBeVisible();
    await openAvatarSheet(page);
    await expect(page.getByTestId("avatar-sheet")).toBeVisible();
    const soundSwitch = page.getByRole("switch").first();
    if (await soundSwitch.isVisible()) {
      await soundSwitch.click();
      await soundSwitch.click();
    }
    await page.keyboard.press("Escape");
    await expect(page.getByTestId("avatar-sheet")).toHaveCount(0);

    // 3. Countdown (with sound enabled) then tear habit
    const timerBtn = page.locator('[data-testid^="countdown-btn-"]').first();
    await expect(timerBtn).toBeVisible();
    await timerBtn.click();
    await expect(timerBtn).toContainText(/^(?:10 min left|10:00|09:\d{2})$/);

    const tearBtn = page.locator('[data-testid^="habit-tear-"]').first();
    await tearBtn.focus();
    await page.keyboard.press("Space");
    await expect(page.locator('[data-testid^="habit-row-"]')).toHaveCount(0);

    // 3b. Day-complete & share card preview (exercises img-src blob: under CSP)
    await expect(page.getByTestId("day-complete-dialog")).toBeVisible({ timeout: 5_000 });
    await page.getByTestId("share-this-day-button").click();
    await expect(page.getByTestId("share-card-preview-img")).toBeVisible({ timeout: 5_000 });
    await page.keyboard.press("Escape");
    await expect(page.getByTestId("day-complete-dialog")).toHaveCount(0);

    // 4. Rewards section interaction
    const rewardsSection = page.getByTestId("rewards-section");
    await expect(rewardsSection).toBeVisible();
    await page.getByTestId("add-reward-card").click();
    await expect(page.getByTestId("reward-sheet")).toBeVisible();
    await page.getByRole("button", { name: "Cancel" }).click();
    await expect(page.getByTestId("reward-sheet")).toHaveCount(0);

    // 5. /progress
    await waitForToastsGone(page);
    await page.goto("/progress");
    await expect(page.getByRole("heading", { name: /You gave/ })).toBeVisible();

    // 6. /pro
    await page.goto("/pro");
    await expect(page.getByRole("heading", { name: "1degree Pro" })).toBeVisible();

    expect(cspMessages).toEqual([]);
  });
});
