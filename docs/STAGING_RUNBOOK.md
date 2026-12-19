# 1degree Staging Runbook (Fly.io API + Cloudflare Pages Web)

End-to-end checklist for deploying **staging** using [`fly.toml`](../fly.toml) (Fly.io Singapore `sin`, single Machine) and Cloudflare Pages (`STATIC_EXPORT=1`). Every step requiring your personal account, payment, secrets, or DNS control is marked **`[YOU]`**.

---

## 1. Domains, Proxy & Client-IP Architecture

| Environment | Web Origin | API Origin | Registrable Domain (Cookie Rule) |
| --- | --- | --- | --- |
| **Staging** | `https://staging.1degree.fit` | `https://api-staging.1degree.fit` | `1degree.fit` |
| **Production** | `https://1degree.fit` | `https://api.1degree.fit` | `1degree.fit` |

Both web and API share the `1degree.fit` registrable domain so browsers send the `HttpOnly; Path=/v1/auth; SameSite=Lax; Secure` refresh cookie reliably.

### Client IP Header & Cloudflare DNS Proxy Rule
- **Beta DNS setting (recommended): DNS-only (grey cloud)** for `api-staging.1degree.fit` (and `api.1degree.fit`) in Cloudflare. Traffic hits Fly Proxy directly with zero extra proxy hop.
  - Per [Fly.io Request Headers docs](https://docs.fly.io/networking/request-headers/), Fly Proxy sets `Fly-Client-IP` to the real client IP seen by Fly Proxy.
  - [`fly.toml`](../fly.toml) therefore sets:
    - `TRUST_PROXY_HEADERS = "true"`
    - `TRUST_CLIENT_IP_HEADER = "fly-client-ip"`
    - `TRUSTED_PROXY_HOPS = "1"` (fallback for `X-Forwarded-For` right-to-left parsing)
- **What changes if Cloudflare proxy (orange cloud) is turned on later:**
  - `Fly-Client-IP` becomes **Cloudflare's edge IP**, not the end user's IP — rate limiting would bucket unrelated users together.
  - If you enable orange cloud later, you must: (1) lock API ingress / verify requests come only from Cloudflare (e.g., Authenticated Origin Pulls or strict firewall), (2) switch `TRUST_CLIENT_IP_HEADER = "cf-connecting-ip"` (or remove `TRUST_CLIENT_IP_HEADER` and set `TRUSTED_PROXY_HOPS = "2"` for the `client, cf_ip` chain), and (3) re-run the `curl` spoofing test below.
- **How to verify client IP handling on staging (spoofed `X-Forwarded-For`):**
  1. Send >10 rapid failed logins from one machine while changing `X-Forwarded-For` on every request:
     ```sh
     for i in $(seq 1 12); do
       curl -s -o /dev/null -w "req=$i code=%{http_code}\n" \
         -X POST https://api-staging.1degree.fit/v1/auth/login \
         -H "Content-Type: application/json" \
         -H "X-Forwarded-For: 203.0.113.$i" \
         -d '{"email":"ip-check@example.invalid","password":"wrong-password-123"}'
     done
     ```
  2. **Expected result:** Requests flip to HTTP `429` once the single real client IP hits the login limit, proving spoofed `X-Forwarded-For` values do not create fresh buckets.

### Health Check vs Readiness Check (Neon Cost Guard)
- **`GET /health`:** Pure in-process response (`200 {"status":"ok",...}`). **Does NOT touch PostgreSQL.** Always point Fly `[[http_service.checks]]` (interval `60s`) and external uptime monitors at `/health` so idle Neon computes can scale to zero.
- **`GET /ready`:** Pings PostgreSQL (`SELECT 1`, 3s timeout; `200` when reachable, `503` otherwise, no secrets leaked). Use only for manual post-deploy checks — never on recurring monitors or Fly health checks.

---

## 2. Secrets & Environment Table (Fly.io API)

Store local staging secrets in a git-ignored file (for example `.fly.secrets.env`, ignored by `*.env*` in `.gitignore`). Import using `./scripts/fly-secrets-from-file.sh .fly.secrets.env onedegree-api-staging`, which validates with [`scripts/check-prod-env.sh`](../scripts/check-prod-env.sh) first, filters out `NEXT_PUBLIC_*` / `RESEND_DOMAIN_VERIFIED`, and never prints values.

| Variable | Set In | Staging Value (Non-Secret Example) | Production Difference |
| --- | --- | --- | --- |
| `APP_ENV` | `.fly.secrets.env` | `staging` | `production` |
| `HOST` | `fly.toml` `[env]` | `0.0.0.0` | `0.0.0.0` |
| `PORT` | `fly.toml` `[env]` | `8080` | `8080` |
| `DATABASE_URL` | `.fly.secrets.env` | Direct Neon staging branch URI (`?sslmode=require`) | Separate Neon `main`/prod branch URI |
| `CORS_ORIGIN` | `.fly.secrets.env` | `https://staging.1degree.fit` | `https://1degree.fit` |
| `WEB_BASE_URL` | `.fly.secrets.env` | `https://staging.1degree.fit` | `https://1degree.fit` |
| `JWT_SECRET` | `.fly.secrets.env` | Unique 32+ byte random (`openssl rand -hex 32`) | Distinct random key |
| `JWT_ACCESS_EXPIRATION_SECS` | `.fly.secrets.env` | `900` | `900` |
| `JWT_REFRESH_EXPIRATION_SECS` | `.fly.secrets.env` | `2592000` | `2592000` |
| `GOOGLE_CLIENT_ID` | `.fly.secrets.env` | Staging OAuth client ID | Separate prod OAuth project/client (`#43`) |
| `ADMIN_EMAILS` | `.fly.secrets.env` | `""` (or staging admin email) | Prod admin email(s) |
| `MAILER` | `.fly.secrets.env` | `resend` | `resend` |
| `RESEND_API_KEY` | `.fly.secrets.env` | Staging-scoped Resend key | Separate prod Resend key |
| `MAIL_FROM` | `.fly.secrets.env` | `noreply@staging.1degree.fit` | `noreply@1degree.fit` |
| `TRUST_PROXY_HEADERS` | `fly.toml` `[env]` | `true` | `true` |
| `TRUST_CLIENT_IP_HEADER` | `fly.toml` `[env]` | `fly-client-ip` (grey cloud) | `fly-client-ip` (grey cloud) |
| `TRUSTED_PROXY_HOPS` | `fly.toml` `[env]` | `1` | `1` |
| `DEV_DB_HOST_ALLOWLIST` | **Unset** | *(must not be set)* | *(must not be set)* |

---

## 3. Cloudflare Pages Settings (Web)

- **Root directory:** `web`
- **Build command:** `STATIC_EXPORT=1 pnpm build`
- **Build output directory:** `out`
- **Environment variable `NODE_VERSION`:** `24`
- **Build-time environment variables (set in Cloudflare Pages dashboard):**
  - `STATIC_EXPORT=1`
  - `NEXT_PUBLIC_API_URL=https://api-staging.1degree.fit/v1` (prod: `https://api.1degree.fit/v1`)
  - `NEXT_PUBLIC_GOOGLE_CLIENT_ID=<staging-google-client-id>` (must match API `GOOGLE_CLIENT_ID`)
  - `NEXT_PUBLIC_ENABLE_EMAIL_AUTH=false` (keep `false` for the beta until Resend domain DNS verification `#42` is done and `RESEND_DOMAIN_VERIFIED=true`)
- **Headers & Redirects:** Generated automatically into `out/_headers` and `out/_redirects` from [`web/src/lib/security-headers.mjs`](../web/src/lib/security-headers.mjs).
- **Preview deployments policy:** Previews must **never** receive production secrets, API URLs, or OAuth client IDs. In Cloudflare Pages -> **Settings -> Builds & deployments -> Preview deployments**, either restrict previews to non-production branches only or set Preview environment variables strictly to staging values (`api-staging.1degree.fit` + staging OAuth client ID).

---

## 4. Numbered Staging Deployment Runbook

1. **`[YOU]` Neon staging branch:** Create a dedicated `staging` branch in Neon (separate from `dev` and `production`). Copy the **direct (non-pooled)** PostgreSQL connection string with `?sslmode=require`.
2. **`[YOU]` Google Cloud OAuth client (staging):** Create a Web Application OAuth client in your staging Google Cloud project. Add `https://staging.1degree.fit` to **Authorized JavaScript origins** (leave production origins out).
3. **`[YOU]` Resend staging key:** Create a staging-scoped API key in Resend (`MAIL_FROM=noreply@staging.1degree.fit`). Keep `NEXT_PUBLIC_ENABLE_EMAIL_AUTH=false` during beta until `#42` completes.
4. **`[YOU]` Create Fly.io app in Singapore:** Install `flyctl`, run `fly auth login`, and create the app:
   ```sh
   fly apps create onedegree-api-staging --org personal
   ```
5. **`[YOU]` Create local `.fly.secrets.env`:** Copy the variables from Section 2 into `.fly.secrets.env` at repo root (include `NEXT_PUBLIC_*` temporarily only if you want `check-prod-env.sh` to verify API+Web domain parity together; `fly-secrets-from-file.sh` strips `NEXT_PUBLIC_*` before importing to Fly). Confirm `git status` does not list `.fly.secrets.env`.
6. **Validate and import secrets to Fly:**
   ```sh
   ./scripts/fly-secrets-from-file.sh .fly.secrets.env onedegree-api-staging
   ```
7. **Deploy single instance with explicit release migration:**
   ```sh
   fly deploy --config fly.toml -a onedegree-api-staging --ha=false
   ```
   Fly runs `[deploy] release_command = "migrate"` (`["/usr/local/bin/api", "migrate"]`) first, then boots **1 Machine** (`shared-cpu-1x`, `256mb`, `sin`). Confirm single machine: `fly scale count 1 -a onedegree-api-staging --region sin`. If the app OOMs under load, upgrade memory to `512mb` (`~$3.69/mo`, vs `~$2.19/mo` for `256mb`): `fly scale memory 512 -a onedegree-api-staging`.
8. **`[YOU]` Add TLS certificate and DNS record for API:**
   ```sh
   fly certs add api-staging.1degree.fit -a onedegree-api-staging
   ```
   In Cloudflare DNS, add the `A`/`AAAA` (or `CNAME`) records Fly outputs for `api-staging.1degree.fit` with **Proxy status: DNS only (grey cloud)**. Wait until `fly certs show api-staging.1degree.fit` reports `Issued`.
9. **`[YOU]` Create Cloudflare Pages project & custom domain:** Connect the repo in Cloudflare Pages, enter the Section 3 settings for **staging**, deploy, then add custom domain `staging.1degree.fit` (Pages manages the CNAME/TLS automatically). Enable HSTS in Cloudflare SSL/TLS only after HTTPS works cleanly (start with short `max-age`).
10. **Run credential-free smoke test + DB readiness check + IP spoof test:**
    ```sh
    ./scripts/smoke.sh https://api-staging.1degree.fit https://staging.1degree.fit
    curl -sf https://api-staging.1degree.fit/ready
    ```
    Then run the Section 1 `curl` `X-Forwarded-For` spoof loop and confirm HTTP `429`.
11. **`[YOU]` Manual device checks:**
    - Google sign-in succeeds on `https://staging.1degree.fit` and persists across full page reload (`refresh_token` cookie has `HttpOnly; SameSite=Lax; Secure`).
    - On a real phone: tear a habit, run countdown timer, verify `Today` + `Progress` render cleanly with zero console errors.
    - Check install hint / add-to-home-screen behavior (full PWA manifest/SW ships in `#8`).

---

## 5. Rollback Plan

1. List recent deploys and image references:
   ```sh
   fly releases -a onedegree-api-staging --image
   ```
2. Redeploy the previous known-good image (keeps single Machine):
   ```sh
   fly deploy -a onedegree-api-staging --image <previous-registry-image-ref> --ha=false
   ```
3. Re-run `./scripts/smoke.sh https://api-staging.1degree.fit https://staging.1degree.fit`.
4. **Database migrations:** Never run destructive `DOWN` migrations in staging/production. Use forward-fix migrations and the expand-and-contract pattern documented in [`docs/DEPLOYMENT.md`](DEPLOYMENT.md).

---

## 6. Why There Is No CD Workflow Yet

No GitHub Actions deploy workflow or Fly/Cloudflare deploy token is stored in GitHub secrets during initial rollout:
- Manual `fly deploy` lets you verify single-instance `release_command` migrations, memory sizing (`256mb` vs `512mb`), TLS certs, and `Fly-Client-IP` behavior before automating deploys.
- **Safe future CD design:** Create a GitHub **Environment** (`production`) with a **required reviewer**, store a least-privilege app-scoped Fly deploy token (`fly tokens create deploy -a <app>`) only inside that Environment's secrets, and run `fly deploy --ha=false` + `scripts/smoke.sh` only on explicit tags or manual `workflow_dispatch`.

---

## 7. Weekly Cost Check List & Pay Thresholds

Review weekly during beta (tracked in GitHub issue `"Weekly cost check during beta"`):

- **Fly.io usage dashboard:** Confirm 1 running `shared-cpu-1x` (`256mb`, `sin`) Machine (`~$2.19/mo`; `512mb` is `~$3.69/mo`). **Threshold to review/budget paid spend:** total monthly bill **above `$5`**.
- **Neon CU-hours & storage:** Check Compute Unit hours, storage, and egress across branches; verify `/health` is NOT waking idle compute. **Threshold to upgrade/pay:** **`80` CU-hours used** (approaching the Free plan monthly allowance).
- **Cloudflare analytics & Pages builds:** Verify build count (`500/mo` free), static requests (unlimited free), and zero unexpected Worker/Function invocations.
- **Resend sends:** Once email auth is enabled (`#42`), check daily/monthly send volume and bounce/complaint rate. **Threshold to upgrade/pay:** sends **near Resend's daily limit**.
