import { describe, it } from "node:test";
import assert from "node:assert/strict";
import {
  buildShareCardModel,
  computeNextStamp,
  formatDayCompleteAnnouncement,
  formatShareCardPreviewAlt,
  isCourseDayMinutes,
  shouldShowWelcomeBackBanner,
  STAMP_MILESTONES,
  type ShareCardInput,
} from "./day-complete-model.ts";

describe("buildShareCardModel privacy & formatting", () => {
  it("accepts only dayNumber, streak, optional goalNames, and optional coins", () => {
    const model = buildShareCardModel({
      dayNumber: 14,
      streak: 7,
      goalNames: ["  Morning Run  ", "Read Every Day With Deep Focus Beyond Limit"],
      coins: 45,
    });

    assert.equal(model.dayNumber, 14);
    assert.equal(model.headline, "Day 14");
    assert.equal(model.tagline, "1° on course");
    assert.equal(model.streak, 7);
    assert.equal(model.coins, 45);
    assert.equal(model.footer, "1degree.fit");
    assert.deepEqual(Object.keys(model).sort(), [
      "coins",
      "dayNumber",
      "extraGoalsCount",
      "footer",
      "goalNames",
      "headline",
      "streak",
      "tagline",
    ]);
    assert.equal(model.goalNames[0], "Morning Run");
    assert.ok(model.goalNames[1].length <= 28);
  });

  it("omits streak when 0 and caps visible goals at 4 with extra count", () => {
    const model = buildShareCardModel({
      dayNumber: 1,
      streak: 0,
      goalNames: ["G1", "G2", "G3", "G4", "G5", "G6"],
    });
    assert.equal(model.streak, null);
    assert.equal(model.coins, null);
    assert.deepEqual(model.goalNames, ["G1", "G2", "G3", "G4"]);
    assert.equal(model.extraGoalsCount, 2);
  });

  it("refuses any forbidden personal or habit/trigger fields at runtime", () => {
    const forbiddenCases: Record<string, unknown>[] = [
      { dayNumber: 3, streak: 3, email: "pilot@example.com" },
      { dayNumber: 3, streak: 3, name: "Secret Name" },
      { dayNumber: 3, streak: 3, full_name: "Secret Pilot" },
      { dayNumber: 3, streak: 3, avatar: "https://example.com/a.png" },
      { dayNumber: 3, streak: 3, avatar_url: "https://example.com/a.png" },
      { dayNumber: 3, streak: 3, habitTitles: ["Read"] },
      { dayNumber: 3, streak: 3, triggerData: "stress at 5pm" },
      { dayNumber: 3, streak: 3, notes: "private trigger" },
    ];

    for (const payload of forbiddenCases) {
      assert.throws(
        () => buildShareCardModel(payload as unknown as ShareCardInput),
        /Disallowed share card input field/
      );
    }
  });
});

describe("computeNextStamp milestone math", () => {
  it("computes next milestone and remaining days across boundaries", () => {
    assert.deepEqual(computeNextStamp(0), { nextStampDay: 1, daysToNextStamp: 1 });
    assert.deepEqual(computeNextStamp(1), { nextStampDay: 7, daysToNextStamp: 6 });
    assert.deepEqual(computeNextStamp(6), { nextStampDay: 7, daysToNextStamp: 1 });
    assert.deepEqual(computeNextStamp(7), { nextStampDay: 14, daysToNextStamp: 7 });
    assert.deepEqual(computeNextStamp(29), { nextStampDay: 30, daysToNextStamp: 1 });
    assert.deepEqual(computeNextStamp(364), { nextStampDay: 365, daysToNextStamp: 1 });
    assert.deepEqual(computeNextStamp(365), { nextStampDay: null, daysToNextStamp: null });
    assert.deepEqual(computeNextStamp(500), { nextStampDay: null, daysToNextStamp: null });
    assert.deepEqual(computeNextStamp(-5), { nextStampDay: 1, daysToNextStamp: 1 });
    assert.equal(STAMP_MILESTONES[STAMP_MILESTONES.length - 1], 365);
  });
});

describe("Day N course-day & announcement edge cases", () => {
  it("matches streak course-day 50% planned-minutes threshold", () => {
    assert.equal(isCourseDayMinutes(0, 0), false);
    assert.equal(isCourseDayMinutes(30, 14), false);
    assert.equal(isCourseDayMinutes(30, 15), true);
    assert.equal(isCourseDayMinutes(15, 7), false);
    assert.equal(isCourseDayMinutes(15, 8), true);
  });

  it("shows welcome-back only after a planned day with 0 done minutes", () => {
    assert.equal(shouldShowWelcomeBackBanner(0, 0), false);
    assert.equal(shouldShowWelcomeBackBanner(20, 0), true);
    assert.equal(shouldShowWelcomeBackBanner(20, 5), false);
  });

  it("formats live announcement and share preview alt text", () => {
    assert.equal(formatDayCompleteAnnouncement(7, 3, 3), "Day 7 complete. 3 of 3 habits.");
    assert.equal(formatDayCompleteAnnouncement(0, 1, 1), "Day 1 complete. 1 of 1 habits.");
    assert.equal(formatShareCardPreviewAlt(12, 4), "Share card preview: Day 12, streak 4");
  });
});
