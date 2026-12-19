#!/usr/bin/env bash
# Validate a local, git-ignored secrets env file and import API runtime secrets into Fly.io
# without printing any variable values.
# Usage: scripts/fly-secrets-from-file.sh [--dry-run] <path/to/.fly.secrets.env> <fly-app-name>

set -euo pipefail

DRY_RUN=0
if [ "${1:-}" = "--dry-run" ]; then
  DRY_RUN=1
  shift
fi

if [ "$#" -ne 2 ]; then
  echo "Usage: $0 [--dry-run] <path/to/.fly.secrets.env> <fly-app-name>" >&2
  exit 2
fi

ENV_FILE="$1"
APP_NAME="$2"
SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"

if [ ! -f "$ENV_FILE" ]; then
  echo "FAIL: env file not found: $ENV_FILE" >&2
  exit 1
fi

# Safety guard: if the env file lives inside a git work tree, refuse unless it is git-ignored.
ENV_DIR="$(cd "$(dirname "$ENV_FILE")" && pwd)"
if git -C "$ENV_DIR" rev-parse --is-inside-work-tree >/dev/null 2>&1; then
  if ! git -C "$ENV_DIR" check-ignore -q "$ENV_DIR/$(basename "$ENV_FILE")"; then
    echo "FAIL: $ENV_FILE is NOT git-ignored. Use a git-ignored file (for example .fly.secrets.env)." >&2
    exit 1
  fi
fi

# Validate strictly before importing anything (prints OK or failing variable names only).
"$SCRIPT_DIR/check-prod-env.sh" "$ENV_FILE"

# Emit only API runtime variables (skip web build-time NEXT_PUBLIC_* and RESEND_DOMAIN_VERIFIED).
# Quotes around values are stripped cleanly by awk; no values are printed to stdout/stderr.
FILTERED="$(awk '
  /^[[:space:]]*(#|$)/ { next }
  {
    line = $0
    sub(/^[[:space:]]*export[[:space:]]+/, "", line)
    eq = index(line, "=")
    if (eq == 0) next
    key = substr(line, 1, eq - 1)
    gsub(/^[[:space:]]+|[[:space:]]+$/, "", key)
    if (key ~ /^NEXT_PUBLIC_/ || key == "RESEND_DOMAIN_VERIFIED") next
    rhs = substr(line, eq + 1)
    sub(/\r$/, "", rhs)
    gsub(/^[[:space:]]+|[[:space:]]+$/, "", rhs)
    if ((rhs ~ /^".*"$/) || (rhs ~ /^'\''.*'\''$/)) {
      rhs = substr(rhs, 2, length(rhs) - 2)
    }
    print key "=" rhs
  }
' "$ENV_FILE")"

if [ -z "$FILTERED" ]; then
  echo "FAIL: no API runtime variables found in $ENV_FILE" >&2
  exit 1
fi

KEY_NAMES="$(printf '%s\n' "$FILTERED" | cut -d'=' -f1 | tr '\n' ' ' | sed 's/ $//')"

if [ "$DRY_RUN" -eq 1 ]; then
  echo "DRY RUN OK: would import API secrets to Fly app '$APP_NAME': $KEY_NAMES"
  exit 0
fi

if ! command -v fly >/dev/null 2>&1; then
  echo "FAIL: 'fly' CLI not installed. Install flyctl (https://fly.io/docs/flyctl/install/) and run 'fly auth login'." >&2
  exit 1
fi

printf '%s\n' "$FILTERED" | fly secrets import -a "$APP_NAME"
echo "OK: imported API secrets to Fly app '$APP_NAME': $KEY_NAMES"
