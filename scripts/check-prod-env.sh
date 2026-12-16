#!/usr/bin/env bash
# Validate staging/production environment variables without printing any variable values.
# Usage: scripts/check-prod-env.sh [path/to/env-file]

set -euo pipefail

ENV_FILE="${1:-}"
ERRORS=0
CHECKS=0

# Associative-free key=value storage (compatible with bash 3.2 on macOS and bash 5 on Linux).
# When ENV_FILE is passed, parse values into a clean isolated shell lookup via awk/python/subshell
# without exporting to stdout or executing arbitrary shell code.
read_var() {
  local key="$1"
  if [ -n "$ENV_FILE" ]; then
    awk -v k="$key" '
      BEGIN { found = 0; val = "" }
      /^[[:space:]]*(#|$)/ { next }
      {
        line = $0
        sub(/^[[:space:]]*export[[:space:]]+/, "", line)
        eq = index(line, "=")
        if (eq == 0) next
        lhs = substr(line, 1, eq - 1)
        gsub(/^[[:space:]]+|[[:space:]]+$/, "", lhs)
        if (lhs == k) {
          rhs = substr(line, eq + 1)
          gsub(/^[[:space:]]+|[[:space:]]+$/, "", rhs)
          sub(/\r$/, "", rhs)
          if ((rhs ~ /^".*"$/) || (rhs ~ /^'\''.*'\''$/)) {
            rhs = substr(rhs, 2, length(rhs) - 2)
          }
          found = 1
          val = rhs
        }
      }
      END {
        if (found) {
          printf "%s", val
          exit 0
        }
        exit 1
      }
    ' "$ENV_FILE"
  else
    if printenv "$key" >/dev/null 2>&1; then
      printenv "$key"
      return 0
    fi
    return 1
  fi
}

is_set() {
  local key="$1"
  read_var "$key" >/dev/null 2>&1
}

get_val() {
  local key="$1"
  read_var "$key" 2>/dev/null || true
}

fail_var() {
  local var_name="$1"
  local reason="$2"
  echo "FAIL: $var_name ($reason)" >&2
  ERRORS=$((ERRORS + 1))
}

pass_check() {
  CHECKS=$((CHECKS + 1))
}

extract_url_scheme() {
  printf '%s' "$1" | sed -nE 's|^([a-zA-Z][a-zA-Z0-9+.-]*)://.*|\1|p' | tr '[:upper:]' '[:lower:]'
}

extract_url_host() {
  # Strip scheme, optional userinfo, optional path/query/fragment, and optional port.
  printf '%s' "$1" \
    | sed -nE 's|^[a-zA-Z][a-zA-Z0-9+.-]*://([^/@]+@)?([^/:?#]+).*|\2|p' \
    | tr '[:upper:]' '[:lower:]'
}

registrable_domain() {
  # Returns the last 2 DNS labels (e.g., api.staging.1degree.fit -> 1degree.fit).
  local host="$1"
  printf '%s' "$host" | awk -F. '{
    if (NF >= 2) print $(NF-1) "." $NF;
    else print $0;
  }'
}

if [ -n "$ENV_FILE" ] && [ ! -f "$ENV_FILE" ]; then
  echo "FAIL: ENV_FILE (file not found)" >&2
  exit 1
fi

# 1. Required non-empty variables
REQUIRED_NON_EMPTY=(
  APP_ENV
  PORT
  HOST
  DATABASE_URL
  CORS_ORIGIN
  WEB_BASE_URL
  JWT_SECRET
  JWT_ACCESS_EXPIRATION_SECS
  JWT_REFRESH_EXPIRATION_SECS
  GOOGLE_CLIENT_ID
  MAILER
  RESEND_API_KEY
  MAIL_FROM
  TRUST_PROXY_HEADERS
  TRUSTED_PROXY_HOPS
  NEXT_PUBLIC_API_URL
  NEXT_PUBLIC_GOOGLE_CLIENT_ID
  NEXT_PUBLIC_ENABLE_EMAIL_AUTH
)

for var_name in "${REQUIRED_NON_EMPTY[@]}"; do
  val="$(get_val "$var_name")"
  if [ -z "$val" ]; then
    fail_var "$var_name" "missing or empty"
  else
    pass_check
  fi
done

# ADMIN_EMAILS must be explicitly defined (empty string allowed)
if ! is_set "ADMIN_EMAILS"; then
  fail_var "ADMIN_EMAILS" "must be explicitly set (empty value allowed)"
