# 1degree Deployment & Production Readiness Guide

Host-neutral runbook and checklist for packaging the Axum API (`api/Dockerfile`), deploying staging/production environments, running backup/rollback drills, and preparing the Cloudflare web build + PWA (`#8`). For Fly.io Singapore (`sin`) + Cloudflare Pages staging steps, see [`docs/STAGING_RUNBOOK.md`](STAGING_RUNBOOK.md) and [`fly.toml`](../fly.toml).

---

## 1. API Container & Migration Safety

### Container Design (`api/Dockerfile` & `.dockerignore`)
- **Builder stage:** `rust:1.100.1-bookworm` (matching [`rust-toolchain.toml`](../rust-toolchain.toml)), pinned by SHA256 digest. Compiles offline with `SQLX_OFFLINE=true` and `cargo build --release --locked --bin api`.
- **Runtime stage:** `gcr.io/distroless/cc-debian12:nonroot`, pinned by SHA256 digest, running as `nonroot:nonroot` (`UID/GID 65532`) with zero shell tools (`sh`, `curl`, `apt` absent) and compatible with `--read-only` root filesystems.
- **Embedded migrations:** `sqlx::migrate!("./migrations")` embeds all SQL files directly into `/usr/local/bin/api` at compile time. `api/Dockerfile` also copies `api/migrations` into `/app/migrations` as read-only operational reference.
- **Build context exclusions (`.dockerignore`):** Excludes `.git`, all `.env` / `.env.*` / `.neon` / key files, `web/`, `docs/`, `scripts/`, and build caches so no local secrets or VCS history ever enter the image context.
- **Bind address (`HOST` & `PORT`):** Locally the API defaults to loopback `HOST=127.0.0.1` (`make dev-lan` explicitly sets `HOST=0.0.0.0`). Inside `api/Dockerfile`, `HOST=0.0.0.0` and `PORT=8080` are set by default so any container orchestrator can inject `PORT` and route traffic.
- **Health check & graceful shutdown:** `HEALTHCHECK` runs `["/usr/local/bin/api", "healthcheck"]` against `http://127.0.0.1:$PORT/health`. On `SIGTERM` or `SIGINT`, the server stops accepting new connections, waits for in-flight HTTP requests to complete, and closes the PostgreSQL connection pool before exiting.

### Safest First-Deployment & Migration Order
In `APP_ENV=staging` or `APP_ENV=production`, the server **never runs migrations automatically at startup** and refuses to boot if `_sqlx_migrations` is missing or any embedded migration is pending (`development`, `local`, and `test` retain automatic startup migrations).

Run migrations as an explicit one-off step before shifting/starting traffic:
1. Run one-off migration task using the new image:
   ```sh
   docker run --rm --env-file <runtime-env> <image>:<tag> migrate
   ```
2. Confirm exit code `0` (`Database migrations applied successfully.`).
3. Start or roll the API service container (no arguments). At startup it executes `ensure_no_pending_migrations` and exits non-zero if any migration was skipped.
4. Run `scripts/smoke.sh <api-base-url> <web-base-url>`.

---

## 2. Environment Variable Reference

Validate any environment or env file without printing values via:
```sh
./scripts/check-prod-env.sh [path/to/env-file]
```

