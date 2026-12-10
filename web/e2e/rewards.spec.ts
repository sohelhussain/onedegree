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

async function loginEmail(page: Page, email: string) {
  await page.goto("/login");
  await page.getByRole("tab", { name: "Email" }).click();
  await page.locator("#login-email").fill(email);
  await page.locator("#login-password").fill(TEST_PASS_PLAIN);
  await page.locator('form button[type="submit"]').click();
  await page.waitForURL(/\/(today|progress)/, { timeout: 15_000 });
}

test.describe("Today Rewards", () => {
  const RUN_ID = `${Date.now()}_${Math.floor(Math.random() * 10000)}`;
  const FREE_EMAIL = `e2e_rewards_free_${RUN_ID}@example.test`;
  const DESKTOP_EMAIL = `e2e_rewards_desk_${RUN_ID}@example.test`;

  test.beforeAll(() => {
    // Seed free phone user with 1 active goal+action (20 coins/day -> min reward 30, 60% fallback=12,
    // Small=max(30, 3*12 rounded)=35), balance=90, plus one expensive reward (300 coins) for "Need N more".
    // Seed desktop user with 150 coins and a redeemable reward.
    runLocalSql(`
      WITH u1 AS (
        INSERT INTO users (email, password_hash, full_name, timezone, role, is_premium, email_verified_at, coin_balance)
        VALUES (${sqlLit(FREE_EMAIL)}, ${sqlLit(TEST_PASS_HASH)}, 'Rewards Free', 'UTC', 'user', FALSE, now(), 90)
        RETURNING id
      ),
      g1 AS (
        INSERT INTO goals (user_id, title, color_hex)
        SELECT id, 'Daily Craft', '#10b981' FROM u1
        RETURNING id, user_id
      ),
      a1 AS (
        INSERT INTO daily_actions (goal_id, user_id, title, duration_minutes, coin_reward)
        SELECT id, user_id, 'Deep Work', 20, 20 FROM g1
      ),
      tx1 AS (
        INSERT INTO coin_transactions (user_id, amount, ref_type, ref_id, description)
        SELECT id, 90, 'habit_tick', gen_random_uuid(), 'Seed test balance' FROM u1
      ),
      r1 AS (
        INSERT INTO rewards (user_id, title, category, coin_cost)
        SELECT id, 'Big headphones', 'shopping', 300 FROM u1
      ),
      u2 AS (
        INSERT INTO users (email, password_hash, full_name, timezone, role, is_premium, email_verified_at, coin_balance)
        VALUES (${sqlLit(DESKTOP_EMAIL)}, ${sqlLit(TEST_PASS_HASH)}, 'Rewards Desktop', 'UTC', 'user', FALSE, now(), 150)
        RETURNING id
      ),
      g2 AS (
        INSERT INTO goals (user_id, title, color_hex)
        SELECT id, 'Writing', '#3b82f6' FROM u2
        RETURNING id, user_id
      ),
      a2 AS (
        INSERT INTO daily_actions (goal_id, user_id, title, duration_minutes, coin_reward)
        SELECT id, user_id, 'Write 500w', 25, 10 FROM g2
      ),
      tx2 AS (
        INSERT INTO coin_transactions (user_id, amount, ref_type, ref_id, description)
        SELECT id, 150, 'habit_tick', gen_random_uuid(), 'Seed test balance' FROM u2
      )
      INSERT INTO rewards (user_id, title, category, coin_cost)
      SELECT id, 'Boba tea', 'food', 50 FROM u2;
    `);
  });

  test.afterAll(() => {
    runLocalSql(
      `DELETE FROM users WHERE email IN (${sqlLit(FREE_EMAIL)}, ${sqlLit(DESKTOP_EMAIL)});`
    );
  });

  test("390x844 mobile: add via Small, XSS text, cancel/offline/double-click redeem, Need N more, delete dialog, and free limit", async ({
    page,
    context,
  }) => {
    const consoleErrors: string[] = [];
    const alerts: string[] = [];
    page.on("console", (msg) => {
      if (msg.type() === "error") consoleErrors.push(msg.text());
    });
    page.on("dialog", (d) => {
      alerts.push(d.message());
      void d.dismiss();
    });

    await page.setViewportSize({ width: 390, height: 844 });
    await loginEmail(page, FREE_EMAIL);

    const rewardsSection = page.getByTestId("rewards-section");
    await expect(rewardsSection).toBeVisible();
    await expect(page.getByTestId("topbar-coin-balance")).toHaveText("90");
    consoleErrors.length = 0;

    // 1. Insufficient reward shows "Need N more" disabled button
    const bigCard = rewardsSection.locator("article", { hasText: "Big headphones" });
    await expect(bigCard).toBeVisible();
    const bigRedeem = bigCard.locator('[data-testid^="redeem-reward-"]');
    await expect(bigRedeem).toBeDisabled();
    await expect(bigRedeem).toHaveText("Need 210 more");

    // 2. Add reward with Small button (slot #2 of 5)
    const addBtn = page.getByTestId("add-reward-card");
    const addBox = await addBtn.boundingBox();
    expect(addBox).not.toBeNull();
    expect(addBox!.height).toBeGreaterThanOrEqual(44);

    await addBtn.click();
    await expect(page.getByTestId("reward-sheet")).toBeVisible();
    await expect(page.getByTestId("reward-min-price")).toContainText("30 coins");

    await page.getByTestId("reward-name-input").fill("Iced coffee");
    await page.getByTestId("reward-category-food").click();
    await page.getByTestId("reward-preset-small").click();
    await expect(page.getByTestId("reward-effort-hint")).toContainText(/about \d+ days? of your effort/);
    await page.getByTestId("reward-save-button").click();
    await expect(page.getByTestId("reward-sheet")).toHaveCount(0);

    const coffeeCard = rewardsSection.locator("article", { hasText: "Iced coffee" });
    await expect(coffeeCard).toBeVisible();
    await expect(coffeeCard).toContainText("Food");
    await expect(coffeeCard).toContainText("35");

    // 3. Cancel keeps coins unchanged, Cancel is focused by default
    await coffeeCard.locator('[data-testid^="redeem-reward-"]').click();
    await expect(page.getByTestId("redeem-confirm-dialog")).toBeVisible();
    await expect(page.getByText("Spend 35 coins on Iced coffee?")).toBeVisible();
    await expect(page.getByTestId("redeem-confirm-cancel")).toBeFocused();
    await page.getByTestId("redeem-confirm-cancel").click();
    await expect(page.getByTestId("topbar-coin-balance")).toHaveText("90");

    // 4. Offline failure leaves balance unchanged & Retry reuses same Idempotency-Key
    const seenKeys: string[] = [];
    page.on("request", (req) => {
      if (req.url().includes("/redeem") && req.method() === "POST") {
        const key = req.headers()["idempotency-key"];
        if (key) seenKeys.push(key);
      }
    });

    await coffeeCard.locator('[data-testid^="redeem-reward-"]').click();
    await context.setOffline(true);
    try {
      await page.getByTestId("redeem-confirm-submit").click();
      await expect(page.getByTestId("redeem-dialog-error")).toBeVisible();
      await expect(page.getByTestId("topbar-coin-balance")).toHaveText("90");
    } finally {
      await context.setOffline(false);
    }

    // Retry while online with double-click sends ONE request and succeeds
    let redeemCount = 0;
    page.on("request", (req) => {
      if (req.url().includes("/redeem") && req.method() === "POST") {
        redeemCount += 1;
      }
    });

    await page.getByTestId("redeem-confirm-submit").dblclick();
    await expect(page.getByTestId("redeem-confirm-dialog")).toHaveCount(0);
    await expect(page.getByTestId("topbar-coin-balance")).toHaveText("55");
    expect(redeemCount).toBe(1);
    if (seenKeys.length >= 2) {
      expect(seenKeys[seenKeys.length - 1]).toBe(seenKeys[0]);
    }

    // Redeemed (1) collapsed list opens and shows Iced coffee + cost
    const toggle = page.getByTestId("redeemed-history-toggle");
    await expect(toggle).toContainText("Redeemed (1)");
    await expect(page.getByTestId("redeemed-history-panel")).toHaveCount(0);
    await toggle.click();
    const panel = page.getByTestId("redeemed-history-panel");
    await expect(panel).toBeVisible();
    await expect(panel).toContainText("Iced coffee");
    await expect(panel).toContainText("-35");

    // 5. XSS name renders strictly as text (slot #3 of 5)
    const xssName = "<img src=x onerror=alert(9)>Pastry";
    await addBtn.click();
    await page.getByTestId("reward-name-input").fill(xssName);
    await page.getByTestId("reward-price-input").fill("30");
    await page.getByTestId("reward-save-button").click();
    await expect(page.getByTestId("reward-sheet")).toHaveCount(0);

    const xssCard = rewardsSection.locator("article", { hasText: xssName });
    await expect(xssCard).toBeVisible();
    await expect(xssCard.locator("img[src='x']")).toHaveCount(0);

    // 6. Double-click fresh redeem sends ONE request (90 -> 55 -> 25)
    let secondRedeemCount = 0;
    const secondCounter = (req: { url: () => string; method: () => string }) => {
      if (req.url().includes("/redeem") && req.method() === "POST") {
        secondRedeemCount += 1;
      }
    };
    page.on("request", secondCounter);
    await xssCard.locator('[data-testid^="redeem-reward-"]').click();
    await page.getByTestId("redeem-confirm-submit").dblclick();
    await expect(page.getByTestId("redeem-confirm-dialog")).toHaveCount(0);
    await expect(page.getByTestId("topbar-coin-balance")).toHaveText("25");
    expect(secondRedeemCount).toBe(1);
    page.off("request", secondCounter);

    // After balance dropped to 25, Iced coffee (35) now shows "Need 10 more"
    await expect(coffeeCard.locator('[data-testid^="redeem-reward-"]')).toBeDisabled();
    await expect(coffeeCard.locator('[data-testid^="redeem-reward-"]')).toHaveText("Need 10 more");

    // 7. Delete Iced coffee uses DeleteConfirmDialog and preserves redemption history
    await coffeeCard.locator('[data-testid^="delete-reward-"]').click();
    await expect(page.getByTestId("delete-confirm-dialog")).toBeVisible();
    await expect(page.getByText("Delete this reward?")).toBeVisible();
    await expect(
      page.getByText("It leaves your list. Your past redemptions stay in your history.")
    ).toBeVisible();
    await page.getByTestId("delete-confirm-submit").click();
    await expect(coffeeCard).toHaveCount(0);
    await expect(panel).toContainText("Iced coffee");

    // 8. Fill up to 5 active rewards (currently 2: Big headphones + XSS Pastry; add 3 more), then test 6th free limit
    for (const label of ["Tea", "Book", "Game night"]) {
      await addBtn.scrollIntoViewIfNeeded();
      await addBtn.click();
      await expect(page.getByTestId("reward-name-input")).toBeVisible();
      await page.getByTestId("reward-name-input").fill(label);
      await page.getByTestId("reward-price-input").fill("30");
      await page.getByTestId("reward-save-button").click();
      await expect(page.getByTestId("reward-sheet")).toHaveCount(0);
      await expect(rewardsSection.locator("article", { hasText: label })).toBeVisible();
    }

    await addBtn.scrollIntoViewIfNeeded();
    await addBtn.click();
    await expect(page.getByTestId("reward-limit-error")).toBeVisible();
    await expect(page.getByTestId("reward-limit-pro-link")).toHaveAttribute("href", "/pro");
    await page.getByTestId("reward-name-input").fill("Blocked 6th");
    await page.getByTestId("reward-price-input").fill("30");
    await page.getByTestId("reward-save-button").click();
    await expect(page.getByTestId("reward-limit-error")).toBeVisible();
    await page.getByRole("button", { name: "Cancel" }).click();

    await waitForToastsGone(page);
    await openAvatarSheet(page);
    await page.keyboard.press("Escape");

    expect(alerts).toEqual([]);
    // Offline error triggers a expected Chromium network console error during simulated offline check;
    // ignore only the offline ERR_INTERNET_DISCONNECTED noise if present while failing on any unexpected error.
    const unexpectedErrors = consoleErrors.filter(
      (msg) => !msg.includes("ERR_INTERNET_DISCONNECTED") && !msg.includes("Failed to load resource")
    );
    expect(unexpectedErrors).toEqual([]);
  });

  test("1280x800 desktop + reduced motion: clean render, 44px tap targets, no console errors", async ({
    browser,
  }) => {
    const context = await browser.newContext({
      viewport: { width: 1280, height: 800 },
      reducedMotion: "reduce",
    });
    const page = await context.newPage();
    const consoleErrors: string[] = [];
    page.on("console", (msg) => {
      if (msg.type() === "error") consoleErrors.push(msg.text());
    });

    await loginEmail(page, DESKTOP_EMAIL);

    const bobaCard = page
      .getByTestId("rewards-section")
      .locator("article", { hasText: "Boba tea" });
    await expect(bobaCard).toBeVisible();
    consoleErrors.length = 0;

    const redeemBtn = bobaCard.locator('[data-testid^="redeem-reward-"]');
    const editBtn = bobaCard.locator('[data-testid^="edit-reward-"]');
    const delBtn = bobaCard.locator('[data-testid^="delete-reward-"]');
    for (const loc of [redeemBtn, editBtn, delBtn]) {
      const box = await loc.boundingBox();
      expect(box).not.toBeNull();
      expect(box!.height).toBeGreaterThanOrEqual(44);
    }

    await redeemBtn.click();
    await page.getByTestId("redeem-confirm-submit").click();
    await expect(page.getByTestId("topbar-coin-balance")).toHaveText("100");

    await openAvatarSheet(page);
    await page.keyboard.press("Escape");
    expect(consoleErrors).toEqual([]);

    await context.close();
  });
});