else
  pass_check
fi

# 2. APP_ENV must be staging or production
app_env="$(get_val APP_ENV | tr '[:upper:]' '[:lower:]')"
if [ -n "$app_env" ]; then
  if [ "$app_env" != "staging" ] && [ "$app_env" != "production" ]; then
    fail_var "APP_ENV" "must be 'staging' or 'production'"
  else
    pass_check
  fi
fi

# 3. Numeric checks for PORT and JWT expirations
port_val="$(get_val PORT)"
if [ -n "$port_val" ]; then
  if ! printf '%s' "$port_val" | grep -qE '^[0-9]+$' || [ "$port_val" -lt 1 ] || [ "$port_val" -gt 65535 ]; then
    fail_var "PORT" "must be an integer between 1 and 65535"
  else
    pass_check
  fi
fi

for exp_var in JWT_ACCESS_EXPIRATION_SECS JWT_REFRESH_EXPIRATION_SECS; do
  exp_val="$(get_val "$exp_var")"
  if [ -n "$exp_val" ]; then
    if ! printf '%s' "$exp_val" | grep -qE '^[0-9]+$' || [ "$exp_val" -le 0 ]; then
      fail_var "$exp_var" "must be a positive integer"
    else
      pass_check
    fi
  fi
done

# 4. HTTPS URL checks + no loopback hosts
for url_var in CORS_ORIGIN WEB_BASE_URL NEXT_PUBLIC_API_URL; do
  uval="$(get_val "$url_var")"
  if [ -n "$uval" ]; then
    scheme="$(extract_url_scheme "$uval")"
    host="$(extract_url_host "$uval")"
    if [ "$scheme" != "https" ]; then
      fail_var "$url_var" "must use https://"
    elif [ -z "$host" ] || [ "$host" = "localhost" ] || [ "$host" = "127.0.0.1" ]; then
      fail_var "$url_var" "must use a non-loopback public/staging host"
    else
      pass_check
    fi
  fi
done

# CORS_ORIGIN must not carry path, trailing slash, query, or fragment
cors_val="$(get_val CORS_ORIGIN)"
if [ -n "$cors_val" ]; then
  if printf '%s' "$cors_val" | grep -qE '(/$|\?|#|^https?://[^/]+/.+)'; then
    fail_var "CORS_ORIGIN" "must be exact scheme + host (+ optional port) without path, trailing slash, query, or fragment"
  else
    pass_check
  fi
fi

# 5. CORS_ORIGIN host equals WEB_BASE_URL host
web_val="$(get_val WEB_BASE_URL)"
if [ -n "$cors_val" ] && [ -n "$web_val" ]; then
  cors_host="$(extract_url_host "$cors_val")"
  web_host="$(extract_url_host "$web_val")"
  if [ -n "$cors_host" ] && [ -n "$web_host" ] && [ "$cors_host" != "$web_host" ]; then
    fail_var "CORS_ORIGIN" "host must match WEB_BASE_URL host"
  else
    pass_check
  fi
fi

# 6. Cookie rule: NEXT_PUBLIC_API_URL host and WEB_BASE_URL host must share a registrable domain
api_url_val="$(get_val NEXT_PUBLIC_API_URL)"
if [ -n "$api_url_val" ] && [ -n "$web_val" ]; then
  api_host="$(extract_url_host "$api_url_val")"
  web_host="$(extract_url_host "$web_val")"
  if [ -n "$api_host" ] && [ -n "$web_host" ]; then
    api_reg="$(registrable_domain "$api_host")"
    web_reg="$(registrable_domain "$web_host")"
    if [ "$api_reg" != "$web_reg" ]; then
      fail_var "NEXT_PUBLIC_API_URL" "host must share a registrable domain with WEB_BASE_URL (SameSite=Lax refresh cookie rule)"
    else
      pass_check
    fi
  fi
fi

# 7. JWT_SECRET >= 32 bytes and not a known placeholder
jwt_val="$(get_val JWT_SECRET)"
if [ -n "$jwt_val" ]; then
  jwt_len="${#jwt_val}"
  if [ "$jwt_len" -lt 32 ]; then
    fail_var "JWT_SECRET" "must be at least 32 characters"
  else
    case "$jwt_val" in
      super-secure-jwt-secret-key-at-least-32-chars-long|\
      replace-with-a-secure-random-secret-key-at-least-32-bytes-long|\
      change-me*|changeme*|placeholder*|example*|00000000000000000000000000000000*)
        fail_var "JWT_SECRET" "must not use a known placeholder"
        ;;
      *)
        pass_check
        ;;
    esac
  fi
