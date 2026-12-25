use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

use crate::errors::ApiError;

const PRUNE_THRESHOLD: usize = 2048;
const MAX_TRACKED_KEYS: usize = 16384;
const EVICT_BATCH_DIVISOR: usize = 10; // evict oldest ~10% in one pass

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

        if !map.contains_key(key) && map.len() >= MAX_TRACKED_KEYS {
            map.retain(|_, entries| {
                entries.retain(|&expires_at| expires_at > now);
                !entries.is_empty()
            });

            if map.len() >= MAX_TRACKED_KEYS {
                // Evict oldest/coldest ~10% in O(N) without sorting or cloning all keys.
                let batch = (MAX_TRACKED_KEYS / EVICT_BATCH_DIVISOR).max(1);
                let target_drop = (map.len() - MAX_TRACKED_KEYS + 1).max(batch);
                let mut scores: Vec<(usize, Instant)> = map
                    .values()
                    .map(|entries| {
                        let max_exp = entries.iter().copied().max().unwrap_or(now);
                        (entries.len(), max_exp)
                    })
                    .collect();
                let nth = target_drop.saturating_sub(1).min(scores.len() - 1);
                scores.select_nth_unstable(nth);
                let cutoff = scores[nth];

                let mut dropped = 0usize;
                map.retain(|_, entries| {
                    if dropped >= target_drop {
                        return true;
                    }
                    let max_exp = entries.iter().copied().max().unwrap_or(now);
                    if (entries.len(), max_exp) <= cutoff {
                        dropped += 1;
                        false
                    } else {
                        true
                    }
                });
            }
        } else if !map.contains_key(key) && map.len() == PRUNE_THRESHOLD {
            map.retain(|_, entries| {
                entries.retain(|&expires_at| expires_at > now);
                !entries.is_empty()
            });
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

    #[cfg(test)]
    pub async fn is_empty(&self) -> bool {
        self.attempts.lock().await.is_empty()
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

    #[tokio::test]
    async fn test_rate_limiter_preserves_hot_key_under_20000_distinct_keys() {
        let limiter = RateLimiter::new();
        for _ in 0..5 {
            limiter
                .check("hot:attacker", 5, Duration::from_secs(60))
                .await
                .unwrap();
        }
        assert!(
            limiter
                .check("hot:attacker", 5, Duration::from_secs(60))
                .await
                .is_err()
        );

        let t0 = Instant::now();
        for i in 0..20_000 {
            limiter
                .check(&format!("cold:{i}"), 5, Duration::from_secs(60))
                .await
                .unwrap();
        }
        let elapsed_ms = t0.elapsed().as_millis();
        eprintln!("RateLimiter 20,000 distinct keys elapsed: {elapsed_ms} ms");

        assert!(limiter.len().await <= MAX_TRACKED_KEYS);
        assert!(
            limiter
                .check("hot:attacker", 5, Duration::from_secs(60))
                .await
                .is_err(),
            "Eviction must not reset a saturated active key under a 20k distinct-key flood"
        );
        assert!(
            elapsed_ms < 1000,
            "RateLimiter 20k distinct keys took too long: {elapsed_ms} ms"
        );
    }
}
