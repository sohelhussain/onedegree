# Web Hosting Decision Memo & Deployment Runbook

**Spike Branch:** `spike/static-export` (Issue `#96`, Refs `#9`)  
**Decision Date:** `2026-12-17`

---

## 1. Executive Verdict

**Recommendation:** Use **Cloudflare Pages (Static Export via `STATIC_EXPORT=1`)** for 1degree v1.0 web hosting.

The spike proved that all 12 application/auth routes plus `404` export cleanly to plain static HTML/CSS/JS (`2.51 MiB` across `117` files) behind an opt-in `STATIC_EXPORT=1` build flag without changing normal `pnpm dev` or `next start` behavior. Security headers, strict production CSP (`connect-src` from build-time `NEXT_PUBLIC_API_URL`, zero `'unsafe-eval'`), `/verify-email` + `/reset-password` `Referrer-Policy: no-referrer`, immutable `/_next/static/*` caching, and `no-store` HTML headers are generated into `out/_headers` from a single source of truth ([`web/src/lib/security-headers.mjs`](../web/src/lib/security-headers.mjs)).

---

## 2. Static Export Spike Findings (`STATIC_EXPORT=1`)

### Build Compatibility & Errors Encountered
- **`cacheComponents` vs `output: "export"`:** With `cacheComponents: true` enabled alongside `output: "export"`, Next.js `16.4.6` fails with `Error: Invariant: PPR cannot be enabled in export mode`.
- **`export const instant = false`:** When `cacheComponents` is disabled for `output: "export"`, Next.js `16.4.6` fails with 6 errors (`Route segment config "instant" requires nextConfig.cacheComponents to be enabled`) in `(app)/layout.tsx`, `(app)/today/page.tsx`, `(app)/progress/page.tsx`, `(app)/pro/page.tsx`, `(app)/goals/page.tsx`, and `(app)/rewards/page.tsx`.
- **Solution behind `STATIC_EXPORT=1`:** [`web/scripts/build-web.mjs`](../web/scripts/build-web.mjs) leaves `pnpm dev` and normal `pnpm build` completely untouched when `STATIC_EXPORT` is unset. When `STATIC_EXPORT=1`, it validates `NEXT_PUBLIC_API_URL` is `https://` (unless test-only `STATIC_EXPORT_LOCAL_TEST_API=1` allows `http://localhost`/`127.0.0.1`), stages an ephemeral copy stripping `export const instant = false;`, builds `out/`, and writes `out/_headers` + `out/_redirects` from `security-headers.mjs`.

### Page-by-Page Export Matrix (`15/15` static routes)

| Route | Export Status | Output Artifact | Runtime / Redirect Handling |
| --- | --- | --- | --- |
| `/` | Exports (`○ Static`) | `index.html` | Client `AuthProvider` routes to `/today` or `/login` |
| `/login` | Exports (`○ Static`) | `login.html` | Client Google GSI + email login; `?next=` via `useSearchParams` (`Suspense`) |
| `/register` | Exports (`○ Static`) | `register.html` | Client email registration |
| `/check-email` | Exports (`○ Static`) | `check-email.html` | Reads `?email=` on client via `useSearchParams` (`Suspense`) |
| `/verify-email` | Exports (`○ Static`) | `verify-email.html` | Reads `?token=` on client via `useSearchParams`, strips query via `history.replaceState`; sends `Referrer-Policy: no-referrer` |
| `/forgot-password` | Exports (`○ Static`) | `forgot-password.html` | Client form |
| `/reset-password` | Exports (`○ Static`) | `reset-password.html` | Reads `?token=` on client via `useSearchParams`, strips query via `history.replaceState`; sends `Referrer-Policy: no-referrer` |
| `/today` | Exports (`○ Static`) | `today.html` | Client-guarded (`RouteGuard`); `Cache-Control: no-store, max-age=0` |
| `/progress` | Exports (`○ Static`) | `progress.html` | Client-guarded (`RouteGuard`); `Cache-Control: no-store, max-age=0` |
| `/pro` | Exports (`○ Static`) | `pro.html` | Client-guarded (`RouteGuard`); `Cache-Control: no-store, max-age=0` |
| `/goals` | Exports (`○ Static`) | `goals.html` + `_redirects` | Host redirect `/goals /today 308` in `out/_redirects` |
| `/rewards` | Exports (`○ Static`) | `rewards.html` + `_redirects` | Host redirect `/rewards /today 308` in `out/_redirects` |
| `/_not-found` | Exports (`○ Static`) | `404.html` | Served with HTTP `404` for unknown routes |

