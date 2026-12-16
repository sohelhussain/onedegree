#!/usr/bin/env bash
# Scan built Docker image history and all saved layers for secrets or forbidden files.
# Usage: scripts/check-image-secrets.sh <image-tag>

set -euo pipefail

if [ "$#" -ne 1 ]; then
  echo "Usage: $0 <image-tag>" >&2
  exit 2
fi

IMAGE_TAG="$1"
TMP_DIR="$(mktemp -d)"
trap 'rm -rf "$TMP_DIR"' EXIT

if ! docker image inspect "$IMAGE_TAG" >/dev/null 2>&1; then
  echo "FAIL: Docker image '$IMAGE_TAG' not found" >&2
  exit 1
fi

TEXT_SECRET_REGEX='(DATABASE_URL=postgres|RESEND_API_KEY=re_|re_[A-Za-z0-9]{16,}|AKIA[0-9A-Z]{16}|-----BEGIN (RSA |EC |OPENSSH )?PRIVATE KEY-----|super-secure-jwt-secret-key|replace-with-a-secure-random-secret-key|POSTGRES_PASSWORD=)'
BINARY_SECRET_REGEX='(AKIA[0-9A-Z]{16}|RESEND_API_KEY=re_[A-Za-z0-9_]{12,}|-----BEGIN (RSA |EC |OPENSSH )?PRIVATE KEY-----|\.neon\.tech/|DATABASE_URL=postgres|JWT_SECRET=[A-Za-z0-9+/=_-]{16,})'

# 1. Check image history (build args / ENV / commands)
if docker history --no-trunc "$IMAGE_TAG" | grep -qE "$TEXT_SECRET_REGEX"; then
  echo "FAIL: secret pattern matched in docker history for $IMAGE_TAG" >&2
  exit 1
fi

# 2. Save image and unpack all layers to scan every layer filesystem
docker save "$IMAGE_TAG" -o "$TMP_DIR/image.tar"
mkdir -p "$TMP_DIR/save" "$TMP_DIR/layers"
tar -xf "$TMP_DIR/image.tar" -C "$TMP_DIR/save"

layer_idx=0
while IFS= read -r layer_file; do
  [ -z "$layer_file" ] && continue
  layer_idx=$((layer_idx + 1))
  layer_dir="$TMP_DIR/layers/$layer_idx"
  mkdir -p "$layer_dir"
  tar -xf "$layer_file" -C "$layer_dir"

  # Check forbidden files (.env*, .git, .neon, private keys outside system cert stores)
  bad_files="$(find "$layer_dir" \
    \( -name '.env' -o -name '.env.*' -o -name '.git' -o -name '.neon' -o -name 'id_rsa*' \) \
    -print)"
  if [ -n "$bad_files" ]; then
    echo "FAIL: forbidden file found in image layer $layer_idx:" >&2
    printf '%s\n' "$bad_files" >&2
    exit 1
  fi

  if [ -d "$layer_dir/app" ]; then
    bad_app_keys="$(find "$layer_dir/app" \( -name '*.pem' -o -name '*.key' -o -name '*.p12' \) -print || true)"
    if [ -n "$bad_app_keys" ]; then
      echo "FAIL: key/cert file found under /app in layer $layer_idx" >&2
      exit 1
    fi
    if grep -rIEq "$TEXT_SECRET_REGEX" "$layer_dir/app"; then
      echo "FAIL: secret pattern matched under /app in layer $layer_idx" >&2
      exit 1
    fi
  fi

  if [ -d "$layer_dir/usr/local/bin" ]; then
    while IFS= read -r bin_file; do
      [ -z "$bin_file" ] && continue
      if grep -qEa "$BINARY_SECRET_REGEX" "$bin_file"; then
        echo "FAIL: secret pattern matched in binary $bin_file (layer $layer_idx)" >&2
        exit 1
      fi
    done < <(find "$layer_dir/usr/local/bin" -type f)
  fi
done < <(
  {
    find "$TMP_DIR/save" -name 'layer.tar' -type f
    if [ -d "$TMP_DIR/save/blobs/sha256" ]; then
      for blob in "$TMP_DIR/save/blobs/sha256/"*; do
        if file "$blob" 2>/dev/null | grep -qiE 'tar archive|gzip compressed'; then
          echo "$blob"
        fi
      done
    fi
  } | sort -u
)

if [ "$layer_idx" -eq 0 ]; then
  echo "FAIL: no tar layers extracted from $IMAGE_TAG" >&2
  exit 1
fi

echo "OK: scanned $layer_idx layer(s) and history for $IMAGE_TAG — no secrets or .env/.git files found"
