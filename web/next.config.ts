import type { NextConfig } from "next";
import { resolveAllowedDevOrigins } from "./src/lib/dev-origins";
import { buildNextHeaderRules, resolveApiOrigin } from "./src/lib/security-headers.mjs";

const allowedDevOrigins = resolveAllowedDevOrigins(
  process.env.NODE_ENV,
  process.env.DEV_LAN_HOST
);

const isDev = process.env.NODE_ENV === "development";
const isStaticExport = process.env.STATIC_EXPORT === "1";
const allowLocalhostHttp = process.env.STATIC_EXPORT_LOCAL_TEST_API === "1";
const apiOrigin = resolveApiOrigin(
  process.env.NEXT_PUBLIC_API_URL,
  isStaticExport,
  allowLocalhostHttp
);

const nextConfig: NextConfig = {
  ...(allowedDevOrigins ? { allowedDevOrigins } : {}),
  ...(isStaticExport
    ? {
        output: "export" as const,
        images: { unoptimized: true },
      }
    : {
        cacheComponents: true,
        partialPrefetching: true,
        async headers() {
          return buildNextHeaderRules(isDev, apiOrigin);
        },
      }),
  turbopack: {
    rules: {
      "*.css": {
        loaders: ["@tailwindcss/turbopack"],
        as: "*.css",
      },
      ...(isStaticExport
        ? {
            "src/app/(app)/**/*.tsx": {
              loaders: ["./scripts/strip-instant-loader.cjs"],
            },
          }
        : {}),
    },
  },
};

export default nextConfig;
