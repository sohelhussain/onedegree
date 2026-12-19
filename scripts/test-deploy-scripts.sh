#!/usr/bin/env bash
# Automated checks for .dockerignore and scripts/check-prod-env.sh (no secrets printed).
# Usage: scripts/test-deploy-scripts.sh

set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
CHECK_ENV="$ROOT_DIR/scripts/check-prod-env.sh"
TMP_DIR="$(mktemp -d)"
trap 'rm -rf "$TMP_DIR"' EXIT

PASS=0

expect_ok() {
  local name="$1"
  local file="$2"
  local out
  if ! out="$("$CHECK_ENV" "$file" 2>&1)"; then
    echo "FAIL [$name]: expected OK, got error: $out" >&2
    exit 1
  fi
  echo "PASS [$name]: $out"
  PASS=$((PASS + 1))
}

expect_fail() {
  local name="$1"
  local file="$2"
  local expected_var="$3"
  local forbidden_secret="${4:-}"
  local out
  if out="$("$CHECK_ENV" "$file" 2>&1)"; then
    echo "FAIL [$name]: expected failure for $expected_var, but succeeded: $out" >&2
    exit 1
  fi
  if ! printf '%s' "$out" | grep -q "FAIL: $expected_var"; then
    echo "FAIL [$name]: expected mention of '$expected_var', got: $out" >&2
    exit 1
  fi
  if [ -n "$forbidden_secret" ] && printf '%s' "$out" | grep -qF "$forbidden_secret"; then
    echo "FAIL [$name]: output leaked secret value!" >&2
    exit 1
  fi
  echo "PASS [$name]: rejected $expected_var without leaking value"
  PASS=$((PASS + 1))
}

cat > "$TMP_DIR/valid_base.env" <<'EOF'
APP_ENV=staging
PORT=8080
HOST=0.0.0.0
DATABASE_URL=postgres://user:supersecretdbpass@ep-staging.example.neon.tech/onedegree?sslmode=require
CORS_ORIGIN=https://staging.1degree.fit
WEB_BASE_URL=https://staging.1degree.fit
JWT_SECRET=a-strong-unique-staging-signing-key-9876543210
JWT_ACCESS_EXPIRATION_SECS=900
JWT_REFRESH_EXPIRATION_SECS=2592000
GOOGLE_CLIENT_ID=staging-client-123.apps.googleusercontent.com
ADMIN_EMAILS=
MAILER=resend
RESEND_API_KEY=re_staging_fake_key_abcdef123456
MAIL_FROM=noreply@staging.1degree.fit
TRUST_PROXY_HEADERS=true
TRUSTED_PROXY_HOPS=1
NEXT_PUBLIC_API_URL=https://api-staging.1degree.fit/v1
NEXT_PUBLIC_GOOGLE_CLIENT_ID=staging-client-123.apps.googleusercontent.com
NEXT_PUBLIC_ENABLE_EMAIL_AUTH=false
EOF

expect_ok "valid_staging_env" "$TMP_DIR/valid_base.env"

# Email auth allowed only when RESEND_DOMAIN_VERIFIED=true
cp "$TMP_DIR/valid_base.env" "$TMP_DIR/email_verified.env"
sed -i.bak 's/^NEXT_PUBLIC_ENABLE_EMAIL_AUTH=false$/NEXT_PUBLIC_ENABLE_EMAIL_AUTH=true/' "$TMP_DIR/email_verified.env"
echo "RESEND_DOMAIN_VERIFIED=true" >> "$TMP_DIR/email_verified.env"
expect_ok "email_auth_with_verified_domain" "$TMP_DIR/email_verified.env"

# Email auth without RESEND_DOMAIN_VERIFIED=true must fail
cp "$TMP_DIR/valid_base.env" "$TMP_DIR/email_unverified.env"
sed -i.bak 's/^NEXT_PUBLIC_ENABLE_EMAIL_AUTH=false$/NEXT_PUBLIC_ENABLE_EMAIL_AUTH=true/' "$TMP_DIR/email_unverified.env"
expect_fail "email_auth_unverified_rejected" "$TMP_DIR/email_unverified.env" "NEXT_PUBLIC_ENABLE_EMAIL_AUTH"

