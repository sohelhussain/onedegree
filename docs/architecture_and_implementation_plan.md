# 1degree (1degree.fit) — Architecture & Implementation Plan

> **Core Philosophy**: A plane that tilts just 1 degree ends up hundreds of miles from its original course. Small, non-negotiable daily micro-actions compound into massive personal transformations over 365 days.

---

## 1. System Architecture Overview

```mermaid
flowchart TD
    subgraph Clients["Clients"]
        Web["Next.js 16 Web App (Tailwind + shadcn + Motion + GSAP Landing)"]
        MobileFuture["Future Mobile Apps (iOS & Android)"]
    end

    subgraph Backend["Axum REST API (/v1)"]
        AuthHandler["Auth Service (Google OAuth + Email/Password Argon2id)"]
        HabitService["Habit & Goal Engine (7-Day Grid, Streaks & Heatmap)"]
        TodoService["To-Do Planner (Local Date Queries, No Midnight Job)"]
        HomeService["Home Summary Service (Planned vs Completed Minutes for Today)"]
        CoinService["Coin Ledger & Rewards (Atomic Balance + UNIQUE ref_type, ref_id)"]
        TriggerService["Trigger & Emotion Log (Event Stream: Insert on +, Delete Latest on -)"]
        OpenApi["OpenAPI v3 Spec (utoipa + Swagger UI)"]
    end

    subgraph DataStore["Data & Persistence"]
        Postgres["PostgreSQL 16 (sqlx compile-time queries & migrations)"]
    end

    subgraph External["External Identity Providers & Services"]
        GoogleAuth["Google Identity Services (OAuth2 / ID Tokens)"]
        MailerService["Mailer Service (Console Logger for Dev / SMTP / Resend)"]
    end

    Web -->|"ID Tokens & Credentials"| AuthHandler
    MobileFuture -->|"ID Tokens & Credentials"| AuthHandler
    AuthHandler --> GoogleAuth
    AuthHandler --> MailerService
    
    Web -->|"JWT Bearer"| HabitService
    Web -->|"JWT Bearer"| TodoService
    Web -->|"JWT Bearer"| HomeService
    Web -->|"JWT Bearer"| CoinService
    Web -->|"JWT Bearer"| TriggerService

    HabitService --> Postgres
    TodoService --> Postgres
    HomeService --> Postgres
    CoinService --> Postgres
    TriggerService --> Postgres
```

---

## 2. Repository & Directory Structure

```text
onedegree/
├── api/                           # Rust Axum Backend
│   ├── Cargo.toml
│   ├── migrations/                # SQLx database migrations
│   │   ├── 20261112000001_create_users_and_auth.sql
│   │   ├── 20261112000002_create_goals_and_actions.sql
│   │   ├── 20261112000003_create_todos.sql
│   │   ├── 20261112000004_create_coins_and_rewards.sql
│   │   ├── 20261112000005_create_trigger_logs.sql
│   │   ├── 20261113000001_add_auth_roles_durations_and_tokens.sql
│   │   ├── 20261128000001_create_pending_registrations.sql
│   │   └── 20261210000001_rewards_categories_and_idempotency.sql
│   └── src/
│       ├── lib.rs                 # Library exports & router assembly
│       ├── main.rs                # Entrypoint, database connection & migrations
│       ├── config.rs              # App environment variables & ADMIN_EMAILS
│       ├── errors.rs              # Unified API error types & JSON responses
│       ├── mailer.rs              # Mailer trait & ConsoleMailer
│       ├── rate_limiter.rs        # In-memory sliding window rate limiter
│       ├── auth/                  # Authentication & authorization
│       │   ├── mod.rs
│       │   ├── google.rs          # Google JWKS ID token verification
│       │   ├── password.rs        # Argon2id password hashing & verification
│       │   ├── jwt.rs             # Access token & rotating refresh tokens
│       │   └── middleware.rs      # AuthUser & RequireAdmin extractors
│       ├── routes/                # REST endpoints (/v1/...)
│       │   ├── mod.rs
│       │   ├── auth.rs            # Google, Register, Login, Verify, Reset, Refresh
│       │   ├── home.rs            # GET /v1/home (planned vs completed minutes)
│       │   ├── me.rs              # GET / PATCH /v1/me (timezone, profile, role, premium)
│       │   └── rewards.rs         # Rewards catalog, price suggestion & idempotent redeem
│       └── models.rs              # Domain structs, DTOs & DB row mappings
├── web/                           # Next.js 16 Frontend
│   ├── package.json
│   ├── tsconfig.json
│   ├── tailwind.config.ts
│   ├── src/
│   │   ├── app/
│   │   │   ├── layout.tsx         # Root layout with AuthProvider & Sonner toaster
│   │   │   └── page.tsx           # Dashboard / Google & Password auth interface
│   │   ├── components/
│   │   │   └── auth/              # GoogleSignInButton & auth widgets
│   │   └── lib/
│   │       ├── api.ts             # Typed fetch client with httpOnly refresh retry
│   │       ├── auth-context.tsx   # React auth provider & session state
│   │       └── types.ts           # Frontend TypeScript interfaces
├── docs/
│   └── architecture_and_implementation_plan.md
├── docker-compose.yml             # Local PostgreSQL 16 container
├── Makefile                       # Developer commands (db-up, dev-api, dev-web, check)
├── .env.example                   # Environment configuration template
└── README.md
```

