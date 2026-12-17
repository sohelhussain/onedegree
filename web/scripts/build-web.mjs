import fs from "node:fs";
import path from "node:path";
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import {
  renderCloudflareHeaders,
  renderCloudflareRedirects,
  resolveApiOrigin,
} from "../src/lib/security-headers.mjs";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const webDir = path.resolve(__dirname, "..");

function runNextBuild(cwd, env) {
  const nextBin = path.join(webDir, "node_modules", ".bin", "next");
  const res = spawnSync(nextBin, ["build"], {
    cwd,
    env,
    stdio: "inherit",
  });
  if (res.status !== 0) {
    process.exit(res.status ?? 1);
  }
}

if (process.env.STATIC_EXPORT !== "1") {
  runNextBuild(webDir, process.env);
  process.exit(0);
}

// Strict validation before building static export.
const allowLocalhostHttp = process.env.STATIC_EXPORT_LOCAL_TEST_API === "1";
const apiOrigin = resolveApiOrigin(
  process.env.NEXT_PUBLIC_API_URL,
  true,
  allowLocalhostHttp
);

const stageDir = path.join(webDir, ".static-export-build");
const outDir = path.join(webDir, "out");
fs.rmSync(stageDir, { recursive: true, force: true });
fs.mkdirSync(stageDir, { recursive: true });

const APP_INSTANT_FILES = [
  "src/app/(app)/layout.tsx",
  "src/app/(app)/today/page.tsx",
  "src/app/(app)/progress/page.tsx",
  "src/app/(app)/pro/page.tsx",
  "src/app/(app)/goals/page.tsx",
  "src/app/(app)/rewards/page.tsx",
];

try {
  for (const entry of [
    "src",
    "public",
    "package.json",
    "tsconfig.json",
    "next.config.ts",
    "next-env.d.ts",
  ]) {
    const srcPath = path.join(webDir, entry);
    if (fs.existsSync(srcPath)) {
      fs.cpSync(srcPath, path.join(stageDir, entry), { recursive: true });
    }
  }
  fs.symlinkSync(
    path.join(webDir, "node_modules"),
    path.join(stageDir, "node_modules")
  );

  // `export const instant = false;` requires `cacheComponents: true`, which Next 16 forbids in `output: "export"`.
  // Strip it only inside the ephemeral static-export staging copy so `next dev` and `next start` remain untouched.
  for (const rel of APP_INSTANT_FILES) {
    const target = path.join(stageDir, rel);
    const updated = fs
      .readFileSync(target, "utf8")
      .replace(/^\s*export\s+const\s+instant\s*=\s*false\s*;\s*$/gm, "");
    fs.writeFileSync(target, updated);
  }

  runNextBuild(stageDir, { ...process.env, NODE_ENV: "production" });

  fs.rmSync(outDir, { recursive: true, force: true });
  fs.cpSync(path.join(stageDir, "out"), outDir, { recursive: true });

  fs.writeFileSync(path.join(outDir, "_headers"), renderCloudflareHeaders(apiOrigin));
  fs.writeFileSync(path.join(outDir, "_redirects"), renderCloudflareRedirects());

  console.log(
    `[static-export] Generated out/ with _headers (API origin: ${apiOrigin}) and _redirects.`
  );
} finally {
  fs.rmSync(stageDir, { recursive: true, force: true });
}