### Playwright Verification Against `web/scripts/serve-static.mjs` (`out/_headers` + `out/_redirects` active)
- **Chromium:** `22/22` specs passed (after setting `NEXT_PUBLIC_GOOGLE_CLIENT_ID=ci-fake-...` in runner env matching the build, and `1/1` isolated pass on `today.spec.ts:585` after prior suite login rate-limit cooldown): auth/Honest Boot, email signup/verification/reset, Today (tear, countdown, to-dos), rewards, progress charts, day-complete + PNG share card, and `csp.spec.ts` (`PW_EXPECT_PROD_CSP=1`).
- **WebKit (`caffeinate -di`):** `21/22` specs passed (`csp.spec.ts`, day-complete, progress, rewards, todos, today all passed). Only `auth-and-shell.spec.ts:480` failed in WebKit due to an in-flight `/v1/auth/refresh` fetch abort race when `page.goto("/rewards")` immediately followed `HTTP 308 /goals -> /today` before `AuthProvider` settled.

### User-Visible Static Host Behavior & Cloudflare Pages Rules
- **First paint & RouteGuard flash:** `today.html` (`12.4 KiB`), `progress.html`, and `pro.html` pre-render only the dark `#090b10` shell and `"Loading session"` spinner — zero user or habit data exists in any static HTML file, and `Honest Boot` confirmed zero protected content flash before auth redirects to `/login`.
- **History navigation & token hygiene:** Back button after logout keeps users on `/login`; `verify-email` and `reset-password` strip `?token=` from browser history on mount and emit `Referrer-Policy: no-referrer` (using Cloudflare `_headers` `! Referrer-Policy` detach syntax).
- **Deep-link refresh & 404 behavior:** Cloudflare Pages enables Pretty URLs (`https://developers.cloudflare.com/pages/configuration/serving-pages/`). Refreshing `/progress` or `/verify-email?token=abc` directly serves `progress.html` or `verify-email.html` (`200 OK`) — no SPA catch-all rewrite is needed for existing routes. Because `out/404.html` is present, unmatched paths return HTTP `404` with `404.html` rather than falling back to `index.html`. Any future parameterized route (`/share/<id>`) must either use query strings (`/share?id=...`) or move off plain static export.

---

## 3. Bundle Size Report (`STATIC_EXPORT=1`)

Measured on `web/out/` built with `STATIC_EXPORT=1`:
- **Total export size:** `2,626,723` bytes (`2.51 MiB`) across `117` files (`25 MiB` max single asset limit on Cloudflare Pages is easily met).
- **Heaviest files:**
  - `sounds/alarm.mp3`: `501.2 KiB`
  - `_next/static/chunks/2vrm3ud96xi5l.js`: `253.7 KiB` (Progress page + Bklit charts + Motion)
  - `_next/static/chunks/06un6kwgfxv1p.js`: `222.7 KiB` (`react-dom`)
  - `_next/static/chunks/3qggzck_7l4a_.js`: `175.1 KiB` (`motion`)
  - `_next/static/chunks/03aqsya348mhh.js`: `156.9 KiB` (shared app runtime)
  - `_next/static/chunks/0cz1d0mv5g_q7.js`: `110.0 KiB` (shared app code)
  - `_next/static/chunks/00cb0-4l9dow-.js`: `99.5 KiB` (Progress page + Motion)
  - `_next/static/chunks/0wlqa8vqx_uta.css`: `92.6 KiB` (compiled Tailwind + chart CSS)
- **Bklit charts impact:** Bklit/Recharts code sits primarily in route-split `/progress` chunks (`253.7 KiB` + `99.5 KiB` + `39.2 KiB` raw minified), so `/login` and `/today` do not download Bklit chart bundles on initial load.

---

## 4. Web Hosting Comparison

All pricing and limit figures checked `2026-12-17`:

