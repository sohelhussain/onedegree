import { execFileSync } from "node:child_process";
import { expect, test, type Page } from "@playwright/test";

// Precomputed Argon2id PHC hash for local-only E2E test password ("ProgressPass123!").
const TEST_PASS_PLAIN = "ProgressPass123!";
const TEST_PASS_HASH =
  "$argon2id$v=19$m=19456,t=2,p=1$0ox3Wm9o8Po4M9tRz4Xy/A$cgl7TmgQmzwFiqJda5DZx9+5YN/zRKHkzkKZmBjLfAE";

const RUN_ID = `${Date.now()}_${Math.floor(Math.random() * 10000)}`;
const FREE_EMAIL = `e2e_progress_free_${RUN_ID}@example.test`;
const PREM_EMAIL = `e2e_progress_prem_${RUN_ID}@example.test`;
// Use the configured test admin email from ADMIN_EMAILS so login reconciliation keeps role='admin'.
const CONFIGURED_ADMIN_EMAIL =
  process.env.ADMIN_EMAILS?.split(",")[0]?.trim() || "ci-admin@example.test";
const ADMIN_EMAIL = CONFIGURED_ADMIN_EMAIL;
const EMPTY_EMAIL = `e2e_progress_empty_${RUN_ID}@example.test`;

