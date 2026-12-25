#!/usr/bin/env bash
# Credential-free smoke test for a running 1degree staging/production API (and optional Web URL).
# Usage: scripts/smoke.sh <api-base-url> [web-base-url]

set -euo pipefail

if [ "$#" -lt 1 ] || [ "$#" -gt 2 ]; then
  echo "Usage: $0 <api-base-url> [web-base-url]" >&2
  exit 2
fi

API_BASE="${1%/}"
WEB_BASE="${2:-${WEB_BASE_URL:-$API_BASE}}"
WEB_BASE="${WEB_BASE%/}"

TMP_DIR="$(mktemp -d)"
trap 'rm -rf "$TMP_DIR"' EXIT

fail() {
  echo "FAIL: $1" >&2
  exit 1
}

pass() {
  echo "OK: $1"
}

assert_status() {
  local expected="$1"
  local actual="$2"
  local label="$3"
  if [ "$actual" != "$expected" ]; then
    fail "$label (expected HTTP $expected, got $actual)"
  fi
}

assert_header_ci() {
  local headers_file="$1"
  local header_name="$2"
  local expected_substr="$3"
  local label="$4"
  if ! grep -iE "^${header_name}:" "$headers_file" | grep -iq "$expected_substr"; then
    fail "$label (missing/mismatched header $header_name matching '$expected_substr')"
  fi
}

# 1. /health returns 200 and status ok
health_code="$(curl -sS -D "$TMP_DIR/health.hdr" -o "$TMP_DIR/health.body" -w '%{http_code}' "$API_BASE/health")"
assert_status "200" "$health_code" "GET /health"
if ! grep -q '"status"[[:space:]]*:[[:space:]]*"ok"' "$TMP_DIR/health.body"; then
  fail "GET /health body missing status ok"
fi
pass "GET /health returned 200 ok"

# 2. Security headers present on /health
assert_header_ci "$TMP_DIR/health.hdr" "x-content-type-options" "nosniff" "security header X-Content-Type-Options"
assert_header_ci "$TMP_DIR/health.hdr" "x-frame-options" "deny" "security header X-Frame-Options"
assert_header_ci "$TMP_DIR/health.hdr" "referrer-policy" "no-referrer" "security header Referrer-Policy"
assert_header_ci "$TMP_DIR/health.hdr" "cross-origin-resource-policy" "same-site" "security header Cross-Origin-Resource-Policy"
pass "API security headers verified"

# 3. CORS preflight from allowed web origin
cors_ok_code="$(curl -sS -o /dev/null -D "$TMP_DIR/cors_ok.hdr" -w '%{http_code}' \
  -X OPTIONS "$API_BASE/v1/me" \
  -H "Origin: $WEB_BASE" \
  -H "Access-Control-Request-Method: GET" \
  -H "Access-Control-Request-Headers: authorization,content-type")"
case "$cors_ok_code" in
  200|204) ;;
  *) fail "CORS preflight from $WEB_BASE returned HTTP $cors_ok_code" ;;
esac
assert_header_ci "$TMP_DIR/cors_ok.hdr" "access-control-allow-origin" "^access-control-allow-origin:[[:space:]]*${WEB_BASE}[[:space:]]*$" "CORS allow-origin matches web origin"
assert_header_ci "$TMP_DIR/cors_ok.hdr" "access-control-allow-credentials" "true" "CORS allow-credentials true"
pass "CORS preflight allows web origin"

# 4. CORS preflight from foreign origin must not expose Allow-Origin
foreign_origin="https://evil.example.invalid"
curl -sS -o /dev/null -D "$TMP_DIR/cors_bad.hdr" \
  -X OPTIONS "$API_BASE/v1/me" \
  -H "Origin: $foreign_origin" \
  -H "Access-Control-Request-Method: GET" >/dev/null || true
if grep -iq "^access-control-allow-origin:" "$TMP_DIR/cors_bad.hdr"; then
  fail "CORS preflight leaked Access-Control-Allow-Origin for foreign origin"
fi
pass "CORS preflight rejects foreign origin"

# 5. Swagger UI and OpenAPI JSON return 404
swagger_code="$(curl -sS -o /dev/null -w '%{http_code}' "$API_BASE/v1/swagger-ui/")"
assert_status "404" "$swagger_code" "GET /v1/swagger-ui/"
openapi_code="$(curl -sS -o /dev/null -w '%{http_code}' "$API_BASE/v1/api-docs/openapi.json")"
assert_status "404" "$openapi_code" "GET /v1/api-docs/openapi.json"
pass "Swagger UI and OpenAPI JSON disabled (404)"

# 6. Login page returns CSP header (on web origin)
login_code="$(curl -sS -o /dev/null -D "$TMP_DIR/web_login.hdr" -w '%{http_code}' "$WEB_BASE/login")"
assert_status "200" "$login_code" "GET $WEB_BASE/login"
assert_header_ci "$TMP_DIR/web_login.hdr" "content-security-policy" "default-src" "Web /login CSP header"
if grep -i "^content-security-policy:" "$TMP_DIR/web_login.hdr" | grep -iq "unsafe-eval"; then
  fail "Web /login CSP header contains 'unsafe-eval'"
fi
pass "Web /login returns strict CSP header"

# 7. Cookies are Secure on failed login attempt (if emitted) and on auth cookie emission (/v1/auth/logout)
failed_login_code="$(curl -sS -o /dev/null -D "$TMP_DIR/login_fail.hdr" -w '%{http_code}' \
  -X POST "$API_BASE/v1/auth/login" \
  -H "Content-Type: application/json" \
  -d '{"email":"smoke-nonexistent@example.invalid","password":"not-a-valid-password"}')"
assert_status "401" "$failed_login_code" "POST /v1/auth/login failed attempt"
if grep -iq "^set-cookie:" "$TMP_DIR/login_fail.hdr"; then
  assert_header_ci "$TMP_DIR/login_fail.hdr" "set-cookie" ";[[:space:]]*Secure" "Set-Cookie on failed login includes Secure"
fi

logout_code="$(curl -sS -o /dev/null -D "$TMP_DIR/logout.hdr" -w '%{http_code}' \
  -X POST "$API_BASE/v1/auth/logout" \
  -H "Origin: $WEB_BASE")"
assert_status "200" "$logout_code" "POST /v1/auth/logout"
assert_header_ci "$TMP_DIR/logout.hdr" "set-cookie" ";[[:space:]]*Secure" "Auth refresh cookie includes Secure flag"
assert_header_ci "$TMP_DIR/logout.hdr" "set-cookie" "HttpOnly" "Auth refresh cookie includes HttpOnly flag"
pass "Auth cookies enforce Secure and HttpOnly"

# 8. Unauthenticated /v1/me returns 401
me_code="$(curl -sS -o /dev/null -w '%{http_code}' "$API_BASE/v1/me")"
assert_status "401" "$me_code" "GET /v1/me unauthenticated"
pass "GET /v1/me unauthenticated returns 401"

echo "OK: all smoke checks passed"
