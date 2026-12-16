# Continuous Integration (`ci.yml`)

1degree runs GitHub Actions workflows on `ubuntu-24.04` with zero repository secrets and GitHub-owned actions pinned by full commit SHA.

## Triggers & Concurrency

- **Triggers:** `pull_request` (`dev`, `main`), `push` (`dev`, `main`), nightly `schedule` (`15 2 * * *` UTC for WebKit), and `workflow_dispatch`. Never `pull_request_target`.
- **Permissions:** top-level `contents: read`.
- **Concurrency:** cancels in-progress runs on the same ref (`${{ github.workflow }}-${{ github.ref }}`).
- **Rust Toolchain Pin:** [`rust-toolchain.toml`](../rust-toolchain.toml) pins exact Rust `1.100.1` (with `rustfmt` and `clippy`) so local laptops and `ubuntu-24.04` CI match. Bumping the toolchain version is a deliberate PR.
- **Dependency Age Policy Exception:** `serde_json` `1.0.157` (published 2026-12-07, 9 days old) was approved under a conditional 14-day exception after verifying owners (`dtolnay` / `github:serde-rs:publish`) and inspecting the `1.0.154 -> 1.0.157` source diff to remediate `RUSTSEC-2026-0659`, `RUSTSEC-2026-0650`, and `RUSTSEC-2026-0649`.

## Jobs

| Job | Runs On | Purpose | Expected Duration |
|---|---|---|---|
| `api` | PR, push (`dev`/`main`), manual | Starts local `postgres` via Docker Compose, checks Rust >= 1.85.0 (edition 2024), `cargo fmt --check`, offline `clippy`, `sqlx prepare --check -- --tests`, and `cargo test -- --test-threads=1`. | Measured on initial PR run |
| `web` | PR, push (`dev`/`main`), manual | Activates pinned `pnpm` via Corepack, runs `pnpm install --frozen-lockfile --ignore-scripts`, `pnpm lint`, `pnpm build`, and `node --test` unit suites. | Measured on initial PR run |
| `e2e` | PR, push (`dev`/`main`), manual (`needs: [api, web]`) | Boots `postgres`, compiles API with `SQLX_OFFLINE=true` (`APP_ENV=test`, `MAILER=file`), runs `next start` (`PW_EXPECT_PROD_CSP=1`), and runs Playwright Chromium across all specs. Uploads traces/report for 7 days on failure only. | Measured on initial PR run |
| `webkit` | Push (`dev`/`main`), nightly schedule, manual | Runs the full Playwright WebKit suite against the same Compose Postgres + built API + production Web stack. | Measured on push / dispatch |
| `audit` | PR, push (`dev`/`main`), manual | Runs `cargo audit` and `pnpm audit --prod`. Fails on `high` or `critical` production vulnerabilities; prints `moderate`/`low` and warnings. | Measured on initial PR run |

## Secrets-Free Design

- **No GitHub repository secrets are stored or read.**
- `JWT_SECRET` is generated fresh inside each job using `openssl rand -hex 32` and masked with `::add-mask::`.
- OAuth and admin env vars use clearly synthetic non-production test values (`ci-fake-google-client-id.apps.googleusercontent.com`, `ci-admin@example.test`), and `APP_ENV=test` enforces loopback database/JWKS hosts with `MAILER=console` or `MAILER=file`.

## Running Locally

```sh
make ci
```

`make ci` executes the same `api`, `web`, Chromium `e2e` (against built `./api/target/debug/api` + `next start` without re-installing browsers), and production `audit` checks locally against Docker Compose `onedegree-postgres`.

## Reading Failures

1. **`api` failed:**
   - *Rust version*: runner `rustc` must be `>= 1.85.0` for `edition = "2024"`.
   - *Formatting / Clippy*: run `cd api && cargo fmt && SQLX_OFFLINE=true cargo clippy --all-targets -- -D warnings`.
   - *SQLx metadata*: run `cd api && cargo sqlx prepare -- --tests` against local Postgres and commit updated `.sqlx/`.
   - *Tests*: run `cd api && cargo test -- --test-threads=1`.
2. **`web` failed:** run `cd web && pnpm lint && pnpm build` and `node --test src/**/*.test.ts`.
3. **`e2e` / `webkit` failed:** download the `playwright-chromium-report` or `playwright-webkit-report` artifact (retained 7 days) and inspect `playwright-report` / `trace.zip` alongside the printed tail of `/tmp/ci-api.log` and `/tmp/ci-web.log`.
4. **`audit` failed:** inspect the `[cargo-audit ...]` or `[pnpm-audit --prod]` lines to see the advisory ID, severity/CVSS score, and dependency path.

## Dependabot

[`.github/dependabot.yml`](../.github/dependabot.yml) schedules weekly PRs against `dev` for `github-actions`, `cargo` (`/api`), and `npm` (`/web`) with `open-pull-requests-limit: 5`, a 14-day version-update cooldown, and no auto-merge.