# HTTP URL rejected + value not leaked
cp "$TMP_DIR/valid_base.env" "$TMP_DIR/http_cors.env"
sed -i.bak 's|^CORS_ORIGIN=.*|CORS_ORIGIN=http://staging.1degree.fit|' "$TMP_DIR/http_cors.env"
expect_fail "http_cors_rejected" "$TMP_DIR/http_cors.env" "CORS_ORIGIN"

# CORS host mismatch rejected
cp "$TMP_DIR/valid_base.env" "$TMP_DIR/cors_mismatch.env"
sed -i.bak 's|^CORS_ORIGIN=.*|CORS_ORIGIN=https://other.1degree.fit|' "$TMP_DIR/cors_mismatch.env"
expect_fail "cors_host_mismatch" "$TMP_DIR/cors_mismatch.env" "CORS_ORIGIN"

# API host and Web host not sharing registrable domain rejected
cp "$TMP_DIR/valid_base.env" "$TMP_DIR/diff_domain.env"
sed -i.bak 's|^NEXT_PUBLIC_API_URL=.*|NEXT_PUBLIC_API_URL=https://api.otherdomain.example/v1|' "$TMP_DIR/diff_domain.env"
expect_fail "cookie_domain_rule" "$TMP_DIR/diff_domain.env" "NEXT_PUBLIC_API_URL"

# Short JWT_SECRET rejected without printing secret
cp "$TMP_DIR/valid_base.env" "$TMP_DIR/short_jwt.env"
sed -i.bak 's|^JWT_SECRET=.*|JWT_SECRET=too-short-secret-value-xyz|' "$TMP_DIR/short_jwt.env"
expect_fail "short_jwt_rejected" "$TMP_DIR/short_jwt.env" "JWT_SECRET" "too-short-secret-value-xyz"

# Known placeholder JWT_SECRET rejected without printing secret
cp "$TMP_DIR/valid_base.env" "$TMP_DIR/placeholder_jwt.env"
sed -i.bak 's|^JWT_SECRET=.*|JWT_SECRET=replace-with-a-secure-random-secret-key-at-least-32-bytes-long|' "$TMP_DIR/placeholder_jwt.env"
expect_fail "placeholder_jwt_rejected" "$TMP_DIR/placeholder_jwt.env" "JWT_SECRET" "replace-with-a-secure-random-secret-key-at-least-32-bytes-long"

# DEV_DB_HOST_ALLOWLIST must be unset
cp "$TMP_DIR/valid_base.env" "$TMP_DIR/allowlist_set.env"
echo "DEV_DB_HOST_ALLOWLIST=ep-staging.example.neon.tech" >> "$TMP_DIR/allowlist_set.env"
expect_fail "dev_db_allowlist_rejected" "$TMP_DIR/allowlist_set.env" "DEV_DB_HOST_ALLOWLIST" "ep-staging.example.neon.tech"

# MAILER != resend rejected
cp "$TMP_DIR/valid_base.env" "$TMP_DIR/console_mailer.env"
sed -i.bak 's|^MAILER=.*|MAILER=console|' "$TMP_DIR/console_mailer.env"
expect_fail "console_mailer_rejected" "$TMP_DIR/console_mailer.env" "MAILER"

# Missing required var rejected
cp "$TMP_DIR/valid_base.env" "$TMP_DIR/missing_db.env"
grep -v '^DATABASE_URL=' "$TMP_DIR/missing_db.env" > "$TMP_DIR/missing_db2.env"
expect_fail "missing_db_rejected" "$TMP_DIR/missing_db2.env" "DATABASE_URL"

# .dockerignore excludes .git and .env* files (verify rules exist and block sample context)
DOCKERIGNORE="$ROOT_DIR/.dockerignore"
for pattern in '^\.git$' '^\.env$' '^\*\*\/\.env$' '^\*\*\/\.env\.\*$' '^web$'; do
  if ! grep -qE "$pattern" "$DOCKERIGNORE"; then
    echo "FAIL [.dockerignore]: missing ignore rule $pattern" >&2
    exit 1
  fi
done
echo "PASS [.dockerignore]: required exclusion rules present"
PASS=$((PASS + 1))