---

## 3. Database Schema (PostgreSQL with SQLx)

### 3.1. Users & Authentication
- `users`:
  - `id`: `UUID PRIMARY KEY DEFAULT gen_random_uuid()`
  - `email`: `VARCHAR(255)` — **Nullable**. Lowercase indexed.
  - `password_hash`: `VARCHAR(255)` — **Nullable**. Argon2id hashed. Never logged or returned.
  - `full_name`: `VARCHAR(255)`
  - `avatar_url`: `TEXT`
  - `timezone`: `VARCHAR(64) NOT NULL DEFAULT 'UTC'`
  - `coin_balance`: `INTEGER NOT NULL DEFAULT 0` (negative balance allowed upon habit un-ticking)
  - `email_verified_at`: `TIMESTAMPTZ` (nullable)
  - `role`: `user_role NOT NULL DEFAULT 'user'` (`'user'`, `'subadmin'`, `'admin'`)
  - `is_premium`: `BOOLEAN NOT NULL DEFAULT false`
  - `premium_until`: `TIMESTAMPTZ` (nullable)
  - `created_at`: `TIMESTAMPTZ NOT NULL DEFAULT now()`
  - `updated_at`: `TIMESTAMPTZ NOT NULL DEFAULT now()`
  - `UNIQUE INDEX ON users (LOWER(email)) WHERE email IS NOT NULL`
- `auth_identities`:
  - `id`: `UUID PRIMARY KEY DEFAULT gen_random_uuid()`
  - `user_id`: `UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE`
  - `provider`: `VARCHAR(32) NOT NULL` (e.g. `'google'`)
  - `provider_user_id`: `VARCHAR(255) NOT NULL`
  - `created_at`: `TIMESTAMPTZ NOT NULL DEFAULT now()`
  - `UNIQUE(provider, provider_user_id)`
- `refresh_tokens`:
  - `id`: `UUID PRIMARY KEY DEFAULT gen_random_uuid()`
  - `user_id`: `UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE`
  - `token_hash`: `VARCHAR(255) NOT NULL UNIQUE` (SHA-256 hash)
  - `expires_at`: `TIMESTAMPTZ NOT NULL`
  - `revoked`: `BOOLEAN NOT NULL DEFAULT FALSE`
  - `created_at`: `TIMESTAMPTZ NOT NULL DEFAULT now()`
- `email_verification_tokens`:
  - `id`: `UUID PRIMARY KEY DEFAULT gen_random_uuid()`
  - `user_id`: `UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE`
  - `token_hash`: `VARCHAR(255) NOT NULL UNIQUE`
  - `expires_at`: `TIMESTAMPTZ NOT NULL`
  - `used_at`: `TIMESTAMPTZ` (single-use)
  - `created_at`: `TIMESTAMPTZ NOT NULL DEFAULT now()`
- `password_reset_tokens`:
  - `id`: `UUID PRIMARY KEY DEFAULT gen_random_uuid()`
  - `user_id`: `UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE`
  - `token_hash`: `VARCHAR(255) NOT NULL UNIQUE`
  - `expires_at`: `TIMESTAMPTZ NOT NULL`
  - `used_at`: `TIMESTAMPTZ` (single-use)
  - `created_at`: `TIMESTAMPTZ NOT NULL DEFAULT now()`

