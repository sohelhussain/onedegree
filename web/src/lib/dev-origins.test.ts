import { describe, it } from "node:test";
import assert from "node:assert/strict";
import { resolveAllowedDevOrigins } from "./dev-origins.ts";

describe("resolveAllowedDevOrigins", () => {
  it("returns undefined when DEV_LAN_HOST is unset or blank", () => {
    assert.equal(resolveAllowedDevOrigins("development", undefined), undefined);
    assert.equal(resolveAllowedDevOrigins("development", ""), undefined);
    assert.equal(resolveAllowedDevOrigins("development", "   "), undefined);
  });

  it("returns exact host array in development when DEV_LAN_HOST is set", () => {
    assert.deepEqual(resolveAllowedDevOrigins("development", "192.0.2.42"), [
      "192.0.2.42",
    ]);
    assert.deepEqual(resolveAllowedDevOrigins("development", "  198.51.100.7  "), [
      "198.51.100.7",
    ]);
  });

  it("returns undefined outside development", () => {
    assert.equal(resolveAllowedDevOrigins("production", "192.0.2.42"), undefined);
    assert.equal(resolveAllowedDevOrigins("test", "192.0.2.42"), undefined);
    assert.equal(resolveAllowedDevOrigins(undefined, "192.0.2.42"), undefined);
  });

  it("rejects wildcards, schemes, and paths", () => {
    assert.equal(resolveAllowedDevOrigins("development", "*"), undefined);
    assert.equal(resolveAllowedDevOrigins("development", "*.local"), undefined);
    assert.equal(
      resolveAllowedDevOrigins("development", "http://192.0.2.42:3000"),
      undefined
    );
    assert.equal(resolveAllowedDevOrigins("development", "192.0.2.42/foo"), undefined);
  });
});
