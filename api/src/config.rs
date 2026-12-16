use std::net::{IpAddr, Ipv4Addr};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppEnv {
    Development,
    Local,
    Test,
    Staging,
    Production,
}

impl AppEnv {
    /// Fail-closed parser: missing or unknown APP_ENV values are treated as Production.
    pub fn from_raw(raw: Option<&str>) -> Self {
        match raw.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
            Some("development") => Self::Development,
            Some("local") => Self::Local,
            Some("test") => Self::Test,
            Some("staging") => Self::Staging,
            Some("production") | None => Self::Production,
            Some(_) => Self::Production,
        }
    }

    pub fn is_production_like(self) -> bool {
        matches!(self, Self::Staging | Self::Production)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MailerKind {
    Console,
    File,
    Resend,
}

#[derive(Clone)]
pub struct Config {
    pub app_env: AppEnv,
    pub database_url: String,
    pub host: IpAddr,
    pub port: u16,
    pub jwt_secret: String,
    pub jwt_access_expiration_secs: i64,
    pub jwt_refresh_expiration_secs: i64,
    pub google_client_id: String,
    pub google_jwks_url: Option<String>,
    pub admin_emails: Vec<String>,
    pub cors_origin: String,
    pub mailer: MailerKind,
    pub resend_api_key: Option<String>,
    pub resend_base_url: Option<String>,
    pub mail_from: Option<String>,
    pub web_base_url: String,
    pub mail_outbox_path: String,
    pub trust_proxy_headers: bool,
    pub trusted_proxy_hops: usize,
    pub trust_client_ip_header: Option<String>,
}

impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Config")
            .field("app_env", &self.app_env)
            .field("database_url", &"[redacted]")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("jwt_secret", &"[redacted]")
            .field(
                "jwt_access_expiration_secs",
                &self.jwt_access_expiration_secs,
            )
            .field(
                "jwt_refresh_expiration_secs",
                &self.jwt_refresh_expiration_secs,
            )
            .field("google_client_id", &self.google_client_id)
            .field("google_jwks_url", &self.google_jwks_url)
            .field("admin_emails", &self.admin_emails)
            .field("cors_origin", &self.cors_origin)
            .field("mailer", &self.mailer)
            .field(
                "resend_api_key",
                &self.resend_api_key.as_ref().map(|_| "[redacted]"),
            )
            .field("resend_base_url", &self.resend_base_url)
            .field("mail_from", &self.mail_from)
            .field("web_base_url", &self.web_base_url)
            .field("mail_outbox_path", &self.mail_outbox_path)
            .field("trust_proxy_headers", &self.trust_proxy_headers)
            .field("trusted_proxy_hops", &self.trusted_proxy_hops)
            .field("trust_client_ip_header", &self.trust_client_ip_header)
            .finish()
    }
}

pub fn is_loopback_host(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1"
}

pub fn extract_url_host(raw: &str) -> Result<String, String> {
    let parsed = reqwest::Url::parse(raw.trim()).map_err(|e| format!("Invalid URL: {}", e))?;
    parsed
        .host_str()
        .map(str::to_string)
        .ok_or_else(|| "URL must contain a valid host".to_string())
}

impl Config {
    pub fn validate_cors_origin(val: &str, is_production: bool) -> Result<String, String> {
        let trimmed = val.trim();
        if trimmed.is_empty() {
            return Err("CORS_ORIGIN cannot be empty".to_string());
        }
        if trimmed == "*" {
            return Err("CORS_ORIGIN cannot be wildcard '*'".to_string());
        }
        if trimmed.ends_with('/') {
            return Err("CORS_ORIGIN cannot have a trailing slash".to_string());
        }
        if trimmed.contains('?') {
            return Err("CORS_ORIGIN cannot contain query parameters".to_string());
        }
        if trimmed.contains('#') {
            return Err("CORS_ORIGIN cannot contain fragments".to_string());
        }

        let uri: axum::http::Uri = trimmed
            .parse()
            .map_err(|e| format!("Invalid CORS_ORIGIN URI: {}", e))?;

        let scheme = uri
            .scheme_str()
            .ok_or_else(|| "CORS_ORIGIN must include scheme (http or https)".to_string())?;

        if scheme != "http" && scheme != "https" {
            return Err(format!(
                "CORS_ORIGIN scheme must be http or https, got: {}",
                scheme
            ));
        }

        let host = uri
            .host()
            .ok_or_else(|| "CORS_ORIGIN must have a valid host".to_string())?;

        let port_str = match uri.port_u16() {
            Some(port) => format!(":{}", port),
            None => String::new(),
        };

        let expected = format!("{}://{}{}", scheme, host, port_str);
        if trimmed != expected {
            return Err(format!(
                "CORS_ORIGIN must be exactly scheme + host + optional port without path (expected '{}', got '{}')",
                expected, trimmed
            ));
        }

        if is_production {
            if scheme != "https" {
                return Err("CORS_ORIGIN must use https in staging or production".to_string());
            }
            if is_loopback_host(host) {
                return Err(
                    "CORS_ORIGIN cannot be localhost or 127.0.0.1 in staging or production"
                        .to_string(),
                );
            }
        }

        axum::http::HeaderValue::from_str(trimmed)
            .map_err(|e| format!("CORS_ORIGIN is not a valid HTTP header value: {}", e))?;

        Ok(trimmed.to_string())
    }

