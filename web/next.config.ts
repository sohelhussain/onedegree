import type { NextConfig } from "next";
import { resolveAllowedDevOrigins } from "./src/lib/dev-origins";

const allowedDevOrigins = resolveAllowedDevOrigins(
  process.env.NODE_ENV,
  process.env.DEV_LAN_HOST
);

function resolveApiOrigin(): string {
  const raw = (process.env.NEXT_PUBLIC_API_URL || "http://localhost:8080/v1").trim();
  try {
    return new URL(raw).origin;
  } catch {
    return "http://localhost:8080";
  }
}

const isDev = process.env.NODE_ENV === "development";
const apiOrigin = resolveApiOrigin();

// Strict policy used in production builds (no 'unsafe-eval', no localhost/ws wildcards,
// no unused Google avatar hosts).
// - img-src allows 'data:' for SVG displacement map URIs in chart tooltips (liquid-glass.tsx)
//   and 'blob:' for client-side canvas PNG share card previews.
// - HSTS is intentionally NOT emitted by the app; it will be enabled at Cloudflare once the
//   custom domain serves cleanly over HTTPS, starting with a short max-age.
const prodContentSecurityPolicy = [
  "default-src 'self'",
  "script-src 'self' 'unsafe-inline' https://accounts.google.com/gsi/client",
  "style-src 'self' 'unsafe-inline' https://accounts.google.com/gsi/style",
  "img-src 'self' data: blob:",
  "font-src 'self' data:",
  `connect-src 'self' ${apiOrigin} https://accounts.google.com https://oauth2.googleapis.com`,
  "frame-src 'self' https://accounts.google.com",
  "object-src 'none'",
  "base-uri 'none'",
  "form-action 'self'",
  "frame-ancestors 'none'",
].join("; ");

// Relaxed policy used only during local development (adds 'unsafe-eval' for Next/Turbopack HMR
// and local WebSocket/HTTP origins for hot reload and LAN dev).
const devContentSecurityPolicy = [
  "default-src 'self'",
  "script-src 'self' 'unsafe-inline' 'unsafe-eval' https://accounts.google.com/gsi/client",
  "style-src 'self' 'unsafe-inline' https://accounts.google.com/gsi/style",
  "img-src 'self' data: blob:",
  "font-src 'self' data:",
  `connect-src 'self' ${apiOrigin} https://accounts.google.com https://oauth2.googleapis.com ws://localhost:* ws://127.0.0.1:* http://localhost:* http://127.0.0.1:*`,
  "frame-src 'self' https://accounts.google.com",
  "object-src 'none'",
  "base-uri 'none'",
  "form-action 'self'",
  "frame-ancestors 'none'",
].join("; ");

const contentSecurityPolicy = isDev ? devContentSecurityPolicy : prodContentSecurityPolicy;

const nextConfig: NextConfig = {
  ...(allowedDevOrigins ? { allowedDevOrigins } : {}),
  cacheComponents: true,
  partialPrefetching: true,
  turbopack: {
    rules: {
      "*.css": {
        loaders: ["@tailwindcss/turbopack"],
        as: "*.css",
      },
    },
  },
  async headers() {
    const baseHeaders = [
      {
        key: "Content-Security-Policy",
        value: contentSecurityPolicy,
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

    return [
      {
        source: "/:path*",
        headers: baseHeaders,
      },
      {
        source: "/verify-email",
        headers: [
          {
            key: "Referrer-Policy",
            value: "no-referrer",
          },
        ],
      },
      {
        source: "/reset-password",
        headers: [
          {
            key: "Referrer-Policy",
            value: "no-referrer",
          },
        ],
      },
      {
        source: "/today",
        headers: [
          {
            key: "Cache-Control",
            value: "no-store, max-age=0",
          },
        ],
      },
      {
        source: "/rewards",
        headers: [
          {
            key: "Cache-Control",
            value: "no-store, max-age=0",
          },
        ],
      },
      {
        source: "/progress",
        headers: [
          {
            key: "Cache-Control",
            value: "no-store, max-age=0",
          },
        ],
      },
    ];
  },
};

export default nextConfig;