### 3.2. Goals & Daily Actions
- `goals`:
  - `id`: `UUID PRIMARY KEY DEFAULT gen_random_uuid()`
  - `user_id`: `UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE`
  - `title`: `VARCHAR(255) NOT NULL`
  - `description`: `TEXT`
  - `start_date`: `DATE NOT NULL DEFAULT CURRENT_DATE`
  - `target_milestone_days`: `INTEGER NOT NULL DEFAULT 90`
  - `color_hex`: `VARCHAR(16) NOT NULL DEFAULT '#10b981'`
  - `is_archived`: `BOOLEAN NOT NULL DEFAULT FALSE`
  - `archived_at`: `TIMESTAMPTZ`
  - `created_at`: `TIMESTAMPTZ NOT NULL DEFAULT now()`
- `daily_actions`:
  - `id`: `UUID PRIMARY KEY DEFAULT gen_random_uuid()`
  - `goal_id`: `UUID NOT NULL REFERENCES goals(id) ON DELETE CASCADE`
  - `user_id`: `UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE`
  - `title`: `VARCHAR(255) NOT NULL`
  - `duration_minutes`: `SMALLINT CHECK (duration_minutes IS NULL OR (duration_minutes >= 1 AND duration_minutes <= 600))`
  - `coin_reward`: `INTEGER NOT NULL DEFAULT 10`
  - `is_archived`: `BOOLEAN NOT NULL DEFAULT FALSE`
  - `archived_at`: `TIMESTAMPTZ`
  - `created_at`: `TIMESTAMPTZ NOT NULL DEFAULT now()`
- `action_logs`:
  - `id`: `UUID PRIMARY KEY DEFAULT gen_random_uuid()`
  - `action_id`: `UUID NOT NULL REFERENCES daily_actions(id) ON DELETE CASCADE`
  - `user_id`: `UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE`
  - `log_date`: `DATE NOT NULL`
  - `status`: `VARCHAR(16) NOT NULL DEFAULT 'done' CHECK (status IN ('done', 'missed'))`
  - `completed_at`: `TIMESTAMPTZ NOT NULL DEFAULT now()`
  - `coins_earned`: `INTEGER NOT NULL DEFAULT 0` (0 if missed or backdated; >0 only for current day done ticks)
  - `notes`: `TEXT`
  - `UNIQUE(action_id, log_date)`

### 3.3. To-Do Planner
- `todos`:
  - `id`: `UUID PRIMARY KEY DEFAULT gen_random_uuid()`
  - `user_id`: `UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE`
  - `title`: `VARCHAR(255) NOT NULL`
  - `target_date`: `DATE NOT NULL`
  - `duration_minutes`: `SMALLINT CHECK (duration_minutes IS NULL OR (duration_minutes >= 1 AND duration_minutes <= 600))`
  - `is_completed`: `BOOLEAN NOT NULL DEFAULT FALSE`
  - `completed_at`: `TIMESTAMPTZ`
  - `coin_reward`: `INTEGER NOT NULL DEFAULT 5`
  - `coins_earned`: `INTEGER NOT NULL DEFAULT 0` (0 if beyond first 3 to-dos limit of the day)
  - `created_at`: `TIMESTAMPTZ NOT NULL DEFAULT now()`

### 3.4. Coins Economy & Rewards
- `coin_transactions`:
  - `id`: `UUID PRIMARY KEY DEFAULT gen_random_uuid()`
  - `user_id`: `UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE`
  - `amount`: `INTEGER NOT NULL`
  - `ref_type`: `VARCHAR(32) NOT NULL` (`'habit_tick'`, `'habit_reversal'`, `'todo_completed'`, `'reward_redeemed'`)
  - `ref_id`: `UUID NOT NULL`
  - `description`: `VARCHAR(255) NOT NULL`
  - `created_at`: `TIMESTAMPTZ NOT NULL DEFAULT now()`
  - `UNIQUE (ref_type, ref_id)`
- `rewards`:
  - `id`: `UUID PRIMARY KEY DEFAULT gen_random_uuid()`
  - `user_id`: `UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE`
  - `name` (`title`): `VARCHAR(60) NOT NULL`
  - `category`: `VARCHAR(32) NOT NULL DEFAULT 'custom'` (`'food'`, `'fun'`, `'shopping'`, `'rest'`, `'custom'`)
  - `price` (`coin_cost`): `INTEGER NOT NULL CHECK (price BETWEEN 1 AND 50000)`
  - `archived_at` (`TIMESTAMPTZ NULL`) & `is_archived` (`BOOLEAN NOT NULL DEFAULT FALSE`)
  - `created_at` & `updated_at`: `TIMESTAMPTZ NOT NULL DEFAULT now()`