    pub fn validate_web_base_url(val: &str, app_env: AppEnv) -> Result<String, String> {
        let trimmed = val.trim().trim_end_matches('/');
        if trimmed.is_empty() {
            return Err("WEB_BASE_URL cannot be empty".to_string());
        }
        if trimmed.contains('?') || trimmed.contains('#') {
            return Err("WEB_BASE_URL cannot contain query parameters or fragments".to_string());
        }
        let parsed =
            reqwest::Url::parse(trimmed).map_err(|e| format!("Invalid WEB_BASE_URL URI: {}", e))?;
        let scheme = parsed.scheme();
        if scheme != "http" && scheme != "https" {
            return Err(format!(
                "WEB_BASE_URL scheme must be http or https, got: {}",
                scheme
            ));
        }
        if parsed.host_str().is_none() {
            return Err("WEB_BASE_URL must have a valid host".to_string());
        }
        if app_env.is_production_like() && scheme != "https" {
            return Err("WEB_BASE_URL must use https in staging or production".to_string());
        }
        Ok(trimmed.to_string())
    }

    /// Resolve and validate DATABASE_URL for the given APP_ENV without trusting unallowlisted hosts.
    pub fn resolve_database_url<F>(app_env: AppEnv, get: &F) -> Result<String, String>
    where
        F: Fn(&str) -> Option<String>,
    {
        let non_empty = |key: &str| -> Option<String> {
            get(key)
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
        };

        let database_url = match non_empty("DATABASE_URL") {
            Some(url) => url,
            None => {
                if app_env.is_production_like() {
                    return Err("DATABASE_URL is required in staging or production".to_string());
                }
                "postgres://postgres:postgres@localhost:5432/onedegree".to_string()
            }
        };

        if app_env == AppEnv::Test {
            let db_host = extract_url_host(&database_url).map_err(|_| {
                "Invalid DATABASE_URL in test mode; must contain a valid host".to_string()
            })?;
            if !is_loopback_host(&db_host) {
                return Err(format!(
                    "APP_ENV=test refuses non-local DATABASE_URL host '{}' (only localhost or 127.0.0.1 allowed)",
                    db_host
                ));
            }
        } else if matches!(app_env, AppEnv::Development | AppEnv::Local) {
            let db_host = extract_url_host(&database_url)
                .map_err(|_| "Invalid DATABASE_URL; must contain a valid host".to_string())?;
            if !is_loopback_host(&db_host) {
                let allowed_hosts: Vec<String> = non_empty("DEV_DB_HOST_ALLOWLIST")
                    .unwrap_or_default()
                    .split(',')
                    .map(|h| h.trim().to_ascii_lowercase())
                    .filter(|h| !h.is_empty())
                    .collect();
                if !allowed_hosts.contains(&db_host.to_ascii_lowercase()) {
                    return Err(format!(
                        "APP_ENV={:?} refuses non-local DATABASE_URL host '{}': add it to DEV_DB_HOST_ALLOWLIST or use localhost/127.0.0.1",
                        app_env, db_host
                    ));
                }
            }
        }

        Ok(database_url)
    }

