# onedegree (onedegree.fit)

A plane that tilts just 1 degree ends up hundreds of miles from its original course. **1degree** is a modern personal transformation and wellness platform built on the philosophy that small, non-negotiable daily micro-actions compound into massive personal transformations over 365 days.

---

## Repository Structure

```
onedegree/
├── api/                  # High-performance Rust backend (Axum, sqlx, PostgreSQL 16)
├── web/                  # Modern web client (Next.js 16, React 19, Tailwind CSS, shadcn/ui)
├── docs/                 # Architecture, schemas, and implementation plan documentation
├── Makefile              # Unified development automation commands
└── docker-compose.yml     # Local services container orchestration (PostgreSQL 16)
```

---

## Getting Started

### Prerequisites

- **Docker** and **Docker Compose**
- **Rust & Cargo** (1.75+)
- **Node.js** (v20+) and **pnpm** (v9+)

### Local Development Setup

1. **Set up local environment files**:
   ```sh
   cp .env.example .env
   cp api/.env.example api/.env
   cp web/.env.example web/.env.local
   ```
   Adjust any custom configuration in `api/.env` and `web/.env.local` if needed.

2. **Start the PostgreSQL 16 container**:
   ```sh
   make db-up
   ```

3. **Run the stack for local development**:
   - **Default (`make dev`)**: runs local Postgres + API (`MAILER=console`, links print to the terminal and no real emails are sent) + Web:
     ```sh
     make dev
     ```
   - **Real email delivery (`make dev-mail`)**: validates `RESEND_API_KEY` and `MAIL_FROM` in `api/.env` and starts the API with `MAILER=resend` (in Resend sandbox/test mode, emails only deliver to your Resend account address until a domain is verified):
     ```sh
     make dev-mail
     ```
   - Or run services individually (`make dev-api` and `make dev-web`): API runs on `http://localhost:8080` (`http://localhost:8080/v1`) and Web runs on [http://localhost:3000](http://localhost:3000).
4. **Seed local development data & run E2E**:
   - `make seed`: seeds sample goals and daily actions into the local database for the latest local user.
   - `make seed-history`: idempotently seeds 400 days of synthetic stats history (3 goals × 5 actions) for the latest local user. Use `make seed-history EMAIL=<address>` to seed a specific local account (e.g. a second free account); refuses unless `DATABASE_URL` points to `localhost`/loopback and refuses addresses not already registered in the local database.
   - `make e2e`: runs the full Playwright suite (`chromium` and `webkit`) under `caffeinate -di` to keep the macOS display awake during WebKit runs.

### Test on your phone

1. Connect your laptop and phone to the same **trusted** Wi-Fi network (`docker-compose.yml` keeps PostgreSQL bound to `127.0.0.1:5432`).
2. Run:
   ```sh
   make dev-lan
   ```
   Requires `APP_ENV=development` or `APP_ENV=local` and an active Wi-Fi IPv4 on `en0` or `en1` (no `.env` files are modified).
3. Open the printed `http://<ip>:3000` URL in your phone's browser.
4. **Google sign-in cannot work on an IP address**, so use email sign-in on your phone.

### Day-Complete & Share Card
- Completing all planned habits on Today computes Day `N` course progress via `GET /v1/day-summary` and opens the Day-complete celebration sheet/dialog (using original SVG `<Pilot />` & `<Route />` visuals) with an optional client-side `1080×1350` PNG share card (`1degree-day-N.png`) that never includes email, account profile, habit titles, or trigger notes.

### Continuous Integration (`make ci`)
- GitHub Actions ([`.github/workflows/ci.yml`](.github/workflows/ci.yml), documented in [`docs/ci.md`](docs/ci.md)) runs secrets-free `api`, `web`, `e2e` (Chromium), `container`, `audit`, and scheduled/push `webkit` checks using runtime `JWT_SECRET` generation and `ubuntu-24.04` Docker Compose Postgres.
- Run the same verification sequence locally (without reinstalling browsers) with `make ci`.

### Production Container & Deployment Readiness
- See [`docs/DEPLOYMENT.md`](docs/DEPLOYMENT.md) for the multi-stage non-root distroless API container ([`api/Dockerfile`](api/Dockerfile)), explicit `api migrate` deployment order, production env var checklist, Neon PITR backup/restore drill, rollback policy, Cloudflare web comparison, and PWA `#8` prep notes.
- Validate production/staging variables without printing values: `./scripts/check-prod-env.sh [env-file]`.
- Run credential-free deployment smoke checks: `./scripts/smoke.sh <api-base-url> [web-base-url]`.

---

## Required Environment Variables

### Backend (`api/.env`)
- `PORT`: HTTP listening port (e.g. `8080`).
- `HOST`: Host interface to bind (e.g. `0.0.0.0`).
- `DATABASE_URL`: Connection URL for PostgreSQL.
- `LOCAL_DATABASE_URL`: Local PostgreSQL connection URL for testing and migrations.
- `DATABASE_URL_NEON`: (Optional) Connection URL for Neon serverless PostgreSQL.
- `DEV_DB_HOST_ALLOWLIST`: Comma-separated non-local database host names allowed when `APP_ENV` is `development` or `local` (required for `make dev-api-neon`).
- `JWT_SECRET`: Secret key used for signing JWT tokens (min 32 bytes).
- `JWT_ACCESS_EXPIRATION_SECS`: Expiration window for access tokens (e.g. `900` for 15m).
- `JWT_REFRESH_EXPIRATION_SECS`: Expiration window for refresh tokens (e.g. `2592000` for 30d).
- `ADMIN_EMAILS`: Comma-separated list of administrative email addresses (matched case-insensitively only upon verified email; defaults to empty when unset in `development`/`local`/`test`; required to be set in `staging`/`production`, explicit empty value allowed).
- Google account linking: Google may link to an existing account only when Google reports `email_verified=true`; an unverified local account loses its password when linked.
- `GOOGLE_CLIENT_ID`: Google OAuth client ID for token verification.

### Frontend (`web/.env.local`)
- `NEXT_PUBLIC_API_URL`: Backend API endpoint URL (e.g. `http://localhost:8080/v1`).
- `NEXT_PUBLIC_GOOGLE_CLIENT_ID`: Public Google OAuth client ID for web authentication.

---

## Security Policy

> **Important**: Secrets, API keys, private keys, production credentials, and `.env` files are **never** committed to version control. Only template `.env.example` files containing non-sensitive placeholder values are tracked in this repository.
