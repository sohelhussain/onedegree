import { expect, type Page } from "@playwright/test";

/**
 * Waits for any active Sonner toast notifications to clear so clicks on top
 * chrome controls do not race with toast animations.
 */
export async function waitForToastsGone(page: Page): Promise<void> {
  await expect(page.locator("[data-sonner-toast]")).toHaveCount(0, {
    timeout: 10_000,
  });
}

/**
 * Opens the top-bar account sheet after ensuring active Sonner toasts have cleared.
 */
export async function openAvatarSheet(page: Page): Promise<void> {
  await waitForToastsGone(page);
  await page.getByTestId("avatar-sheet-trigger").click();
}