    pub fn try_from_lookup<F>(get: F) -> Result<Self, String>
    where
        F: Fn(&str) -> Option<String>,
    {
        let non_empty = |key: &str| -> Option<String> {
            get(key)
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
        };

        let app_env = AppEnv::from_raw(non_empty("APP_ENV").as_deref());

        let cors_origin_raw = non_empty("CORS_ORIGIN").ok_or_else(|| {
            "CORS_ORIGIN environment variable is required; refusing to start".to_string()
        })?;
        let cors_origin =
            Self::validate_cors_origin(&cors_origin_raw, app_env.is_production_like())?;

        let database_url = Self::resolve_database_url(app_env, &get)?;

        let web_base_url_raw = match non_empty("WEB_BASE_URL") {
            Some(v) => v,
            None => {
                if app_env.is_production_like() {
                    return Err("WEB_BASE_URL is required in staging or production".to_string());
                }
                "http://localhost:3000".to_string()
            }
        };
        let web_base_url = Self::validate_web_base_url(&web_base_url_raw, app_env)?;

        let mailer_raw = non_empty("MAILER").map(|m| m.to_ascii_lowercase());
        let mailer = match (app_env, mailer_raw.as_deref()) {
            (AppEnv::Staging | AppEnv::Production, Some("resend")) => MailerKind::Resend,
            (AppEnv::Staging | AppEnv::Production, Some("console"))
            | (AppEnv::Staging | AppEnv::Production, Some("file")) => {
                return Err(
                    "Refusing console or file mailer when APP_ENV is staging, production, missing, or unknown; MAILER=resend is required"
                        .to_string(),
                );
            }
            (AppEnv::Staging | AppEnv::Production, None) => {
                return Err(
                    "MAILER=resend is required when APP_ENV is staging, production, missing, or unknown"
                        .to_string(),
                );
            }
            (AppEnv::Staging | AppEnv::Production, Some(other)) => {
                return Err(format!(
                    "Unsupported MAILER '{}' in staging/production; MAILER=resend is required",
                    other
                ));
            }
            (AppEnv::Development, None | Some("console")) => MailerKind::Console,
            (AppEnv::Development, Some("file")) => {
                return Err("MAILER=file is allowed only when APP_ENV is test or local".to_string());
            }
            (AppEnv::Development, Some("resend")) => MailerKind::Resend,
            (AppEnv::Local | AppEnv::Test, None | Some("console")) => MailerKind::Console,
            (AppEnv::Local | AppEnv::Test, Some("file")) => MailerKind::File,
            (AppEnv::Local | AppEnv::Test, Some("resend")) => MailerKind::Resend,
            (_, Some(other)) => {
                return Err(format!("Unknown MAILER value '{}'", other));
            }
        };

        let resend_api_key = non_empty("RESEND_API_KEY");
        let mail_from = non_empty("MAIL_FROM");
        let resend_base_url = non_empty("RESEND_BASE_URL");

        if mailer == MailerKind::Resend {
            if resend_api_key.is_none() {
                return Err("RESEND_API_KEY is required when MAILER=resend".to_string());
            }
            if mail_from.is_none() {
                return Err("MAIL_FROM is required when MAILER=resend".to_string());
            }
        }

        // GOOGLE_JWKS_URL is honored ONLY when APP_ENV=test AND its host is localhost or 127.0.0.1.
        let google_jwks_url = if app_env == AppEnv::Test {
            match non_empty("GOOGLE_JWKS_URL") {
                Some(raw_jwks) => {
                    let parsed = reqwest::Url::parse(&raw_jwks)
                        .map_err(|e| format!("Invalid GOOGLE_JWKS_URL: {}", e))?;
                    let scheme = parsed.scheme();
                    if scheme != "http" && scheme != "https" {
                        return Err("GOOGLE_JWKS_URL must use http or https".to_string());
                    }
                    let host = parsed
                        .host_str()
                        .ok_or_else(|| "GOOGLE_JWKS_URL must have a valid host".to_string())?;
                    if !is_loopback_host(host) {
                        return Err(format!(
                            "GOOGLE_JWKS_URL host '{}' rejected: only localhost or 127.0.0.1 is allowed in APP_ENV=test",
                            host
                        ));
                    }
                    Some(raw_jwks)
                }
                None => None,
            }
        } else {
            None
        };

        let admin_emails_raw = get("ADMIN_EMAILS");
        if app_env.is_production_like() && admin_emails_raw.is_none() {
            return Err(
                "ADMIN_EMAILS must be set in staging or production (empty value is allowed)"
                    .to_string(),
            );
        }
        let admin_emails = admin_emails_raw
            .unwrap_or_default()
            .split(',')
            .map(|e| e.trim().to_lowercase())
            .filter(|e| !e.is_empty())
            .collect();

        let jwt_secret = match non_empty("JWT_SECRET") {
            Some(s) => {
                if app_env.is_production_like() {
                    if s.len() < 32 {
                        return Err(
                            "JWT_SECRET must be at least 32 bytes in staging or production"
                                .to_string(),
                        );
                    }
                    const KNOWN_PLACEHOLDERS: &[&str] = &[
                        "super-secure-jwt-secret-key-at-least-32-chars-long",
                        "replace-with-a-secure-random-secret-key-at-least-32-bytes-long",
                    ];
                    if KNOWN_PLACEHOLDERS.contains(&s.as_str()) {
                        return Err(
                            "JWT_SECRET cannot use a default placeholder in staging or production"
                                .to_string(),
                        );
                    }
                }
                s
            }
            None => {
                if app_env.is_production_like() {
                    return Err("JWT_SECRET is required in staging or production".to_string());
                }
                "super-secure-jwt-secret-key-at-least-32-chars-long".to_string()
            }
        };

        let trust_proxy_headers = matches!(
            non_empty("TRUST_PROXY_HEADERS")
                .map(|v| v.to_ascii_lowercase())
                .as_deref(),
            Some("true" | "1" | "yes")
        );

        let trusted_proxy_hops = match non_empty("TRUSTED_PROXY_HOPS") {
            Some(raw) => {
                let parsed: usize = raw.parse().map_err(|_| {
                    format!("TRUSTED_PROXY_HOPS must be a positive integer (1..=16), got '{raw}'")
                })?;
                if parsed == 0 || parsed > 16 {
                    return Err(format!(
                        "TRUSTED_PROXY_HOPS must be between 1 and 16, got '{raw}'"
                    ));
                }
                parsed
            }
            None => 1,
        };

        let trust_client_ip_header = match non_empty("TRUST_CLIENT_IP_HEADER") {
            Some(raw) => {
                let normalized = raw.trim().to_ascii_lowercase();
                if normalized == "x-forwarded-for" {
                    return Err(
                        "TRUST_CLIENT_IP_HEADER cannot be 'x-forwarded-for'; use TRUSTED_PROXY_HOPS for XFF chains".to_string(),
                    );
                }
                axum::http::HeaderName::from_bytes(normalized.as_bytes()).map_err(|_| {
                    format!("TRUST_CLIENT_IP_HEADER is not a valid HTTP header name: '{raw}'")
                })?;
                Some(normalized)
            }
            None => None,
        };

        let host = match non_empty("HOST") {
            Some(raw) => raw
                .parse::<IpAddr>()
                .map_err(|_| format!("HOST must be a valid IPv4 or IPv6 address, got '{raw}'"))?,
            None => IpAddr::V4(Ipv4Addr::LOCALHOST),
        };

        let port = match non_empty("PORT") {
            Some(raw) => {
                let parsed: u16 = raw
                    .parse()
                    .map_err(|_| format!("PORT must be a valid port (1..=65535), got '{raw}'"))?;
                if parsed == 0 {
                    return Err("PORT must be between 1 and 65535".to_string());
                }
                parsed
            }
            None => 8080,
        };

        let mail_outbox_path = non_empty("MAIL_OUTBOX_PATH")
            .unwrap_or_else(|| "/tmp/onedegree-mail-outbox.jsonl".to_string());

        Ok(Self {
            app_env,
            database_url,
            host,
            port,
            jwt_secret,
            jwt_access_expiration_secs: non_empty("JWT_ACCESS_EXPIRATION_SECS")
                .and_then(|v| v.parse().ok())
                .unwrap_or(900),
            jwt_refresh_expiration_secs: non_empty("JWT_REFRESH_EXPIRATION_SECS")
                .and_then(|v| v.parse().ok())
                .unwrap_or(2592000),
            google_client_id: non_empty("GOOGLE_CLIENT_ID")
                .unwrap_or_else(|| "test-google-client-id".into()),
            google_jwks_url,
            admin_emails,
            cors_origin,
            mailer,
            resend_api_key,
            resend_base_url,
            mail_from,
            web_base_url,
            mail_outbox_path,
            trust_proxy_headers,
            trusted_proxy_hops,
            trust_client_ip_header,
        })
    }

