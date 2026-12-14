use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

use crate::errors::ApiError;

const PRUNE_THRESHOLD: usize = 2048;
const MAX_TRACKED_KEYS: usize = 16384;

#[derive(Clone, Default)]
pub struct RateLimiter {
    attempts: Arc<Mutex<HashMap<String, Vec<Instant>>>>,
}

impl RateLimiter {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn check(
        &self,
        key: &str,
        max_attempts: usize,
        window: Duration,
    ) -> Result<(), ApiError> {
        let mut map = self.attempts.lock().await;
        let now = Instant::now();

        if !map.contains_key(key) && map.len() >= PRUNE_THRESHOLD {
            map.retain(|_, entries| {
                entries.retain(|&expires_at| expires_at > now);
                !entries.is_empty()
            });

            if map.len() >= MAX_TRACKED_KEYS {
                let overflow = map.len() - MAX_TRACKED_KEYS + 1;
                let mut candidates: Vec<(String, Instant)> = map
                    .iter()
                    .map(|(k, entries)| {
                        let max_exp = entries.iter().copied().max().unwrap_or(now);
                        (k.clone(), max_exp)
                    })
                    .collect();
                candidates.sort_by_key(|(_, exp)| *exp);
                for (evict_key, _) in candidates.into_iter().take(overflow) {
                    map.remove(&evict_key);
                }
            }
        }

        let entries = map.entry(key.to_string()).or_default();

        // Evict timestamps outside their window
        entries.retain(|&expires_at| expires_at > now);

        if entries.len() >= max_attempts {
            return Err(ApiError::TooManyRequests(
                "Too many requests. Please wait a moment before trying again.".into(),
            ));
        }

        entries.push(now + window);
        Ok(())
    }

    #[cfg(test)]
    pub async fn len(&self) -> usize {
        self.attempts.lock().await.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_rate_limiter_prunes_expired_keys_when_threshold_reached() {
        let limiter = RateLimiter::new();
        for i in 0..PRUNE_THRESHOLD {
            limiter
                .check(&format!("expired:{i}"), 5, Duration::from_millis(1))
                .await
                .unwrap();
        }
        tokio::time::sleep(Duration::from_millis(15)).await;

        limiter
            .check("fresh:key", 5, Duration::from_secs(60))
            .await
            .unwrap();
        assert_eq!(limiter.len().await, 1);
    }
}