| Variable | Required in Staging & Prod | Example (Non-Secret) | Where Set | Who Sets It |
| --- | --- | --- | --- | --- |
| `APP_ENV` | Yes (`staging` / `production`) | `staging` or `production` | API host env | Operator |
| `PORT` | Yes (default `8080`) | `8080` | API host env | Host / Operator |
| `HOST` | Yes (`0.0.0.0` in container) | `0.0.0.0` | API host env / Dockerfile | Host / Operator |
| `DATABASE_URL` | Yes | `postgres://app@ep-prod.region.aws.neon.tech/onedegree?sslmode=require` | API secret store | Operator |
| `CORS_ORIGIN` | Yes (`https://`, exact web origin) | `https://1degree.fit` | API host env | Operator |
| `WEB_BASE_URL` | Yes (`https://`) | `https://1degree.fit` | API host env | Operator |
| `JWT_SECRET` | Yes (>= 32 bytes, unique random) | `<32+-byte-random-hex-from-openssl>` | API secret store | Operator |
| `JWT_ACCESS_EXPIRATION_SECS` | Yes (default `900`) | `900` | API host env | Operator |
| `JWT_REFRESH_EXPIRATION_SECS` | Yes (default `2592000`) | `2592000` | API host env | Operator |
| `GOOGLE_CLIENT_ID` | Yes | `12345-abc.apps.googleusercontent.com` | API host env | Operator |
| `ADMIN_EMAILS` | Yes (must be set; empty allowed) | `""` or `ops@1degree.fit` | API host env | Operator |
| `MAILER` | Yes (must be `resend`) | `resend` | API host env | Operator |
| `RESEND_API_KEY` | Yes | `<resend-api-key-in-host-secret-store>` | API secret store | Operator |
| `MAIL_FROM` | Yes | `noreply@1degree.fit` | API host env | Operator |
| `TRUST_PROXY_HEADERS` | Yes (`true` behind proxy, else `false`) | `true` | API host env | Operator |
| `TRUSTED_PROXY_HOPS` | Yes (`1..=16`, verify on staging) | `1` (or `2` with Cloudflare + host proxy) | API host env | Operator |
| `TRUST_CLIENT_IP_HEADER` | Optional (edge header if guaranteed by proxy) | `cf-connecting-ip` | API host env | Operator |
| `DEV_DB_HOST_ALLOWLIST` | **Must be UNSET** | *(unset)* | Not set in staging/prod | Operator |
| `NEXT_PUBLIC_API_URL` | Yes (`https://`, shares registrable domain with `WEB_BASE_URL`) | `https://api.1degree.fit/v1` | Web build env (CI / Cloudflare) | Operator |
| `NEXT_PUBLIC_GOOGLE_CLIENT_ID` | Yes (must match `GOOGLE_CLIENT_ID`) | `12345-abc.apps.googleusercontent.com` | Web build env (CI / Cloudflare) | Operator |
| `NEXT_PUBLIC_ENABLE_EMAIL_AUTH` | Yes (`false` unless `RESEND_DOMAIN_VERIFIED=true`) | `false` | Web build env (CI / Cloudflare) | Operator |

### Staging vs Production Isolation Rules
- **Separate Neon branches:** Never share database credentials or branches across `dev`, `staging`, and `production`.
- **Separate Google Cloud projects & OAuth clients:** Staging uses its own OAuth consent/client ID bound only to staging origins; production uses its own Google Cloud project (`#43`).
- **Separate `JWT_SECRET` values:** Generate distinct high-entropy keys per environment (`openssl rand -hex 32`) so a staging leak cannot forge production tokens.
- **Separate Resend API keys & senders:** Use scoped staging vs production Resend keys; keep `NEXT_PUBLIC_ENABLE_EMAIL_AUTH=false` until Resend SPF/DKIM/DMARC verification (`#42`) is confirmed (`RESEND_DOMAIN_VERIFIED=true`).
- **Cookie registrable-domain rule:** Refresh tokens use `HttpOnly; Path=/v1/auth; SameSite=Lax; Secure`. `WEB_BASE_URL` and `NEXT_PUBLIC_API_URL` must both be `https://` and share a registrable domain (for example `1degree.fit` + `api.1degree.fit`, or `staging.1degree.fit` + `api-staging.1degree.fit`) so browsers send the `SameSite=Lax` cookie reliably.
- **Reverse-proxy rule:** When `TRUST_PROXY_HEADERS=true`, lock API ingress so direct public internet traffic cannot bypass the edge proxy, and verify `TRUSTED_PROXY_HOPS` / `TRUST_CLIENT_IP_HEADER` live on staging. Enable HSTS only at Cloudflare once HTTPS custom domains work cleanly (start with a short `max-age`).

### Single API Instance Rule (In-Memory Rate Limiter)
`RateLimiter` stores request counters in process memory inside each API instance. Running multiple API replicas splits rate-limit buckets and allows bypass across replicas.