    pub fn try_from_env() -> Result<Self, String> {
        Self::try_from_lookup(|k| std::env::var(k).ok())
    }

    pub fn from_env() -> Self {
        Self::try_from_env().unwrap_or_else(|err| {
            panic!("FATAL: Invalid configuration ({}): refusing to start", err)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn map_lookup(map: HashMap<&str, &str>) -> impl Fn(&str) -> Option<String> {
        move |k| map.get(k).map(|v| (*v).to_string())
    }

    #[test]
    fn test_validate_cors_origin() {
        assert!(Config::validate_cors_origin("http://localhost:3000", false).is_ok());
        assert!(Config::validate_cors_origin("http://localhost:3000/", false).is_err());
        assert!(Config::validate_cors_origin("*", false).is_err());
        assert!(Config::validate_cors_origin("", false).is_err());
        assert!(Config::validate_cors_origin("localhost:3000", false).is_err());
        assert!(Config::validate_cors_origin("https://1degree.fit", true).is_ok());
        assert!(Config::validate_cors_origin("http://localhost:3000", true).is_err());
    }

    #[test]
    fn test_missing_or_unknown_app_env_is_fail_closed_production() {
        assert_eq!(AppEnv::from_raw(None), AppEnv::Production);
        assert_eq!(AppEnv::from_raw(Some("")), AppEnv::Production);
        assert_eq!(AppEnv::from_raw(Some("qa")), AppEnv::Production);
        assert_eq!(AppEnv::from_raw(Some("prod")), AppEnv::Production);
        assert_eq!(AppEnv::from_raw(Some("DEVELOPMENT")), AppEnv::Development);
        assert_eq!(AppEnv::from_raw(Some("local")), AppEnv::Local);
        assert_eq!(AppEnv::from_raw(Some("test")), AppEnv::Test);
        assert_eq!(AppEnv::from_raw(Some("staging")), AppEnv::Staging);
        assert_eq!(AppEnv::from_raw(Some("production")), AppEnv::Production);

        // Missing APP_ENV with MAILER=console must be refused
        let missing_env = HashMap::from([
            ("CORS_ORIGIN", "https://1degree.fit"),
            ("DATABASE_URL", "postgres://u:p@db.example/app"),
            ("JWT_SECRET", "12345678901234567890123456789012"),
            ("WEB_BASE_URL", "https://1degree.fit"),
            ("MAILER", "console"),
        ]);
        assert!(Config::try_from_lookup(map_lookup(missing_env)).is_err());

        // Unknown APP_ENV with MAILER=file must be refused
        let unknown_env = HashMap::from([
            ("APP_ENV", "preview"),
            ("CORS_ORIGIN", "https://1degree.fit"),
            ("DATABASE_URL", "postgres://u:p@db.example/app"),
            ("JWT_SECRET", "12345678901234567890123456789012"),
            ("WEB_BASE_URL", "https://1degree.fit"),
            ("MAILER", "file"),
        ]);
        assert!(Config::try_from_lookup(map_lookup(unknown_env)).is_err());

        // Unknown APP_ENV with valid resend ignores GOOGLE_JWKS_URL override
        let unknown_with_resend = HashMap::from([
            ("APP_ENV", "mystery"),
            ("CORS_ORIGIN", "https://1degree.fit"),
            ("DATABASE_URL", "postgres://u:p@db.example/app"),
            ("JWT_SECRET", "12345678901234567890123456789012"),
            ("WEB_BASE_URL", "https://1degree.fit"),
            ("MAILER", "resend"),
            ("RESEND_API_KEY", "re_dummy"),
            ("MAIL_FROM", "noreply@1degree.fit"),
            ("ADMIN_EMAILS", "admin@example.test"),
            ("GOOGLE_JWKS_URL", "http://127.0.0.1:9999/certs"),
        ]);
        let cfg = Config::try_from_lookup(map_lookup(unknown_with_resend)).unwrap();
        assert_eq!(cfg.app_env, AppEnv::Production);
        assert!(cfg.google_jwks_url.is_none());
    }

    #[test]
    fn test_production_refuses_console_and_file_requires_resend_and_https() {
        fn base_prod<'a>(mailer: &'a str, web_url: &'a str) -> HashMap<&'static str, &'a str> {
            HashMap::from([
                ("APP_ENV", "production"),
                ("CORS_ORIGIN", "https://1degree.fit"),
                ("DATABASE_URL", "postgres://u:p@db.example/app"),
                ("JWT_SECRET", "12345678901234567890123456789012"),
                ("MAILER", mailer),
                ("RESEND_API_KEY", "re_dummy"),
                ("MAIL_FROM", "noreply@1degree.fit"),
                ("ADMIN_EMAILS", "admin@example.test"),
                ("WEB_BASE_URL", web_url),
            ])
        }

        assert!(
            Config::try_from_lookup(map_lookup(base_prod("console", "https://1degree.fit")))
                .is_err()
        );
        assert!(
            Config::try_from_lookup(map_lookup(base_prod("file", "https://1degree.fit"))).is_err()
        );
        assert!(
            Config::try_from_lookup(map_lookup(base_prod("resend", "http://1degree.fit"))).is_err()
        );
        assert!(
            Config::try_from_lookup(map_lookup(base_prod("resend", "https://1degree.fit"))).is_ok()
        );

        // Staging also requires https WEB_BASE_URL and CORS_ORIGIN and rejects localhost
        let staging_http_web = HashMap::from([
            ("APP_ENV", "staging"),
            ("CORS_ORIGIN", "https://staging.1degree.fit"),
            ("DATABASE_URL", "postgres://u:p@db.example/app"),
            ("JWT_SECRET", "12345678901234567890123456789012"),
            ("MAILER", "resend"),
            ("RESEND_API_KEY", "re_dummy"),
            ("MAIL_FROM", "noreply@1degree.fit"),
            ("ADMIN_EMAILS", ""),
            ("WEB_BASE_URL", "http://staging.1degree.fit"),
        ]);
        assert!(Config::try_from_lookup(map_lookup(staging_http_web)).is_err());

        let staging_http_cors = HashMap::from([
            ("APP_ENV", "staging"),
            ("CORS_ORIGIN", "http://staging.1degree.fit"),
            ("DATABASE_URL", "postgres://u:p@db.example/app"),
            ("JWT_SECRET", "12345678901234567890123456789012"),
            ("MAILER", "resend"),
            ("RESEND_API_KEY", "re_dummy"),
            ("MAIL_FROM", "noreply@1degree.fit"),
            ("ADMIN_EMAILS", ""),
            ("WEB_BASE_URL", "https://staging.1degree.fit"),
        ]);
        assert!(Config::try_from_lookup(map_lookup(staging_http_cors)).is_err());

        let staging_localhost_cors = HashMap::from([
            ("APP_ENV", "staging"),
            ("CORS_ORIGIN", "https://localhost:3000"),
            ("DATABASE_URL", "postgres://u:p@db.example/app"),
            ("JWT_SECRET", "12345678901234567890123456789012"),
            ("MAILER", "resend"),
            ("RESEND_API_KEY", "re_dummy"),
            ("MAIL_FROM", "noreply@1degree.fit"),
            ("ADMIN_EMAILS", ""),
            ("WEB_BASE_URL", "https://staging.1degree.fit"),
        ]);
        assert!(Config::try_from_lookup(map_lookup(staging_localhost_cors)).is_err());

        let staging_valid = HashMap::from([
            ("APP_ENV", "staging"),
            ("CORS_ORIGIN", "https://staging.1degree.fit"),
            ("DATABASE_URL", "postgres://u:p@db.example/app"),
            ("JWT_SECRET", "12345678901234567890123456789012"),
            ("MAILER", "resend"),
            ("RESEND_API_KEY", "re_dummy"),
            ("MAIL_FROM", "noreply@1degree.fit"),
            ("ADMIN_EMAILS", ""),
            ("WEB_BASE_URL", "https://staging.1degree.fit"),
        ]);
        assert!(Config::try_from_lookup(map_lookup(staging_valid)).is_ok());
    }

    #[test]
    fn test_admin_emails_policy_and_secret_debug_redaction() {
        // Development: unset ADMIN_EMAILS -> empty list (no hardcoded owner default)
        let dev_cfg = Config::try_from_lookup(map_lookup(HashMap::from([
            ("APP_ENV", "development"),
            ("CORS_ORIGIN", "http://localhost:3000"),
        ])))
        .unwrap();
        assert!(dev_cfg.admin_emails.is_empty());

        // Staging/Production: unset ADMIN_EMAILS -> error
        let prod_missing_admin = HashMap::from([
            ("APP_ENV", "production"),
            ("CORS_ORIGIN", "https://1degree.fit"),
            ("DATABASE_URL", "postgres://u:secret_db_pw@db.example/app"),
            ("JWT_SECRET", "super-secret-jwt-value-for-test-only"),
            ("MAILER", "resend"),
            ("RESEND_API_KEY", "re_secret_test_value_12345"),
            ("MAIL_FROM", "noreply@1degree.fit"),
            ("WEB_BASE_URL", "https://1degree.fit"),
        ]);
        assert!(Config::try_from_lookup(map_lookup(prod_missing_admin.clone())).is_err());

        // Staging/Production: explicit empty value is allowed
        let mut prod_empty_admin = prod_missing_admin.clone();
        prod_empty_admin.insert("ADMIN_EMAILS", "");
        let prod_cfg = Config::try_from_lookup(map_lookup(prod_empty_admin)).unwrap();
        assert!(prod_cfg.admin_emails.is_empty());

        let dbg = format!("{:?}", prod_cfg);
        assert!(!dbg.contains("super-secret-jwt-value-for-test-only"));
        assert!(!dbg.contains("re_secret_test_value_12345"));
        assert!(!dbg.contains("postgres://u:secret_db_pw@db.example/app"));
        assert!(!dbg.contains("secret_db_pw"));
        assert!(dbg.contains("[redacted]"));
    }

    #[test]
    fn test_dev_and_local_db_host_allowlist() {
        let neon_url =
            "postgres://neon_user:neon_pw@ep-sample-dev.neon.tech/onedegree?sslmode=require";

        for env_name in ["development", "local"] {
            let err = Config::try_from_lookup(map_lookup(HashMap::from([
                ("APP_ENV", env_name),
                ("CORS_ORIGIN", "http://localhost:3000"),
                ("DATABASE_URL", neon_url),
            ])))
            .unwrap_err();
            assert!(
                !err.contains("neon_pw"),
                "error must never leak URL credentials"
            );
            assert!(!err.contains("postgres://"), "error must never leak URL");
            assert!(err.contains("DEV_DB_HOST_ALLOWLIST"));

            let ok = Config::try_from_lookup(map_lookup(HashMap::from([
                ("APP_ENV", env_name),
                ("CORS_ORIGIN", "http://localhost:3000"),
                ("DATABASE_URL", neon_url),
                (
                    "DEV_DB_HOST_ALLOWLIST",
                    "other.host, ep-sample-dev.neon.tech",
                ),
            ])));
            assert!(ok.is_ok());

            let loopback = Config::try_from_lookup(map_lookup(HashMap::from([
                ("APP_ENV", env_name),
                ("CORS_ORIGIN", "http://localhost:3000"),
                (
                    "DATABASE_URL",
                    "postgres://postgres:postgres@127.0.0.1:5432/onedegree",
                ),
            ])));
            assert!(loopback.is_ok());
        }
    }

    #[test]
    fn test_app_env_test_requires_local_database_and_local_google_jwks_only() {
        let remote_db = HashMap::from([
            ("APP_ENV", "test"),
            ("CORS_ORIGIN", "http://localhost:3000"),
            (
                "DATABASE_URL",
                "postgres://u:p@ep-cool-dev.neon.tech/onedegree?sslmode=require",
            ),
        ]);
        assert!(Config::try_from_lookup(map_lookup(remote_db)).is_err());

        let local_db_nonlocal_jwks = HashMap::from([
            ("APP_ENV", "test"),
            ("CORS_ORIGIN", "http://localhost:3000"),
            (
                "DATABASE_URL",
                "postgres://postgres:postgres@127.0.0.1:5432/onedegree",
            ),
            ("GOOGLE_JWKS_URL", "https://evil.example/certs"),
        ]);
        assert!(Config::try_from_lookup(map_lookup(local_db_nonlocal_jwks)).is_err());

        let valid_test = HashMap::from([
            ("APP_ENV", "test"),
            ("CORS_ORIGIN", "http://localhost:3000"),
            (
                "DATABASE_URL",
                "postgres://postgres:postgres@localhost:5432/onedegree",
            ),
            ("MAILER", "file"),
            ("GOOGLE_JWKS_URL", "http://127.0.0.1:18080/certs"),
        ]);
        let cfg = Config::try_from_lookup(map_lookup(valid_test)).unwrap();
        assert_eq!(cfg.mailer, MailerKind::File);
        assert_eq!(
            cfg.google_jwks_url.as_deref(),
            Some("http://127.0.0.1:18080/certs")
        );

        // Development ignores GOOGLE_JWKS_URL and refuses MAILER=file
        let dev_jwks = HashMap::from([
            ("APP_ENV", "development"),
            ("CORS_ORIGIN", "http://localhost:3000"),
            ("GOOGLE_JWKS_URL", "http://127.0.0.1:18080/certs"),
        ]);
        let dev_cfg = Config::try_from_lookup(map_lookup(dev_jwks)).unwrap();
        assert!(dev_cfg.google_jwks_url.is_none());

        let dev_file = HashMap::from([
            ("APP_ENV", "development"),
            ("CORS_ORIGIN", "http://localhost:3000"),
            ("MAILER", "file"),
        ]);
        assert!(Config::try_from_lookup(map_lookup(dev_file)).is_err());
    }

    #[test]
    fn test_production_rejects_short_or_placeholder_jwt_secret() {
        let short_secret = HashMap::from([
            ("APP_ENV", "production"),
            ("CORS_ORIGIN", "https://1degree.fit"),
            ("DATABASE_URL", "postgres://u:p@db.example/app"),
            ("JWT_SECRET", "too-short"),
            ("MAILER", "resend"),
            ("RESEND_API_KEY", "re_dummy"),
            ("MAIL_FROM", "noreply@1degree.fit"),
            ("ADMIN_EMAILS", ""),
            ("WEB_BASE_URL", "https://1degree.fit"),
        ]);
        assert!(Config::try_from_lookup(map_lookup(short_secret)).is_err());

        let placeholder_secret = HashMap::from([
            ("APP_ENV", "staging"),
            ("CORS_ORIGIN", "https://staging.1degree.fit"),
            ("DATABASE_URL", "postgres://u:p@db.example/app"),
            (
                "JWT_SECRET",
                "replace-with-a-secure-random-secret-key-at-least-32-bytes-long",
            ),
            ("MAILER", "resend"),
            ("RESEND_API_KEY", "re_dummy"),
            ("MAIL_FROM", "noreply@1degree.fit"),
            ("ADMIN_EMAILS", ""),
            ("WEB_BASE_URL", "https://staging.1degree.fit"),
        ]);
        assert!(Config::try_from_lookup(map_lookup(placeholder_secret)).is_err());
    }

    #[test]
    fn test_trust_proxy_headers_defaults_false_and_parses_true() {
        let default_cfg = Config::try_from_lookup(map_lookup(HashMap::from([
            ("APP_ENV", "development"),
            ("CORS_ORIGIN", "http://localhost:3000"),
        ])))
        .unwrap();
        assert!(!default_cfg.trust_proxy_headers);
        assert_eq!(default_cfg.trusted_proxy_hops, 1);
        assert_eq!(default_cfg.trust_client_ip_header, None);

        let proxy_cfg = Config::try_from_lookup(map_lookup(HashMap::from([
            ("APP_ENV", "development"),
            ("CORS_ORIGIN", "http://localhost:3000"),
            ("TRUST_PROXY_HEADERS", "true"),
            ("TRUSTED_PROXY_HOPS", "2"),
            ("TRUST_CLIENT_IP_HEADER", "CF-Connecting-IP"),
        ])))
        .unwrap();
        assert!(proxy_cfg.trust_proxy_headers);
        assert_eq!(proxy_cfg.trusted_proxy_hops, 2);
        assert_eq!(
            proxy_cfg.trust_client_ip_header.as_deref(),
            Some("cf-connecting-ip")
        );

        for bad_hops in ["0", "-1", "abc", "17"] {
            let bad = HashMap::from([
                ("APP_ENV", "development"),
                ("CORS_ORIGIN", "http://localhost:3000"),
                ("TRUSTED_PROXY_HOPS", bad_hops),
            ]);
            assert!(
                Config::try_from_lookup(map_lookup(bad)).is_err(),
                "Expected TRUSTED_PROXY_HOPS='{bad_hops}' to reject"
            );
        }

        for bad_hdr in ["bad header", "x-forwarded-for", "X-Bad:Hdr"] {
            let bad = HashMap::from([
                ("APP_ENV", "development"),
                ("CORS_ORIGIN", "http://localhost:3000"),
                ("TRUST_CLIENT_IP_HEADER", bad_hdr),
            ]);
            assert!(
                Config::try_from_lookup(map_lookup(bad)).is_err(),
                "Expected TRUST_CLIENT_IP_HEADER='{bad_hdr}' to reject"
            );
        }
    }

    #[test]
    fn test_host_defaults_loopback_and_parses_explicit_ip() {
        let default_cfg = Config::try_from_lookup(map_lookup(HashMap::from([
            ("APP_ENV", "development"),
            ("CORS_ORIGIN", "http://localhost:3000"),
        ])))
        .unwrap();
        assert_eq!(default_cfg.host, IpAddr::V4(Ipv4Addr::LOCALHOST));
        assert_eq!(default_cfg.port, 8080);

        let container_cfg = Config::try_from_lookup(map_lookup(HashMap::from([
            ("APP_ENV", "development"),
            ("CORS_ORIGIN", "http://localhost:3000"),
            ("HOST", "0.0.0.0"),
            ("PORT", "9090"),
        ])))
        .unwrap();
        assert_eq!(container_cfg.host, IpAddr::V4(Ipv4Addr::UNSPECIFIED));
        assert_eq!(container_cfg.port, 9090);

        assert!(
            Config::try_from_lookup(map_lookup(HashMap::from([
                ("APP_ENV", "development"),
                ("CORS_ORIGIN", "http://localhost:3000"),
                ("HOST", "not-an-ip"),
            ])))
            .is_err()
        );
        assert!(
            Config::try_from_lookup(map_lookup(HashMap::from([
                ("APP_ENV", "development"),
                ("CORS_ORIGIN", "http://localhost:3000"),
                ("PORT", "0"),
            ])))
            .is_err()
        );
    }
}