- `reward_redemptions`:
  - `id`: `UUID PRIMARY KEY DEFAULT gen_random_uuid()`
  - `user_id`: `UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE`
  - `reward_id`: `UUID NOT NULL REFERENCES rewards(id) ON DELETE RESTRICT`
  - `cost_at_time` (`coins_spent`): `INTEGER NOT NULL`
  - `idempotency_key`: `UUID NOT NULL` with `UNIQUE (user_id, idempotency_key)`
  - `redeemed_at`: `TIMESTAMPTZ NOT NULL DEFAULT now()`

---

## 4. Core Business Rules

1. **Authentication (Google & Email/Password)**:
   - Passwords hashed with **Argon2id** (minimum 8 characters).
   - Email is lowercased across all registration and login queries.
   - If an email already belongs to an account, `POST /v1/auth/register` returns the generic `201` response without storing an unverified `users` row and dispatches a rate-limited existing-account notice email; unverified sign-ups live only in `pending_registrations` until verified.
   - Same error message for wrong email and wrong password (`"Invalid email or password"`, HTTP `401`), with dummy Argon2 timing parity when an account does not exist.
   - **Verified Email Requirement**: `POST /v1/auth/login` requires verified email. A valid email/password for an active unverified sign-up in `pending_registrations` returns HTTP `403` with error code `EMAIL_NOT_VERIFIED`, issues no tokens, and sets no cookie. Google sign-ins count as verified when Google's `email_verified` claim is `true` (and clear any matching `pending_registrations` row).
   - **Account Linking Policy**: Google may link to an existing account only when Google reports `email_verified=true`; an unverified local account loses its password when linked (and its refresh tokens are revoked and unused verification/reset tokens deleted), while an already-verified local account keeps its password and existing sessions.
   - Password hashes are **never logged or returned** in any API response.
   - Login, registration, and verification-resend requests are **rate limited** via in-memory sliding window limiter (`MAX_TRACKED_KEYS = 16,384` per API instance; single-hit/coldest keys evict before saturated keys, and migration to Redis/PostgreSQL is tracked before running multiple API instances).
   - **Reverse Proxy & Edge Security**: `TRUST_PROXY_HEADERS` defaults to `false` (uses peer TCP IP and ignores spoofable proxy headers). When enabled behind a trusted proxy, `TRUST_CLIENT_IP_HEADER` (e.g. `cf-connecting-ip` or `fly-client-ip`) takes priority if set, otherwise the client IP is taken `TRUSTED_PROXY_HOPS` (default `1`, `1..=16`) entries from the right of `X-Forwarded-For` (falling back to peer IP on shorter or malformed chains). When `TRUST_PROXY_HEADERS=true`, the API ingress **must** accept traffic only from the proxy, and exact hop/header values depend on real edge topology (e.g. Cloudflare in front of the API host) and must be verified on staging. HSTS is not emitted by the Next.js app; it is enabled at Cloudflare once the custom domain works over HTTPS, starting with a short `max-age`.
2. **Email Verification, Resend & Password Reset**:
   - Unverified sign-ups store their password hash and SHA-256 token hash (`token_hash`) in `pending_registrations` with explicit expiration (24h verification, 60s resend cooldown, 24h `send_count` cap of 5, and `failed_attempts` lockout after 5 wrong passwords).
   - `POST /v1/auth/verify-email` requires `{ token, password }` and atomically verifies the sign-up password, creates the verified `users` row, and deletes the pending registration so passive link scanners or wrong-password callers never activate an account.
   - `POST /v1/auth/resend-verification` always returns a generic `200 OK` whether or not a pending sign-up exists, enforces per-IP and per-email rate limits plus a 60-second per-email cooldown and 24h cap of 5, and rotates `token_hash` cleanly.
   - `MAILER` selects `console` (default for `development`/`local`/`test`, used by `make dev`), `file` (`local`/`test` only, writing JSONL to `/tmp/onedegree-mail-outbox.jsonl` with mode `0600`), or `resend` (`resend-rs`, also enabled in local dev via `make dev-mail`). Missing or unknown `APP_ENV` fails closed as `production`, refusing `console`/`file` and requiring `resend` + HTTPS `WEB_BASE_URL`.
