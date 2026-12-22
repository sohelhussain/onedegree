use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode, decode_header};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tokio::sync::RwLock;

use crate::errors::ApiError;

const GOOGLE_CERTS_URL: &str = "https://www.googleapis.com/oauth2/v3/certs";
const JWKS_HTTP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);
const JWKS_CACHE_TTL: std::time::Duration = std::time::Duration::from_secs(3600);
const JWKS_MIN_REFRESH_INTERVAL: std::time::Duration = std::time::Duration::from_secs(60);

#[derive(Debug, Clone, Deserialize)]
pub struct JwkKey {
    pub kid: String,
    pub kty: String,
    pub alg: Option<String>,
    pub n: String,
    pub e: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct JwksResponse {
    pub keys: Vec<JwkKey>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GoogleIdTokenPayload {
    pub iss: String,
    pub aud: String,
    pub sub: String,
    pub exp: usize,
    pub email: Option<String>,
    pub email_verified: Option<bool>,
    pub name: Option<String>,
    pub picture: Option<String>,
}

#[derive(Debug, Clone)]
pub struct GoogleClaims {
    pub sub: String,
    pub email: Option<String>,
    pub email_verified: Option<bool>,
    pub name: Option<String>,
    pub picture: Option<String>,
}

#[derive(Default)]
struct KeyCacheState {
    keys: Option<(std::time::Instant, Vec<JwkKey>)>,
    last_refresh_attempt: Option<std::time::Instant>,
    last_error: Option<(std::time::Instant, String)>,
}

#[derive(Clone)]
pub struct GoogleVerifier {
    client_id: String,
    jwks_url: String,
    http_client: Client,
    keys_cache: Arc<RwLock<KeyCacheState>>,
    refresh_lock: Arc<tokio::sync::Mutex<()>>,
}

impl GoogleVerifier {
    pub fn new(client_id: String) -> Self {
        Self::with_jwks_url(client_id, None)
    }

    pub fn with_jwks_url(client_id: String, jwks_url: Option<String>) -> Self {
        let http_client = Client::builder()
            .connect_timeout(JWKS_HTTP_TIMEOUT)
            .timeout(JWKS_HTTP_TIMEOUT)
            .build()
            .unwrap_or_default();
        Self {
            client_id,
            jwks_url: jwks_url.unwrap_or_else(|| GOOGLE_CERTS_URL.to_string()),
            http_client,
            keys_cache: Arc::new(RwLock::new(KeyCacheState::default())),
            refresh_lock: Arc::new(tokio::sync::Mutex::new(())),
        }
    }

    async fn get_keys(&self) -> Result<Vec<JwkKey>, ApiError> {
        {
            let cache = self.keys_cache.read().await;
            if let Some((fetched_at, keys)) = &cache.keys
                && fetched_at.elapsed() < JWKS_CACHE_TTL
            {
                return Ok(keys.clone());
            }
            if let Some((failed_at, ref msg)) = cache.last_error
                && failed_at.elapsed() < JWKS_MIN_REFRESH_INTERVAL
            {
                return Err(ApiError::Internal(msg.clone()));
            }
        }

        self.refresh_keys().await
    }

    async fn refresh_keys(&self) -> Result<Vec<JwkKey>, ApiError> {
        // Single-flight coalescing so concurrent cache misses share at most one fetch.
        let _guard = self.refresh_lock.lock().await;
        {
            let cache = self.keys_cache.read().await;
            if let Some(last_attempt) = cache.last_refresh_attempt
                && last_attempt.elapsed() < JWKS_MIN_REFRESH_INTERVAL
            {
                if let Some((_, keys)) = &cache.keys {
                    return Ok(keys.clone());
                }
                if let Some((_, ref msg)) = cache.last_error {
                    return Err(ApiError::Internal(msg.clone()));
                }
            }
        }

        {
            let mut cache = self.keys_cache.write().await;
            cache.last_refresh_attempt = Some(std::time::Instant::now());
        }

        let res = match self.http_client.get(&self.jwks_url).send().await {
            Ok(r) => r,
            Err(e) => {
                let msg = format!("Failed to fetch Google JWKS: {}", e);
                let mut cache = self.keys_cache.write().await;
                cache.last_error = Some((std::time::Instant::now(), msg.clone()));
                return Err(ApiError::Internal(msg));
            }
        };

        if !res.status().is_success() {
            let msg = format!("Failed to fetch Google JWKS: HTTP {}", res.status());
            let mut cache = self.keys_cache.write().await;
            cache.last_error = Some((std::time::Instant::now(), msg.clone()));
            return Err(ApiError::Internal(msg));
        }

        let jwks = match res.json::<JwksResponse>().await {
            Ok(j) => j,
            Err(e) => {
                let msg = format!("Failed to parse Google JWKS: {}", e);
                let mut cache = self.keys_cache.write().await;
                cache.last_error = Some((std::time::Instant::now(), msg.clone()));
                return Err(ApiError::Internal(msg));
            }
        };

        let mut cache = self.keys_cache.write().await;
        cache.keys = Some((std::time::Instant::now(), jwks.keys.clone()));
        cache.last_error = None;

        Ok(jwks.keys)
    }

    pub async fn verify(&self, id_token: &str) -> Result<GoogleClaims, ApiError> {
        if id_token.len() > crate::auth::jwt::MAX_TOKEN_BYTES {
            return Err(ApiError::Unauthorized("Invalid Google ID token".into()));
        }

        // 1. Parse token header to retrieve `kid`
        let header = decode_header(id_token)
            .map_err(|e| ApiError::BadRequest(format!("Invalid Google ID token header: {}", e)))?;

        let kid = header
            .kid
            .ok_or_else(|| ApiError::BadRequest("Missing 'kid' in ID token header".into()))?;

        // 2. Find matching key in cache
        let mut keys = self.get_keys().await?;
        let mut key = keys.iter().find(|k| k.kid == kid).cloned();

        // If not found in cache, force refresh once
        if key.is_none() {
            keys = self.refresh_keys().await?;
            key = keys.into_iter().find(|k| k.kid == kid);
        }

        let jwk = key.ok_or_else(|| {
            ApiError::Unauthorized("No matching Google public key found for token 'kid'".into())
        })?;

        // 3. Build decoding key from RSA components (n, e)
        let decoding_key = DecodingKey::from_rsa_components(&jwk.n, &jwk.e).map_err(|e| {
            ApiError::Internal(format!("Failed to construct RSA decoding key: {}", e))
        })?;

        // 4. Configure strict validation (algorithm, iss, aud, exp, required claims)
        let mut validation = Validation::new(Algorithm::RS256);
        validation.set_issuer(&["https://accounts.google.com", "accounts.google.com"]);
        validation.set_audience(&[&self.client_id]);
        validation.set_required_spec_claims(&["exp", "iss", "aud", "sub"]);
        validation.validate_exp = true;

        // 5. Decode and verify signature
        let token_data = decode::<GoogleIdTokenPayload>(id_token, &decoding_key, &validation)
            .map_err(|e| {
                ApiError::Unauthorized(format!("Google ID token verification failed: {}", e))
            })?;

        Ok(GoogleClaims {
            sub: token_data.claims.sub,
            email: token_data.claims.email,
            email_verified: token_data.claims.email_verified,
            name: token_data.claims.name,
            picture: token_data.claims.picture,
        })
    }
}
