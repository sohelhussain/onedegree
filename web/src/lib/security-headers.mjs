/**
 * Single source of truth for 1degree web security headers, CSP, and Cloudflare Pages `_headers`.
 * Imported by both `web/next.config.ts` and the static export `_headers` generator/server.
 */

export function resolveApiOrigin(rawUrl, requireHttps = false, allowLocalhostHttp = false) {
  const trimmed = (rawUrl || "").trim();
  if (!trimmed) {
    if (requireHttps) {
      throw new Error(
        "STATIC_EXPORT=1 requires NEXT_PUBLIC_API_URL to be set to an https:// API base URL."
      );
    }
    return "http://localhost:8080";
  }

  let parsed;
  try {
    parsed = new URL(trimmed);
  } catch {
    if (requireHttps) {
      throw new Error(`Invalid NEXT_PUBLIC_API_URL for STATIC_EXPORT=1: '${trimmed}'`);
    }
    return "http://localhost:8080";
  }

  const isLocalHttp =
    allowLocalhostHttp &&
    parsed.protocol === "http:" &&
    (parsed.hostname === "localhost" || parsed.hostname === "127.0.0.1");

  if (requireHttps && parsed.protocol !== "https:" && !isLocalHttp) {
    throw new Error(
      `STATIC_EXPORT=1 requires an https:// NEXT_PUBLIC_API_URL (got '${parsed.protocol}').`
    );
  }

  return parsed.origin;
}

export function buildContentSecurityPolicy(isDev, apiOrigin) {
  const connectExtra = isDev
    ? " ws://localhost:* ws://127.0.0.1:* http://localhost:* http://127.0.0.1:*"
    : "";
  const evalDirective = isDev ? " 'unsafe-eval'" : "";

  return [
    "default-src 'self'",
    `script-src 'self' 'unsafe-inline'${evalDirective} https://accounts.google.com/gsi/client`,
    "style-src 'self' 'unsafe-inline' https://accounts.google.com/gsi/style",
    "img-src 'self' data: blob:",
    "font-src 'self' data:",
    `connect-src 'self' ${apiOrigin} https://accounts.google.com https://oauth2.googleapis.com${connectExtra}`,
    "frame-src 'self' https://accounts.google.com",
    "object-src 'none'",
    "base-uri 'none'",
    "form-action 'self'",
    "frame-ancestors 'none'",
  ].join("; ");
}

export function buildBaseHeaders(isDev, apiOrigin) {
  return [
    {
      key: "Content-Security-Policy",
      value: buildContentSecurityPolicy(isDev, apiOrigin),
    },
    {
      key: "X-Content-Type-Options",
      value: "nosniff",
    },
    {
      key: "Referrer-Policy",
      value: "strict-origin-when-cross-origin",
    },
    {
      key: "X-Frame-Options",
      value: "DENY",
    },
    {
      key: "Permissions-Policy",
      value: "camera=(), geolocation=(), microphone=()",
    },
    {
      key: "Cross-Origin-Opener-Policy",
      value: "same-origin-allow-popups",
    },
  ];
}

export function buildNextHeaderRules(isDev, apiOrigin) {
  return [
    {
      source: "/:path*",
      headers: buildBaseHeaders(isDev, apiOrigin),
    },
    {
      source: "/verify-email",
      headers: [{ key: "Referrer-Policy", value: "no-referrer" }],
    },
    {
      source: "/reset-password",
      headers: [{ key: "Referrer-Policy", value: "no-referrer" }],
    },
    {
      source: "/today",
      headers: [{ key: "Cache-Control", value: "no-store, max-age=0" }],
    },
    {
      source: "/rewards",
      headers: [{ key: "Cache-Control", value: "no-store, max-age=0" }],
    },
    {
      source: "/progress",
      headers: [{ key: "Cache-Control", value: "no-store, max-age=0" }],
    },
  ];
}

const STATIC_HTML_PATHS = [
  "/",
  "/index.html",
  "/login",
  "/login.html",
  "/register",
  "/register.html",
  "/check-email",
  "/check-email.html",
  "/forgot-password",
  "/forgot-password.html",
  "/verify-email",
  "/verify-email.html",
  "/reset-password",
  "/reset-password.html",
  "/today",
  "/today.html",
  "/progress",
  "/progress.html",
  "/pro",
  "/pro.html",
  "/goals",
  "/goals.html",
  "/rewards",
  "/rewards.html",
  "/404.html",
];