3. **Role & Admin Privileges**:
   - `ADMIN_EMAILS` read from environment (e.g. `admin@example.test`; empty list when unset in local/development, required to be set in staging/production with explicit empty allowed).
   - A user is granted `role = 'admin'` **only upon verified email** (Google `email_verified == true` or confirmed password email verification token).
   - Unverified accounts cannot become admin.
   - No API endpoint may alter a user's role. Protected routes use the `RequireAdmin` extractor.
4. **Dynamic Premium Calculation (`has_premium`)**:
   - $\text{has\_premium}(u) = (u.\text{role} == \text{admin}) \lor (u.\text{is\_premium} \land (u.\text{premium\_until} \text{ is null} \lor u.\text{premium\_until} > \text{now}()))$.
   - Computed on demand in a single function; never redundantly stored.
5. **Planned & Completed Minutes (`GET /v1/home`)**:
   - $\text{Planned Minutes} = \sum_{\text{active actions}} \text{duration} + \sum_{\text{todos for today}} \text{duration}$.
   - $\text{Completed Minutes} = \sum_{\text{done action logs today}} \text{duration} + \sum_{\text{completed todos today}} \text{duration}$.
   - Durations are constrained between 1 and 600 minutes.
6. **Habit Ticks & Coin Ledger**:
   - Editable for the last 7 days only.
   - Backdated ticks earn 0 coins. Only ticks for today award coins.
   - Un-ticking a habit writes a `'habit_reversal'` entry with negative coins to `coin_transactions`.
   - First 3 completed to-dos per calendar day earn coins; subsequent earn 0.
7. **Progress Statistics & History Gating (`/v1/stats/*`)**:
   - **Daily Score**: `done_minutes / planned_minutes` across actions active on that local calendar day (`created_at <= day` and not archived on or before `day`); `NULL` when `planned_minutes = 0`. Current `daily_actions.duration_minutes` applies retroactively (snapshots tracked separately).
   - **Streak Rule**: a day qualifies when `done_minutes >= 50%` of `planned_minutes`; a day with `planned_minutes = 0` is a rest day (neither increments nor breaks the streak), and an incomplete today does not break yesterday's active streak.
   - **Plan Limits**: single requests are capped at 366 days; Free users are server-clamped to a rolling 365-day window (`history_limited: true`, `earliest_available`) and receive HTTP `403 PREMIUM_REQUIRED` with no stats payload on All-goals `/v1/stats/daily` (omitted `goal_id`) and `/v1/stats/radar`. Premium & Admin (`has_premium`) unlock full account history, multi-goal trajectory, action radar (requiring ≥ 3 active actions), and past heatmap years.
8. **Rewards & Idempotent Redemption (`/v1/rewards/*`)**:
   - Active rewards support categories (`food`, `fun`, `shopping`, `rest`, `custom`), trimmed plain-text names (1–60 chars, no control chars), archive-only deletion, and price bounds: minimum `round_up_to_5(1.5 * planned_daily_coins)` (default `10` with no actions), max `50000`.
   - `FREE_MAX_ACTIVE_REWARDS = 5` for Free accounts (`403 REWARD_LIMIT_REACHED`); unlimited for `has_premium`.
   - Price suggestion averages daily earned coins over the last 14 days (fallback `60%` of planned daily coins when `< 3` days of credit data), returning `small` (3d), `medium` (6d), and `big` (20d) rounded to nearest 5 and `>= minimum`.
   - `POST /v1/rewards/{id}/redeem` requires a UUID `Idempotency-Key` header, forbids any request body, locks `users FOR UPDATE`, reads server price in-transaction, refuses insufficient balance with `409 INSUFFICIENT_COINS`, writes `reward_redemptions` (`cost_at_time`) + `'reward_redeem'` ledger debit, and returns `replayed: true` on key reuse without double charging. Create and redeem are rate-limited to `60/min` per user.
9. **Today Countdown Timers**:
   - Only one countdown runs at a time (`endTimeMs = now + duration * 60_000` written once per start), persists in the pressed action row across reloads, chip/tab switches, and visibility changes, confirms before stopping or switching, and clears on habit tear or deletion.