| Criteria | (a) Cloudflare Pages Static Export | (b) Cloudflare Workers + `@opennextjs/cloudflare` | (c) Next.js Docker (`next start`) on API Host |
| --- | --- | --- | --- |
| **Works with current app?** | Yes (`STATIC_EXPORT=1`, `22/22` Chromium, `21/22` WebKit, `0` new deps) | Requires upgrading `next` (`16.4.6` -> `>=16.5.2` for `@opennextjs/cloudflare@1.21.1` `2026-12-16`) or pinning `1.20.19` (`2026-11-25`) + adding `wrangler` | Yes (`next start` already tested in CI `e2e` and `webkit`) |
| **What breaks / limits** | No Next SSR/RSC runtime; no `next.config.ts` `headers()` runtime (uses `_headers`); future dynamic URLs like `#77` need query params or adapter migration | `workerd` Node compat edge cases (`nodejs_compat`), `cacheComponents` needs explicit Workers validation | No edge HTML caching unless CDN-fronted; competes with single-instance API memory |
| **Cost** | **Free (`$0/mo`):** unlimited static requests & bandwidth, `500` builds/mo, `1` concurrent build, `20,000` files, `25 MiB`/file ([Cloudflare Pages Limits](https://developers.cloudflare.com/pages/platform/limits/)) | **Free:** `100,000` Worker req/day (`10 ms` CPU); **Paid:** `$5 USD/mo` (`10M` req + `30M` CPU ms, static assets free) ([Cloudflare Workers Pricing](https://developers.cloudflare.com/workers/platform/pricing/)) | Shares API Machine (`shared-cpu-1x` `512MB`: `$3.69/mo`; extra `256MB` container: `$2.19/mo`) ([Fly.io Pricing](https://fly.io/docs/about/pricing/)) |
| **Operational burden** | Very low — zero server patching or scaling; automatic preview deployments | Medium — adapter upgrades tied to Next.js minor versions | Higher — Node container maintenance + coupling web & API restarts |

---

## 5. Cloudflare Pages Configuration (Exact Settings)

- **Framework preset:** None (`Next.js (Static HTML Export)` equivalent)
- **Root directory:** `web`
- **Build command:** `STATIC_EXPORT=1 pnpm build`
- **Build output directory:** `out`
- **Node version env var:** `NODE_VERSION=24`
- **Required build environment variables (Production / Staging separate):**
  - `STATIC_EXPORT=1`
  - `NEXT_PUBLIC_API_URL=https://api-staging.1degree.fit/v1` (or `https://api.1degree.fit/v1`)
  - `NEXT_PUBLIC_GOOGLE_CLIENT_ID=<env-specific-google-oauth-client-id>`
  - `NEXT_PUBLIC_ENABLE_EMAIL_AUTH=false` (until Resend domain verification `#42` sets `RESEND_DOMAIN_VERIFIED=true`)
- **Custom domain:** `staging.1degree.fit` (Staging) / `1degree.fit` (Production) — must share registrable domain with `NEXT_PUBLIC_API_URL`.
- **Headers & Redirects:** Generated automatically into `web/out/_headers` and `web/out/_redirects` by `web/scripts/build-web.mjs`. Enable HSTS in Cloudflare SSL/TLS Edge Certificates only after HTTPS custom domains work cleanly (start with short `max-age`).

---

## 6. API Host Runbook — Fly.io Singapore (`sin`), Single Instance

Steps requiring your personal account, billing, secret generation, or DNS control are marked `[YOU]`:

1. **[YOU]** Create/verify your Fly.io account, add payment method, and install/authenticate `flyctl` (`fly auth login`).
2. **[YOU]** Provision separate Neon database branches (`staging` and `production`), separate Google Cloud OAuth clients (`#43`), separate Resend API keys, and generate separate 32+ byte `JWT_SECRET` values (`openssl rand -hex 32`).
3. Create the app pinned to Singapore (`sin`) without deploying yet:
   ```sh
   fly apps create onedegree-api-staging --org personal
   ```
4. Add a minimal `fly.toml` pointing to `api/Dockerfile` (build context repo root) in primary region `sin`, port `8080`, `min_machines_running = 1`, HTTP check `/health`.
5. **[YOU]** Set API secrets and config (never commit to git):
   ```sh
   ./scripts/check-prod-env.sh <local-verified-staging-env-file-kept-outside-git>
   fly secrets set -a onedegree-api-staging \
     APP_ENV=staging HOST=0.0.0.0 PORT=8080 \
     DATABASE_URL="<neon-staging-url>" \
     CORS_ORIGIN="https://staging.1degree.fit" \
     WEB_BASE_URL="https://staging.1degree.fit" \
     JWT_SECRET="<staging-secret>" \
     JWT_ACCESS_EXPIRATION_SECS=900 JWT_REFRESH_EXPIRATION_SECS=2592000 \
     GOOGLE_CLIENT_ID="<staging-google-client-id>" \
     ADMIN_EMAILS="" MAILER=resend \
     RESEND_API_KEY="<staging-resend-key>" \
     MAIL_FROM="noreply@staging.1degree.fit" \
     TRUST_PROXY_HEADERS=true TRUSTED_PROXY_HOPS=2 TRUST_CLIENT_IP_HEADER="cf-connecting-ip"
   ```
6. Deploy with **explicit single-instance migration first** (per [`docs/DEPLOYMENT.md`](DEPLOYMENT.md)):
   - Run one-off release command / machine `<image>:<tag> migrate` first (`fly deploy --ha=false --release-command "/usr/local/bin/api migrate"` or `fly machine run ... -- /usr/local/bin/api migrate`).
   - Enforce **exactly 1 instance** (`fly scale count 1 -a onedegree-api-staging --region sin` and `--ha=false` so autoscaling cannot split the in-memory `RateLimiter`).
7. **[YOU]** Point Cloudflare DNS `api-staging.1degree.fit` (and `api.1degree.fit` for production) to the Fly app IP/CNAME (`fly certs add api-staging.1degree.fit`), verify TLS + Cloudflare proxy hops (`TRUSTED_PROXY_HOPS`), then configure Cloudflare Pages custom domain `staging.1degree.fit`.
8. Verify with credential-free smoke checks:
   ```sh
   ./scripts/smoke.sh https://api-staging.1degree.fit https://staging.1degree.fit
   ```
