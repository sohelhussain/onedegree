export interface HeaderEntry {
  key: string;
  value: string;
}

export interface NextHeaderRule {
  source: string;
  headers: HeaderEntry[];
}

export function resolveApiOrigin(
  rawUrl: string | undefined,
  requireHttps?: boolean,
  allowLocalhostHttp?: boolean
): string;
export function buildContentSecurityPolicy(isDev: boolean, apiOrigin: string): string;
export function buildBaseHeaders(isDev: boolean, apiOrigin: string): HeaderEntry[];
export function buildNextHeaderRules(isDev: boolean, apiOrigin: string): NextHeaderRule[];
export function renderCloudflareHeaders(apiOrigin: string): string;
export function renderCloudflareRedirects(): string;
export function parseCloudflareRedirects(text: string): Array<{ from: string; to: string; status: number }>;
export function parseCloudflareHeaders(text: string): unknown[];
export function matchCloudflareHeaders(
  reqPath: string,
  rules: unknown[]
): Record<string, string>;