10. **Day-Complete Celebration, Pilot/Route Art & Share Card (`/v1/day-summary`)**:
    - `GET /v1/day-summary?date=YYYY-MM-DD` (default user local today; allows today and previous 6 days; single SQL CTE query) returns planned/done counts and minutes, `is_complete`, `coins_earned_net` (`'habit_tick'`, `'habit_reversal'`, `'todo_completed'`), `streak_current`, `course_days_total` ("Day N"), `is_course_day`, and stamp milestone progress (`1, 7, 14, 21, 30, 50, 75, 100, 150, 200, 300, 365`).
    - When the final planned habit is torn, Today auto-opens the Day-complete dialog once per local day per user (`localStorage` cleared on logout), displays original `<Pilot />` and `<Route />` SVG art, stamps Day N, and renders a client-only `1080x1350` PNG share card on `<canvas>` (excluding email, name, avatar, habit titles, and trigger notes) via Web Share or PNG download with `img-src blob:` CSP support.
    - If the previous day had planned minutes with `0` done minutes, Today displays a gentle dismissible `"Welcome back. One small step today."` banner with the resting pilot.

---

## 5. REST API Endpoint Specification (`/v1`)

| Method | Endpoint | Description | Auth Required |
|---|---|---|---|
| `POST` | `/v1/auth/google` | Verify Google ID token, link identity, issue tokens | No |
| `POST` | `/v1/auth/register` | Register with email & password (Argon2id, min 8 chars, rate-limited) | No |
| `POST` | `/v1/auth/login` | Login with email & password (rate-limited per IP and per email; generic 401 for unknown/unverified/Google-only accounts) | No |
| `POST` | `/v1/auth/verify-email` | Verify `{ token, password }` to create verified user, clear pending row & issue session | No |
| `POST` | `/v1/auth/resend-verification` | Resend verification link (generic 200, 60s cooldown, invalidates old tokens) | No |
| `POST` | `/v1/auth/forgot-password` | Dispatch password reset token email via Mailer | No |
| `POST` | `/v1/auth/reset-password` | Reset password using single-use token & revoke sessions | No |
| `POST` | `/v1/auth/refresh` | Rotate refresh token (httpOnly cookie, replay defense) | No |
| `POST` | `/v1/auth/logout` | Revoke refresh token and clear cookie | No |
| `GET` | `/v1/me` | Fetch authenticated user profile, role & has_premium | Yes |
| `PATCH` | `/v1/me` | Update user timezone, full_name, avatar_url | Yes |
| `GET` | `/v1/home` | Get today's planned and completed minutes summary | Yes |
| `GET` | `/v1/stats/daily` | Daily scores & 7-day moving average (`goal_id` required for Free; All-goals for Premium) | Yes |
| `GET` | `/v1/stats/goals` | Goal chips 30-day averages, today score & current/longest streak | Yes |
| `GET` | `/v1/stats/radar` | Per-action 30-day completion rates & weakest action (Premium) | Yes |
| `GET` | `/v1/stats/heatmap` | All-goals daily intensity levels (`0..4`; clamped to 365d for Free) | Yes |
| `GET` | `/v1/day-summary` | Daily completion, net coins, streak, Day N course total & next stamp milestone | Yes |
| `GET` | `/v1/rewards` | List active user rewards with affordability & coin balance | Yes |
| `POST` | `/v1/rewards` | Create reward (max 5 active for Free; 60/min rate limit) | Yes |
| `PATCH` | `/v1/rewards/{id}` | Edit reward name, category, or price | Yes |
| `POST` | `/v1/rewards/{id}/archive` | Soft-archive reward (redemptions preserved) | Yes |
| `POST` | `/v1/rewards/{id}/redeem` | Transactional, `Idempotency-Key`-guarded coin redemption (60/min) | Yes |
| `GET` | `/v1/rewards/redemptions` | Paginated reward redemption history | Yes |
| `GET` | `/v1/rewards/price-suggestion` | 14-day effort-based Small/Medium/Big price suggestions & minimum | Yes |
| `GET` | `/v1/swagger-ui` | Interactive OpenAPI documentation | No |

### Accepted Session Tradeoffs (Threat Model "Not Wanted")
- Access JWTs remain stateless and valid for up to 15 minutes after logout or password reset (refresh tokens are revoked immediately, preventing renewal).
