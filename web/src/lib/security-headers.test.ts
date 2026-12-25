import assert from "node:assert/strict";
import { describe, it } from "node:test";
import {
  buildNextHeaderRules,
  matchCloudflareHeaders,
  parseCloudflareHeaders,
  renderCloudflareHeaders,
  resolveApiOrigin,
} from "./security-headers.mjs";

describe("security-headers single source & Cloudflare _headers parity", () => {
  it("fails STATIC_EXPORT=1 build when NEXT_PUBLIC_API_URL is missing or non-https", () => {
    assert.throws(() => resolveApiOrigin("", true), /requires NEXT_PUBLIC_API_URL/);
    assert.throws(() => resolveApiOrigin(undefined, true), /requires NEXT_PUBLIC_API_URL/);
    assert.throws(() => resolveApiOrigin("http://api.example.test/v1", true), /requires an https/);
    assert.throws(() => resolveApiOrigin("http://localhost:8080/v1", true), /requires an https/);
    assert.equal(
      resolveApiOrigin("https://api.staging.1degree.fit/v1", true),
      "https://api.staging.1degree.fit"
    );
  });

  it("matches production Next.js headers and overrides Referrer-Policy cleanly via detach", () => {
    const origin = "https://api-staging.example.test";
    const nextRules = buildNextHeaderRules(false, origin);
    const cfText = renderCloudflareHeaders(origin);
    const parsed = parseCloudflareHeaders(cfText);

    const nextBase = Object.fromEntries(nextRules[0].headers.map((h) => [h.key, h.value]));
    const loginHeaders: Record<string, string> = matchCloudflareHeaders("/login", parsed);

    assert.equal(loginHeaders["Content-Security-Policy"], nextBase["Content-Security-Policy"]);
    assert.equal(loginHeaders["X-Content-Type-Options"], "nosniff");
    assert.equal(loginHeaders["Referrer-Policy"], "strict-origin-when-cross-origin");
    assert.equal(loginHeaders["X-Frame-Options"], "DENY");
    assert.equal(loginHeaders["Permissions-Policy"], nextBase["Permissions-Policy"]);
    assert.equal(loginHeaders["Cross-Origin-Opener-Policy"], "same-origin-allow-popups");
    assert.equal(loginHeaders["Cache-Control"], "no-store, max-age=0");
    assert.ok(loginHeaders["Content-Security-Policy"].includes(`connect-src 'self' ${origin}`));
    assert.ok(!loginHeaders["Content-Security-Policy"].includes("'unsafe-eval'"));

    const verifyHeaders: Record<string, string> = matchCloudflareHeaders("/verify-email", parsed);
    assert.equal(verifyHeaders["Referrer-Policy"], "no-referrer");

    const resetHeaders: Record<string, string> = matchCloudflareHeaders("/reset-password", parsed);
    assert.equal(resetHeaders["Referrer-Policy"], "no-referrer");

    const assetHeaders: Record<string, string> = matchCloudflareHeaders(
      "/_next/static/chunks/main.js",
      parsed
    );
    assert.equal(assetHeaders["Cache-Control"], "public, max-age=31536000, immutable");
  });
});