**Enforce exactly 1 running API instance** on your generic container host until [#72](https://github.com/sohelhussain/onedegree/issues/72) moves rate limiting to Redis or PostgreSQL:
- **Docker / Compose:** `replicas: 1` (single container).
- **Fly.io:** `fly scale count 1` (and disable multi-machine autostart/autoscaling above 1).
- **Railway:** Service Settings -> Replicas = `1`.
- **Cloud Run / ECS / Kubernetes:** Set `min_instances = 1` and `max_instances = 1` (or `replicas: 1`, `maxSurge: 0` with `Recreate` or brief drain).

---

## 3. Backup & Restore Drill (Neon PITR)

Neon retains write-ahead logs for point-in-time recovery (PITR). Run this drill against a non-destructive branch before launch and periodically afterward (`#96`/`Run a Neon backup restore drill`):

1. **Record baseline:** From the source Neon branch, query current counts for core tables (`users`, `goals`, `actions`, `action_logs`, `reward_redemptions`) or note the target UTC timestamp `T` before a test write.
2. **Create a PITR branch:** In the Neon Console (or `neonctl branches create`), create temporary branch `drill-restore-YYYYMMDD` branched from `main` (or `staging`) at timestamp `T`.
3. **Verify row counts (read-only):** Connect a read-only `psql` session to the drill branch's connection string and verify row counts match expectations at timestamp `T` (never point CI or staging traffic at the drill branch).
4. **Verify latest migration:** Run `SELECT version, success FROM _sqlx_migrations ORDER BY version DESC LIMIT 5;` and confirm all expected migrations show `success = true`.
5. **Delete temporary branch:** Delete `drill-restore-YYYYMMDD` immediately after verification so compute/storage are reclaimed and credentials expire.

### Drill Record Template
```markdown
- Date (UTC): YYYY-MM-DD HH:MM UTC
- Operator: <name>
- Source branch & target PITR timestamp: <branch> @ <timestamp>
- Drill branch name: drill-restore-YYYYMMDD (deleted: yes/no)
- Row counts verified (users / goals / actions / action_logs / reward_redemptions): <counts>
- Outcome & elapsed time: PASS / FAIL (<N> min)
- Follow-ups: <notes>
```

---

## 4. Rollback Plan

### Redeploying the Previous Image Tag
1. Deploy by immutable version tag or SHA256 digest (never mutable `:latest`).
2. Re-point the host deployment to the previous known-good `<image>:<prev-tag>` and wait for `/health` (`200`).
3. Re-run `./scripts/smoke.sh <api-base-url> <web-base-url>`.

### Database Migration Policy (Forward-Fix + Expand/Contract)
- **Never run destructive `DOWN` migrations against production:** Automatic rollback scripts risk data loss (`DROP COLUMN`/`DROP TABLE`). Use **forward-fix** migrations to repair forward compatibility instead.
- **Expand and contract pattern:**
  1. **Expand:** Add new columns nullable (or with safe defaults) and add new tables/indexes without removing or renaming existing columns.
  2. **Deploy dual-compatible app code:** Deploy code that works with both old and new schema shapes while backfilling data.
  3. **Contract (later PR):** Only after the new app release is stable and no rollback to the prior image is needed, drop deprecated columns/constraints in a separate migration.

### When to Roll Back (Decision List)
Roll back the API container immediately if any of the following persist for > 2 minutes after deploy:
- `/health` fails health checks or fails startup migration check.
- Sustained `5xx` rate > 1% on core auth or habit routes (`/v1/auth/*`, `/v1/home`, `/v1/actions/*/tick`).
- Refresh/login cookie failures (`Secure`, `SameSite`, CORS headers missing or mismatched on `OPTIONS`/`POST`).
- Elevated database query latency or connection pool exhaustion (`acquire_timeout`).
- Any exposed debug/Swagger route (`/v1/swagger-ui/`, `/v1/api-docs/openapi.json` returning anything other than `404`).

---

## 5. Smoke Test (`scripts/smoke.sh`)

Run with zero credentials after deploying staging or production:
```sh
./scripts/smoke.sh https://api-staging.1degree.fit https://staging.1degree.fit
```
Verifies `/health`, API security headers (`X-Content-Type-Options`, `X-Frame-Options`, `Referrer-Policy`, `Cross-Origin-Resource-Policy`), CORS preflight acceptance for the web origin and rejection for a foreign origin, `404` on Swagger UI & OpenAPI JSON, `Content-Security-Policy` without `'unsafe-eval'` on `/login`, `Secure` + `HttpOnly` auth cookies, and `401` on unauthenticated `/v1/me`.

---

## 6. Web Build for Cloudflare (Analysis Only — No Adapter Installed Yet)

### Version Check (`next@16.4.6`)
Verified from `web/package.json` and the npm registry (`2026-12-16`):
- Installed Next.js version: `16.4.6`.
- `@opennextjs/cloudflare@1.21.1` (published `2026-12-16`): declares `peerDependencies.next = ">=15.5.31 <16 || >=16.5.2"` — **`16.4.6` is NOT compatible with `1.21.1`** without first upgrading `next` to `>=16.5.2`.
- `@opennextjs/cloudflare@1.20.19` (published `2026-11-25`, >14 days old) and `1.20.20` (`2026-12-04`) declare `peerDependencies.next = ">=15.5.29 <16 || >=16.4.5"` (`wrangler ^4.148.0`), which matches `16.4.6`.

### Architecture Comparison

| Criteria | (a) Cloudflare Workers + `@opennextjs/cloudflare` | (b) Cloudflare Pages Static Export (`output: "export"`) | (c) Next.js Docker Container on API Host |
| --- | --- | --- | --- |
| **App compatibility** | Full App Router (`headers()`, server `redirect()`, `cacheComponents`); requires Next `>=16.5.2` for latest `1.21.1` (or pinning `1.20.19`) | High: all interactive routes are `"use client"` with `RouteGuard`; replace 2 `redirect("/today")` pages & move headers to `_headers` | 100% parity with tested `next start` |
| **Extra dependencies** | `@opennextjs/cloudflare`, `wrangler`, `rclone.js`, OpenNext config | **None** | **None** (Dockerized `node` + `next start`) |
| **Cost notes** | Free tier: 100k Worker req/day (10ms CPU); Paid: `$5/mo` (10M req/mo) | **Free tier (`$0/mo`):** unlimited static requests & bandwidth | Shares API host RAM/CPU (~150–300 MB) |
| **Operational tradeoff** | `workerd` runtime differences (`nodejs_compat`, cache/prefetch testing needed) | Zero SSR until/unless `#77` public share links need server routes | No edge static hosting unless fronted by Cloudflare cache |

### Recommendation: Option (b) Cloudflare Pages Static Export for v1.0
Recommend **(b) Cloudflare Pages static export** for v1.0 because every user-facing page in `web/src/app` is already client-rendered (`"use client"`) behind `RouteGuard` communicating directly with `NEXT_PUBLIC_API_URL`, there are zero Next.js `/api/*` route handlers, static export eliminates Worker cold starts and OpenNext/Next version coupling (`16.4.6` vs `16.5.2`), and Cloudflare Pages hosts static assets at `$0/mo` with unlimited bandwidth. If `#77` (server-rendered share cards) later introduces dynamic SSR routes, upgrade `next` to `>=16.5.2` and adopt **(a) Cloudflare Workers + `@opennextjs/cloudflare`**.

### Required Changes for Option (b)
1. **`web/next.config.ts`:** Add `output: "export"` and `images: { unoptimized: true }`; remove `cacheComponents: true` / `partialPrefetching: true` (or gate cleanly if incompatible with `output: "export"`).
2. **Headers (`async headers()` -> `web/public/_headers`):** Next.js `headers()` is ignored by static export. Move the production `Content-Security-Policy` (matching the exact `NEXT_PUBLIC_API_URL` origin in `connect-src`, e.g. `https://api.1degree.fit`, never `'unsafe-eval'` or `localhost`), `X-Content-Type-Options`, `Referrer-Policy`, `X-Frame-Options`, `Permissions-Policy`, `Cross-Origin-Opener-Policy`, `/verify-email` + `/reset-password` `Referrer-Policy: no-referrer`, and `/today` / `/rewards` / `/progress` `Cache-Control: no-store, max-age=0` into `web/public/_headers` (and/or Cloudflare Transform Rules).
3. **Server `redirect()` calls:** Replace `redirect("/today")` in `web/src/app/(app)/goals/page.tsx` and `web/src/app/(app)/rewards/page.tsx` with a small client `router.replace("/today")` (plus Cloudflare `_redirects`).
4. **Build-time vs runtime env:** All `NEXT_PUBLIC_*` variables (`NEXT_PUBLIC_API_URL`, `NEXT_PUBLIC_GOOGLE_CLIENT_ID`, `NEXT_PUBLIC_ENABLE_EMAIL_AUTH`) are inlined at build time — rebuild when any `NEXT_PUBLIC_*` changes. Keep `NEXT_PUBLIC_API_URL` on the same registrable domain as the web host (`https://api-staging.1degree.fit/v1` + `https://staging.1degree.fit`).
5. **Dev-only settings that must not ship:** Ensure `NODE_ENV=production` during build, `DEV_LAN_HOST` is unset (returns `undefined` outside development), `'unsafe-eval'` and `ws://localhost:*` / `http://localhost:*` are absent from the shipped CSP, and `NEXT_PUBLIC_ENABLE_EMAIL_AUTH=false` until Resend domain DNS verification (`#42`) passes.

### Staging Web Smoke Test Checklist
- Load `/login` on desktop (`1280x800`) and phone (`390x844`): verify strict CSP header (no `'unsafe-eval'`), `0` console CSP errors, Google Sign-In button renders on the `https://` staging domain.
- Unauthenticated visit to `/today` and `/progress` redirects cleanly to `/login` with zero protected UI flash.
- Complete login flow and verify `/v1/auth/refresh` cookie sets `HttpOnly; SameSite=Lax; Secure` against `https://api-staging...` and survives full page reload.
- Complete one habit tear, open `/progress` charts, open share card preview (`blob:` image renders under CSP), and verify logout clears session.

---

## 7. PWA Preparation Notes (Issue `#8` — No Code Yet)

When implementing `#8`, keep offline caching strictly limited to static app-shell assets:
- **Files needed:**
  - `web/public/manifest.webmanifest` (or `web/src/app/manifest.ts`) declaring `name`, `short_name`, `start_url: "/today"`, `display: "standalone"`, `background_color: "#090b10"`, `theme_color: "#090b10"`, and icons.
  - Icons: `192x192` PNG (`purpose: "any"`), `512x512` PNG (`purpose: "any"`), and `512x512` (or `192x192` + `512x512`) maskable PNG (`purpose: "maskable"`) with safe-zone padding around the plane/route mark.
  - `web/public/sw.js` (plus minimal registration in a client component).
- **Service Worker caching rules (security boundary):**
  - Precache/cache **only** versioned static app-shell assets (`/_next/static/*`, `/icons/*`, `/manifest.webmanifest`, offline fallback shell).
  - **Never cache `/v1/*` API responses** (user habits, tokens, goals, coins, triggers, or rewards) and **never cache authenticated HTML responses** (`/today`, `/progress`, `/pro`, `/verify-email`, `/reset-password`) — let those honor `Cache-Control: no-store`.
  - Clear any runtime caches on service-worker activation (`caches.delete`) and on logout if any app-shell state is stored.
- **CSP interaction (`next.config.ts` / `_headers`):**
  - Currently `default-src 'self'` governs `manifest-src` and `worker-src`. When enabling `#8`, keep explicit `manifest-src 'self'` and `worker-src 'self'` (or rely on `default-src 'self'`), keep `img-src 'self' data: blob:`, and never widen `connect-src` beyond `'self'`, `${apiOrigin}`, and the Google Identity endpoints.