function runLocalSql(sql: string): string {
  const hostCheck = process.env.DATABASE_URL || "postgres://postgres:postgres@localhost:5432/onedegree";
  if (!/localhost|127\.0\.0\.1/.test(hostCheck)) {
    throw new Error(`Refusing non-local DATABASE_URL in E2E SQL helper`);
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

async function loginViaEmailTab(page: Page, email: string) {
  await page.goto("/login");
  const emailTab = page.getByRole("tab", { name: "Email" });
  await expect(emailTab).toBeVisible();
  await emailTab.click();

  await page.locator("#login-email").fill(email);
  await page.locator("#login-password").fill(TEST_PASS_PLAIN);
  await page.locator('form button[type="submit"]').click();
  await page.waitForURL(/\/(today|goals|progress)/, { timeout: 15_000 });
}

test.describe("Progress page & stats charts", () => {
  test.beforeAll(() => {
    const setupSql = `
      WITH inserted_free AS (
        INSERT INTO users (email, password_hash, full_name, timezone, role, is_premium, email_verified_at, created_at)
        VALUES (${sqlLit(FREE_EMAIL)}, ${sqlLit(TEST_PASS_HASH)}, 'Free Pilot', 'UTC', 'user', FALSE, now(), now() - interval '420 days')
        RETURNING id
      ),
      free_goals AS (
        INSERT INTO goals (user_id, title, color_hex, start_date, created_at)
        SELECT id, 'XSS <img src=x onerror="window.__xssTriggered=1"> Safe', '#10b981', (now() - interval '420 days')::date, now() - interval '420 days'
        FROM inserted_free
        UNION ALL
        SELECT id, 'Morning Run', '#3b82f6', (now() - interval '420 days')::date, now() - interval '420 days'
        FROM inserted_free
        RETURNING id, user_id, title
      ),
      free_actions AS (
        INSERT INTO daily_actions (goal_id, user_id, title, duration_minutes, coin_reward, created_at)
        SELECT id, user_id, CASE WHEN title = 'Morning Run' THEN '30m jog' ELSE '20m habit' END, 30, 15, now() - interval '420 days'
        FROM free_goals
        RETURNING id, user_id
      ),
      free_logs AS (
        INSERT INTO action_logs (user_id, action_id, log_date, status, coins_earned)
        SELECT fa.user_id, fa.id, (now()::date - d), 'done', 15
        FROM free_actions fa
        CROSS JOIN generate_series(0, 390, 2) AS d
        ON CONFLICT (action_id, log_date) DO NOTHING
      ),
      inserted_prem AS (
        INSERT INTO users (email, password_hash, full_name, timezone, role, is_premium, email_verified_at, created_at)
        VALUES (${sqlLit(PREM_EMAIL)}, ${sqlLit(TEST_PASS_HASH)}, 'Premium Pilot', 'UTC', 'user', TRUE, now(), now() - interval '420 days')
        RETURNING id
      ),
      prem_goal_big AS (
        INSERT INTO goals (user_id, title, color_hex, start_date, created_at)
        SELECT id, 'Build Product', '#10b981', (now() - interval '420 days')::date, now() - interval '420 days'
        FROM inserted_prem
        RETURNING id, user_id
      ),
      prem_goal_small AS (
        INSERT INTO goals (user_id, title, color_hex, start_date, created_at)
        SELECT id, 'Small Goal', '#f59e0b', (now() - interval '419 days')::date, now() - interval '419 days'
        FROM inserted_prem
        RETURNING id, user_id
      ),
      prem_big_actions AS (
        INSERT INTO daily_actions (goal_id, user_id, title, duration_minutes, coin_reward, created_at)
        SELECT id, user_id, v.title, 20, 10, now() - interval '420 days'
        FROM prem_goal_big
        CROSS JOIN (VALUES ('Ship code'), ('Write specs'), ('Read docs'), ('Fix bugs'), ('Night review')) AS v(title)
        RETURNING id, user_id, title
      ),
      prem_small_actions AS (
        INSERT INTO daily_actions (goal_id, user_id, title, duration_minutes, coin_reward, created_at)
        SELECT id, user_id, v.title, 20, 10, now() - interval '420 days'
        FROM prem_goal_small
        CROSS JOIN (VALUES ('Hydrate'), ('Stretch')) AS v(title)
        RETURNING id, user_id
      ),
      prem_big_logs AS (
        INSERT INTO action_logs (user_id, action_id, log_date, status, coins_earned)
        SELECT pa.user_id, pa.id, (now()::date - d), 'done', 10
        FROM prem_big_actions pa
        CROSS JOIN generate_series(0, 390) AS d
        WHERE (pa.title <> 'Night review' AND d % 4 <> 0) OR (pa.title = 'Night review' AND d % 10 = 0)
        ON CONFLICT (action_id, log_date) DO NOTHING
      ),
      prem_small_logs AS (
        INSERT INTO action_logs (user_id, action_id, log_date, status, coins_earned)
        SELECT ps.user_id, ps.id, (now()::date - d), 'done', 10
        FROM prem_small_actions ps
        CROSS JOIN generate_series(0, 29, 2) AS d
        ON CONFLICT (action_id, log_date) DO NOTHING
      ),
      inserted_admin AS (
        INSERT INTO users (email, password_hash, full_name, timezone, role, is_premium, email_verified_at, created_at)
        VALUES (${sqlLit(ADMIN_EMAIL)}, ${sqlLit(TEST_PASS_HASH)}, 'Admin Pilot', 'UTC', 'admin', FALSE, now(), now() - interval '420 days')
        RETURNING id
      ),
      admin_goal AS (
        INSERT INTO goals (user_id, title, color_hex, start_date, created_at)
        SELECT id, 'Admin Mastery', '#8b5cf6', (now() - interval '420 days')::date, now() - interval '420 days'
        FROM inserted_admin
        RETURNING id, user_id
      ),
      admin_actions AS (
        INSERT INTO daily_actions (goal_id, user_id, title, duration_minutes, coin_reward, created_at)
        SELECT id, user_id, v.title, 25, 12, now() - interval '420 days'
        FROM admin_goal
        CROSS JOIN (VALUES ('Plan'), ('Execute'), ('Reflect')) AS v(title)
        RETURNING id, user_id, title
      ),
      inserted_empty AS (
        INSERT INTO users (email, password_hash, full_name, timezone, role, is_premium, email_verified_at, created_at)
        VALUES (${sqlLit(EMPTY_EMAIL)}, ${sqlLit(TEST_PASS_HASH)}, 'Empty Pilot', 'UTC', 'user', FALSE, now(), now() - interval '5 days')
        RETURNING id
      )
      INSERT INTO action_logs (user_id, action_id, log_date, status, coins_earned)
      SELECT aa.user_id, aa.id, (now()::date - d), 'done', 12
      FROM admin_actions aa
      CROSS JOIN generate_series(0, 20, 2) AS d
      ON CONFLICT (action_id, log_date) DO NOTHING;
    `;
    runLocalSql(setupSql);
  });

  test.afterAll(() => {
    runLocalSql(
      `DELETE FROM users WHERE email IN (${sqlLit(FREE_EMAIL)}, ${sqlLit(PREM_EMAIL)}, ${sqlLit(ADMIN_EMAIL)}, ${sqlLit(EMPTY_EMAIL)});`
    );
  });

  test("Free user: 1 goal at a time, locked All/Radar/years, zero premium calls, loading sweep, XSS safe & responsive", async ({
    page,
  }) => {
    const consoleErrors: string[] = [];
    const pageErrors: string[] = [];
    const statsRequests: string[] = [];

    page.on("console", (msg) => {
      if (msg.type() === "error") consoleErrors.push(msg.text());
    });
    page.on("pageerror", (err) => pageErrors.push(err.message));
    page.on("request", (req) => {
      const url = req.url();
      if (url.includes("/v1/stats/")) {
        statsRequests.push(url);
      }
    });

    await page.setViewportSize({ width: 1280, height: 800 });
    await loginViaEmailTab(page, FREE_EMAIL);
    await expect(page.getByRole("heading", { name: /You gave/ })).toBeVisible();
    consoleErrors.length = 0;
    pageErrors.length = 0;

    // Delay the first /v1/stats/daily fetch slightly so AreaChartLoading sweep can be observed reliably
    let delayedOnce = false;
    await page.route("**/v1/stats/daily**", async (route) => {
      if (!delayedOnce) {
        delayedOnce = true;
        await new Promise((r) => setTimeout(r, 450));
      }
      await route.continue();
    });

    await page.goto("/progress");

    // Loading sweep appears while daily stats are in-flight, then disappears once ready
    await expect(page.getByTestId("area-chart-loading")).toBeVisible();
    await expect(page.getByTestId("trajectory-chart-ready")).toBeVisible({
      timeout: 15_000,
    });
    await expect(page.getByTestId("area-chart-loading")).toHaveCount(0);

    // Free UI gates + XSS literal text safety
    await expect(page.getByTestId("progress-you-gave")).toContainText("You gave");
    await expect(page.getByTestId("streak-badge")).toBeVisible();
    await expect(page.getByTestId("goal-chip-all-locked")).toBeDisabled();
    await expect(page.getByTestId("range-tab-all")).toBeDisabled();
    await expect(page.getByTestId("radar-locked-card")).toBeVisible();
    await expect(page.getByTestId("heatmap-past-years-locked")).toBeVisible();

    await expect(
      page.getByText('XSS <img src=x onerror="window.__xssTriggered=1"> Safe').first()
    ).toBeVisible();
    const xssTriggered = await page.evaluate(
      () => (window as unknown as { __xssTriggered?: unknown }).__xssTriggered
    );
    expect(xssTriggered).toBeUndefined();

    // Switch goal chip & test Heatmap rendered
    await expect(page.getByTestId("heatmap-chart-ready")).toBeVisible();
    const areaPaths = await page.locator('[data-testid="trajectory-chart-ready"] svg path').count();
    expect(areaPaths).toBeGreaterThan(0);

    await page.getByRole("button", { name: /Morning Run/ }).click();
    await expect(page.getByRole("heading", { name: "Morning Run Trajectory" })).toBeVisible();

    // Server clamp check on Free user requesting >365 days renders clamp notice cleanly
    await page.unroute("**/v1/stats/daily**");
    await page.route("**/v1/stats/daily**", async (route) => {
      const url = new URL(route.request().url());
      url.searchParams.set("from", "2024-01-01");
      url.searchParams.set("to", "2024-12-31");
      await route.continue({ url: url.toString() });
    });
    await page.getByTestId("range-tab-year").click();
    await expect(page.getByTestId("free-history-limit-notice")).toBeVisible({
      timeout: 10_000,
    });
    await page.unroute("**/v1/stats/daily**");

    // Verify ZERO premium endpoint fetches were ever fired by the web app for a Free user
    const radarCalls = statsRequests.filter((u) => u.includes("/v1/stats/radar"));
    const allGoalsDailyCalls = statsRequests.filter(
      (u) => u.includes("/v1/stats/daily") && !u.includes("goal_id=")
    );
    expect(radarCalls).toEqual([]);
    expect(allGoalsDailyCalls).toEqual([]);

    // Mobile viewport check (390x844) + collapsed Details expands 7-Day Habit Grid & Coin Ledger
    await page.setViewportSize({ width: 390, height: 844 });
    const hasOverflow = await page.evaluate(
      () => document.documentElement.scrollWidth > window.innerWidth + 1
    );
    expect(hasOverflow).toBe(false);

    const detailsToggle = page.getByTestId("progress-details-toggle");
    await expect(detailsToggle).toHaveAttribute("aria-expanded", "false");
    await expect(detailsToggle).toHaveAttribute("aria-controls", "progress-details-panel");
    await expect(page.locator("#progress-details-panel")).not.toBeVisible();
    await expect(page.getByRole("heading", { name: "7-Day Habit Grid" })).not.toBeVisible();
    await expect(page.getByRole("heading", { name: "Coin Ledger" })).not.toBeVisible();
    await detailsToggle.click();
    await expect(detailsToggle).toHaveAttribute("aria-expanded", "true");
    await expect(page.locator("#progress-details-panel")).toBeVisible();
    await expect(page.getByRole("heading", { name: "7-Day Habit Grid" })).toBeVisible();
    await expect(page.getByRole("heading", { name: "Coin Ledger" })).toBeVisible();

    expect(consoleErrors).toEqual([]);
    expect(pageErrors).toEqual([]);
  });

  test("Premium user: All-goals multi-chart, Radar (>=3 and <3), past heatmap years & reduced motion", async ({
    page,
  }) => {
    const consoleErrors: string[] = [];
    const pageErrors: string[] = [];
    page.on("console", (msg) => {
      if (msg.type() === "error") consoleErrors.push(msg.text());
    });
    page.on("pageerror", (err) => pageErrors.push(err.message));

    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.setViewportSize({ width: 1280, height: 800 });
    await loginViaEmailTab(page, PREM_EMAIL);
    await expect(page.getByRole("heading", { name: /You gave/ })).toBeVisible();
    consoleErrors.length = 0;
    pageErrors.length = 0;
    await page.getByRole("link", { name: "Progress" }).click();
    await page.waitForURL(/\/progress/);

    await expect(page.getByTestId("goal-chip-all")).toBeVisible();
    await expect(page.getByTestId("goal-chip-all")).toHaveAttribute("aria-pressed", "true");
    await expect(page.getByTestId("trajectory-chart-ready")).toBeVisible({
      timeout: 15_000,
    });
    await expect(page.getByTestId("range-tab-all")).toBeEnabled();

    // Select goal with 5 actions and verify Radar renders & identifies weakest action
    await page.getByRole("button", { name: /Build Product/ }).click();
    await expect(page.getByTestId("radar-chart-ready")).toBeVisible({ timeout: 15_000 });
    await expect(page.getByTestId("radar-weakest-action")).toContainText("Night review");

    // Switching to goal with < 3 actions shows "Add 3 actions to see your radar"
    await page.getByRole("button", { name: /Small Goal/ }).click();
    await expect(page.getByTestId("radar-insufficient-actions")).toContainText(
      "Add 3 actions to see your radar"
    );

    // Past year heatmap selector is unlocked and works
    const prevYear = new Date().getUTCFullYear() - 1;
    const prevYearBtn = page.getByTestId(`heatmap-year-${prevYear}`);
    await expect(prevYearBtn).toBeVisible();
    await prevYearBtn.click();
    await expect(page.getByTestId("heatmap-chart-ready")).toBeVisible();

    expect(consoleErrors).toEqual([]);
    expect(pageErrors).toEqual([]);
  });

  test("Admin user: All-goals, Radar and past heatmap years unlocked", async ({ page }) => {
    const consoleErrors: string[] = [];
    const pageErrors: string[] = [];
    page.on("console", (msg) => {
      if (msg.type() === "error") consoleErrors.push(msg.text());
    });
    page.on("pageerror", (err) => pageErrors.push(err.message));

    await page.setViewportSize({ width: 1280, height: 800 });
    await loginViaEmailTab(page, ADMIN_EMAIL);
    await expect(page.getByRole("heading", { name: /You gave/ })).toBeVisible();
    consoleErrors.length = 0;
    pageErrors.length = 0;
    await page.getByRole("link", { name: "Progress" }).click();
    await page.waitForURL(/\/progress/);

    await expect(page.getByTestId("goal-chip-all")).toBeVisible();
    await expect(page.getByTestId("radar-chart-ready")).toBeVisible({ timeout: 15_000 });
    const prevYear = new Date().getUTCFullYear() - 1;
    await expect(page.getByTestId(`heatmap-year-${prevYear}`)).toBeVisible();

    expect(consoleErrors).toEqual([]);
    expect(pageErrors).toEqual([]);
  });

  test("Empty state: no goals shows Add a goal link to /today, no Goals tab copy, and Details starts collapsed", async ({
    page,
  }) => {
    const consoleErrors: string[] = [];
    const pageErrors: string[] = [];
    page.on("console", (msg) => {
      if (msg.type() === "error") consoleErrors.push(msg.text());
    });
    page.on("pageerror", (err) => pageErrors.push(err.message));

    await page.setViewportSize({ width: 390, height: 844 });
    await loginViaEmailTab(page, EMPTY_EMAIL);
    await expect(page.getByRole("heading", { name: /You gave/ })).toBeVisible();
    consoleErrors.length = 0;
    pageErrors.length = 0;

    await page.getByRole("link", { name: "Progress" }).click();
    await page.waitForURL(/\/progress/);

    // Trajectory empty state copy + "Add a goal" link to /today
    const emptyState = page.getByTestId("trajectory-empty-state");
    await expect(emptyState).toBeVisible({ timeout: 15_000 });
    await expect(emptyState).toContainText("Add a goal with + Goal on the Today screen.");
    const addGoalLink = emptyState.getByRole("link", { name: "Add a goal" });
    await expect(addGoalLink).toBeVisible();
    await expect(addGoalLink).toHaveAttribute("href", "/today");

    // Details starts collapsed & contents are hidden until expanded
    const detailsToggle = page.getByTestId("progress-details-toggle");
    await expect(detailsToggle).toHaveAttribute("aria-expanded", "false");
    await expect(detailsToggle).toHaveAttribute("aria-controls", "progress-details-panel");
    await expect(page.locator("#progress-details-panel")).not.toBeVisible();
    await expect(page.getByRole("heading", { name: "7-Day Habit Grid" })).not.toBeVisible();
    await expect(page.getByRole("heading", { name: "Coin Ledger" })).not.toBeVisible();
    await expect(page.locator("body")).not.toContainText(/Goals tab/i);

    // Keyboard Enter opens Details & shows 7-Day Habit Grid and Coin Ledger
    await detailsToggle.focus();
    await page.keyboard.press("Enter");
    await expect(detailsToggle).toHaveAttribute("aria-expanded", "true");
    await expect(page.locator("#progress-details-panel")).toBeVisible();
    await expect(page.getByRole("heading", { name: "7-Day Habit Grid" })).toBeVisible();
    await expect(page.getByRole("heading", { name: "Coin Ledger" })).toBeVisible();
    const gridEmpty = page.getByTestId("habit-grid-empty-state");
    await expect(gridEmpty).toBeVisible({ timeout: 10_000 });
    await expect(gridEmpty).toContainText("Add a goal with + Goal on the Today screen.");
    await expect(gridEmpty.getByRole("link", { name: "Add a goal" })).toHaveAttribute(
      "href",
      "/today"
    );
    await expect(page.locator("body")).not.toContainText(/Goals tab/i);

    // Clicking "Add a goal" navigates to /today
    await addGoalLink.click();
    await page.waitForURL(/\/today/);

    expect(consoleErrors).toEqual([]);
    expect(pageErrors).toEqual([]);
  });
});