# Also test Docker build context exclusion directly if docker daemon is reachable
if docker info >/dev/null 2>&1; then
  ctx_dir="$TMP_DIR/ctx-test"
  mkdir -p "$ctx_dir/api"
  cp "$DOCKERIGNORE" "$ctx_dir/.dockerignore"
  mkdir -p "$ctx_dir/.git"
  echo "HEAD" > "$ctx_dir/.git/HEAD"
  echo "JWT_SECRET=should-never-enter-context" > "$ctx_dir/.env"
  echo "DATABASE_URL=should-never-enter-context" > "$ctx_dir/api/.env"
  echo "ok" > "$ctx_dir/api/keep.txt"
  cat > "$ctx_dir/Dockerfile" <<'DOCKEREOF'
FROM rust:1.100.1-bookworm@sha256:e8e9a26557403bec5a37ba8b0c3f57ec0992f984ade7dee820071ab418a86b85
WORKDIR /ctx
COPY . /ctx
RUN test ! -e /ctx/.git && test ! -e /ctx/.env && test ! -e /ctx/api/.env && test -f /ctx/api/keep.txt
DOCKEREOF
  docker build --no-cache -t onedegree-dockerignore-test "$ctx_dir" >/dev/null
  docker rmi -f onedegree-dockerignore-test >/dev/null 2>&1 || true
  echo "PASS [dockerignore_context_build]: verified .git and .env files excluded from Docker context"
  PASS=$((PASS + 1))
fi

# fly-secrets-from-file.sh dry-run checks (never prints values, filters NEXT_PUBLIC_*, rejects invalid env)
FLY_IMPORT="$ROOT_DIR/scripts/fly-secrets-from-file.sh"
if fly_ok_out="$("$FLY_IMPORT" --dry-run "$TMP_DIR/valid_base.env" onedegree-api-staging 2>&1)"; then
  if printf '%s' "$fly_ok_out" | grep -qF "supersecretdbpass"; then
    echo "FAIL [fly_secrets_dry_run]: leaked DATABASE_URL value" >&2; exit 1
  fi
  if printf '%s' "$fly_ok_out" | grep -qF "a-strong-unique-staging-signing-key"; then
    echo "FAIL [fly_secrets_dry_run]: leaked JWT_SECRET value" >&2; exit 1
  fi
  if printf '%s' "$fly_ok_out" | grep -q "NEXT_PUBLIC_"; then
    echo "FAIL [fly_secrets_dry_run]: should filter out NEXT_PUBLIC_* build-time vars" >&2; exit 1
  fi
  if ! printf '%s' "$fly_ok_out" | grep -q "JWT_SECRET"; then
    echo "FAIL [fly_secrets_dry_run]: missing JWT_SECRET key name" >&2; exit 1
  fi
  echo "PASS [fly_secrets_dry_run]: validated, filtered NEXT_PUBLIC_*, leaked zero values"
  PASS=$((PASS + 1))
else
  echo "FAIL [fly_secrets_dry_run]: expected success, got: $fly_ok_out" >&2; exit 1
fi

if fly_bad_out="$("$FLY_IMPORT" --dry-run "$TMP_DIR/short_jwt.env" onedegree-api-staging 2>&1)"; then
  echo "FAIL [fly_secrets_rejects_invalid]: expected failure for short JWT_SECRET" >&2; exit 1
else
  if printf '%s' "$fly_bad_out" | grep -qF "too-short-secret-value-xyz"; then
    echo "FAIL [fly_secrets_rejects_invalid]: leaked JWT_SECRET value" >&2; exit 1
  fi
  echo "PASS [fly_secrets_rejects_invalid]: aborted before import without leaking value"
  PASS=$((PASS + 1))
fi

# Verify tracked file guard refuses a non-ignored file inside the repo
if fly_tracked_out="$("$FLY_IMPORT" --dry-run "$ROOT_DIR/api/.env.example" onedegree-api-staging 2>&1)"; then
  echo "FAIL [fly_secrets_rejects_tracked]: expected failure on tracked file" >&2; exit 1
else
  echo "PASS [fly_secrets_rejects_tracked]: refused tracked file inside git repo"
  PASS=$((PASS + 1))
fi

echo "OK: $PASS deploy script & dockerignore check(s) passed"
