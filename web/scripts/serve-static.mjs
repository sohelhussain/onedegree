#!/usr/bin/env node
/**
 * Minimal static host simulating Cloudflare Pages (`out/_headers`, `out/_redirects`,
 * Pretty URLs `.html`, `/index.html`, and `404.html` on unmatched paths).
 * Zero external dependencies.
 */

import fs from "node:fs";
import http from "node:http";
import path from "node:path";
import { fileURLToPath } from "node:url";
import {
  matchCloudflareHeaders,
  parseCloudflareHeaders,
  parseCloudflareRedirects,
} from "../src/lib/security-headers.mjs";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const webDir = path.resolve(__dirname, "..");

const args = process.argv.slice(2);
function getArg(flag, fallback) {
  const idx = args.indexOf(flag);
  if (idx !== -1 && args[idx + 1]) return args[idx + 1];
  return fallback;
}

const outDir = path.resolve(getArg("--dir", path.join(webDir, "out")));
const port = Number(getArg("--port", process.env.PORT || "3000"));
const host = getArg("--host", process.env.HOST || "127.0.0.1");

if (!fs.existsSync(outDir)) {
  console.error(`Static export directory not found: ${outDir}`);
  process.exit(1);
}

const headersPath = path.join(outDir, "_headers");
const redirectsPath = path.join(outDir, "_redirects");
const headerRules = fs.existsSync(headersPath)
  ? parseCloudflareHeaders(fs.readFileSync(headersPath, "utf8"))
  : [];
const redirectRules = fs.existsSync(redirectsPath)
  ? parseCloudflareRedirects(fs.readFileSync(redirectsPath, "utf8"))
  : [];

const MIME_TYPES = {
  ".html": "text/html; charset=utf-8",
  ".js": "application/javascript; charset=utf-8",
  ".css": "text/css; charset=utf-8",
  ".json": "application/json; charset=utf-8",
  ".svg": "image/svg+xml",
  ".png": "image/png",
  ".jpg": "image/jpeg",
  ".jpeg": "image/jpeg",
  ".ico": "image/x-icon",
  ".woff2": "font/woff2",
  ".mp3": "audio/mpeg",
  ".txt": "text/plain; charset=utf-8",
};

function resolveFile(reqPath) {
  const normalized = path.posix.normalize(reqPath);
  if (normalized.includes("..")) return null;

  const candidates =
    normalized === "/"
      ? ["index.html"]
      : [
          normalized.replace(/^\/+/, ""),
          `${normalized.replace(/^\/+/, "").replace(/\/+$/, "")}.html`,
          path.posix.join(normalized.replace(/^\/+/, ""), "index.html"),
        ];

  for (const rel of candidates) {
    const abs = path.resolve(outDir, rel);
    if (!abs.startsWith(outDir + path.sep) && abs !== outDir) continue;
    if (fs.existsSync(abs) && fs.statSync(abs).isFile()) {
      return abs;
    }
  }
  return null;
}

const server = http.createServer((req, res) => {
  const url = new URL(req.url || "/", `http://${host}:${port}`);
  const reqPath = decodeURIComponent(url.pathname);

  if (req.method !== "GET" && req.method !== "HEAD") {
    res.writeHead(405, { "Content-Type": "text/plain; charset=utf-8" });
    res.end("Method Not Allowed");
    return;
  }

  for (const redir of redirectRules) {
    if (reqPath === redir.from) {
      const headers = matchCloudflareHeaders(reqPath, headerRules);
      res.writeHead(redir.status, { ...headers, Location: redir.to });
      res.end();
      return;
    }
  }

  const matched = resolveFile(reqPath);
  const notFoundFile = path.join(outDir, "404.html");

  const status = matched ? 200 : 404;
  const targetFile = matched || (fs.existsSync(notFoundFile) ? notFoundFile : null);
  const appliedHeaders = matchCloudflareHeaders(reqPath, headerRules);

  if (!targetFile) {
    res.writeHead(404, { ...appliedHeaders, "Content-Type": "text/plain; charset=utf-8" });
    res.end("Not Found");
    return;
  }

  const ext = path.extname(targetFile).toLowerCase();
  const contentType = MIME_TYPES[ext] || "application/octet-stream";

  res.writeHead(status, {
    ...appliedHeaders,
    "Content-Type": contentType,
  });

  if (req.method === "HEAD") {
    res.end();
    return;
  }

  fs.createReadStream(targetFile).pipe(res);
});

server.listen(port, host, () => {
  console.log(`[serve-static] Serving ${outDir} at http://${host}:${port}`);
});

for (const sig of ["SIGINT", "SIGTERM"]) {
  process.on(sig, () => {
    server.close(() => process.exit(0));
  });
}