fi

# 8. DEV_DB_HOST_ALLOWLIST must be unset in staging/production
if is_set "DEV_DB_HOST_ALLOWLIST"; then
  fail_var "DEV_DB_HOST_ALLOWLIST" "must be unset in staging and production"
else
  pass_check
fi

# 9. DATABASE_URL must use postgres scheme and non-loopback host in production (staging docker test uses explicit check? wait: keep strict!)
db_val="$(get_val DATABASE_URL)"
if [ -n "$db_val" ]; then
  db_scheme="$(extract_url_scheme "$db_val")"
  db_host="$(extract_url_host "$db_val")"
  if [ "$db_scheme" != "postgres" ] && [ "$db_scheme" != "postgresql" ]; then
    fail_var "DATABASE_URL" "must use postgres:// or postgresql:// scheme"
  elif [ "$app_env" = "production" ] && { [ "$db_host" = "localhost" ] || [ "$db_host" = "127.0.0.1" ]; }; then
    fail_var "DATABASE_URL" "cannot point to localhost/127.0.0.1 in production"
  else
    pass_check
  fi
fi

# 10. MAILER must be resend
mailer_val="$(get_val MAILER | tr '[:upper:]' '[:lower:]')"
if [ -n "$mailer_val" ]; then
  if [ "$mailer_val" != "resend" ]; then
    fail_var "MAILER" "must be 'resend'"
  else
    pass_check
  fi
fi

# 11. Google OAuth client consistency
g_api="$(get_val GOOGLE_CLIENT_ID)"
g_web="$(get_val NEXT_PUBLIC_GOOGLE_CLIENT_ID)"
if [ -n "$g_api" ] && [ -n "$g_web" ]; then
  if [ "$g_api" != "$g_web" ]; then
    fail_var "NEXT_PUBLIC_GOOGLE_CLIENT_ID" "must match GOOGLE_CLIENT_ID"
  elif [ "$g_api" = "your-google-client-id.apps.googleusercontent.com" ]; then
    fail_var "GOOGLE_CLIENT_ID" "must not use example placeholder"
  else
    pass_check
  fi
fi

# 12. NEXT_PUBLIC_ENABLE_EMAIL_AUTH gated by RESEND_DOMAIN_VERIFIED=true
email_auth="$(get_val NEXT_PUBLIC_ENABLE_EMAIL_AUTH | tr '[:upper:]' '[:lower:]')"
resend_verified="$(get_val RESEND_DOMAIN_VERIFIED | tr '[:upper:]' '[:lower:]')"
if [ -n "$email_auth" ]; then
  if [ "$email_auth" != "false" ] && [ "$email_auth" != "true" ]; then
    fail_var "NEXT_PUBLIC_ENABLE_EMAIL_AUTH" "must be 'true' or 'false'"
  elif [ "$email_auth" = "true" ] && [ "$resend_verified" != "true" ]; then
    fail_var "NEXT_PUBLIC_ENABLE_EMAIL_AUTH" "must be 'false' unless RESEND_DOMAIN_VERIFIED=true is confirmed"
  else
    pass_check
  fi
fi

# 13. Reverse proxy settings
trust_proxy="$(get_val TRUST_PROXY_HEADERS | tr '[:upper:]' '[:lower:]')"
if [ -n "$trust_proxy" ]; then
  if [ "$trust_proxy" != "true" ] && [ "$trust_proxy" != "false" ]; then
    fail_var "TRUST_PROXY_HEADERS" "must be 'true' or 'false'"
  else
    pass_check
  fi
fi

hops_val="$(get_val TRUSTED_PROXY_HOPS)"
if [ -n "$hops_val" ]; then
  if ! printf '%s' "$hops_val" | grep -qE '^[0-9]+$' || [ "$hops_val" -lt 1 ] || [ "$hops_val" -gt 16 ]; then
    fail_var "TRUSTED_PROXY_HOPS" "must be an integer between 1 and 16"
  else
    pass_check
  fi
fi

if [ "$ERRORS" -gt 0 ]; then
  echo "FAIL: $ERRORS check(s) failed ($CHECKS passed)" >&2
  exit 1
fi

echo "OK: all $CHECKS production environment checks passed"