/**
 * Generates Cloudflare Pages `_headers` content directly from the production header rules.
 * Uses Cloudflare's `! Header-Name` detach syntax so narrower rules override cleanly.
 */
export function renderCloudflareHeaders(apiOrigin) {
  const baseHeaders = buildBaseHeaders(false, apiOrigin);
  const lines = [
    "# Auto-generated from web/src/lib/security-headers.mjs during STATIC_EXPORT=1 build.",
    "# Matches production headers in web/next.config.ts.",
    "",
    "/*",
  ];

  for (const h of baseHeaders) {
    lines.push(`  ${h.key}: ${h.value}`);
  }

  for (const route of [
    "/verify-email",
    "/verify-email.html",
    "/verify-email/*",
    "/reset-password",
    "/reset-password.html",
    "/reset-password/*",
  ]) {
    lines.push("", route, "  ! Referrer-Policy", "  Referrer-Policy: no-referrer");
  }

  lines.push(
    "",
    "/_next/static/*",
    "  Cache-Control: public, max-age=31536000, immutable"
  );

  for (const htmlPath of STATIC_HTML_PATHS) {
    lines.push("", htmlPath, "  Cache-Control: no-store, max-age=0");
  }

  lines.push("");
  return lines.join("\n");
}

/**
 * Generates Cloudflare Pages `_redirects` rules for server redirect routes.
 */
export function renderCloudflareRedirects() {
  return [
    "# Auto-generated during STATIC_EXPORT=1 build.",
    "/goals /today 308",
    "/rewards /today 308",
    "",
  ].join("\n");
}

/**
 * Parses a Cloudflare Pages `_redirects` file.
 */
export function parseCloudflareRedirects(text) {
  const out = [];
  for (const rawLine of text.split(/\r?\n/)) {
    const line = rawLine.trim();
    if (!line || line.startsWith("#")) continue;
    const parts = line.split(/\s+/);
    if (parts.length >= 2) {
      const status = parts[2] ? Number(parts[2]) : 302;
      out.push({ from: parts[0], to: parts[1], status: Number.isFinite(status) ? status : 302 });
    }
  }
  return out;
}

function matchPathPattern(pattern, reqPath) {
  if (pattern === reqPath) return true;
  if (pattern.endsWith("/*")) {
    const prefix = pattern.slice(0, -1); // keeps trailing '/'
    return reqPath === pattern.slice(0, -2) || reqPath.startsWith(prefix);
  }
  return false;
}

/**
 * Parses a Cloudflare `_headers` file into structured rule objects.
 */
export function parseCloudflareHeaders(text) {
  const rules = [];
  let current = null;

  for (const rawLine of text.split(/\r?\n/)) {
    const line = rawLine.trimEnd();
    if (!line.trim() || line.trim().startsWith("#")) {
      continue;
    }
    if (!rawLine.startsWith(" ") && !rawLine.startsWith("\t")) {
      current = { pattern: line.trim(), ops: [] };
      rules.push(current);
      continue;
    }
    if (!current) continue;
    const trimmed = line.trim();
    if (trimmed.startsWith("!")) {
      const key = trimmed.slice(1).trim();
      if (key) current.ops.push({ type: "detach", key });
    } else {
      const colon = trimmed.indexOf(":");
      if (colon > 0) {
        const key = trimmed.slice(0, colon).trim();
        const value = trimmed.slice(colon + 1).trim();
        current.ops.push({ type: "set", key, value });
      }
    }
  }

  return rules;
}

/**
 * Applies parsed Cloudflare `_headers` rules to a request pathname in order.
 * @param {string} reqPath
 * @param {Array<{ pattern: string, ops: Array<{ type: string, key: string, value?: string }> }>} rules
 * @returns {Record<string, string>}
 */
export function matchCloudflareHeaders(reqPath, rules) {
  /** @type {Map<string, { key: string, value: string }>} */
  const resolved = new Map();
  for (const rule of rules) {
    if (!matchPathPattern(rule.pattern, reqPath)) continue;
    for (const op of rule.ops) {
      const lower = op.key.toLowerCase();
      if (op.type === "detach") {
        resolved.delete(lower);
      } else {
        resolved.set(lower, { key: op.key, value: op.value || "" });
      }
    }
  }
  /** @type {Record<string, string>} */
  const out = {};
  for (const { key, value } of resolved.values()) {
    out[key] = value;
  }
  return out;
}
