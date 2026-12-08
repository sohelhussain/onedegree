/**
 * Resolves Next.js `allowedDevOrigins` for LAN mobile testing.
 * Returns `undefined` outside development or when `DEV_LAN_HOST` is unset/invalid.
 */
export function resolveAllowedDevOrigins(
  nodeEnv: string | undefined,
  devLanHost: string | undefined
): string[] | undefined {
  if (nodeEnv !== "development") {
    return undefined;
  }
  const trimmed = devLanHost?.trim();
  if (!trimmed) {
    return undefined;
  }
  // Exact host only: reject wildcards, schemes, paths, or whitespace.
  if (trimmed.includes("*") || trimmed.includes("://") || /[\s/?#]/.test(trimmed)) {
    return undefined;
  }
  return [trimmed];
}
