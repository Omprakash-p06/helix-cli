use crate::razorpay::events::PaymentEvent;
use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone)]
pub struct IdempotencyStore {
    processed_keys: HashMap<String, i64>,
    ttl_seconds: i64,
}

impl Default for IdempotencyStore {
    fn default() -> Self {
        Self::new(3600)
    }
}

impl IdempotencyStore {
    pub fn new(ttl_seconds: i64) -> Self {
        Self {
            processed_keys: HashMap::new(),
            ttl_seconds,
        }
    }

    pub fn is_duplicate(&self, event: &PaymentEvent) -> bool {
        self.is_key_processed(&event.idempotency_key)
    }

    pub fn is_key_processed(&self, key: &str) -> bool {
        if let Some(&ts) = self.processed_keys.get(key) {
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            if now > 0 && ts > 0 && now - ts > self.ttl_seconds {
                return false;
            }
            true
        } else {
            false
        }
    }

    pub fn mark_processed(&mut self, event: &PaymentEvent) {
        let ts = if event.timestamp > 0 {
            event.timestamp
        } else {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0)
        };
        self.processed_keys.insert(event.idempotency_key.clone(), ts);
    }

    pub fn mark_key_processed(&mut self, key: String) {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        self.processed_keys.insert(key, now);
    }

    pub fn cleanup_expired(&mut self, _events: &[PaymentEvent]) {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        if now > 0 {
            let ttl = self.ttl_seconds;
            self.processed_keys.retain(|_, ts| *ts == 0 || (now - *ts) <= ttl);
        }
    }

    pub fn len(&self) -> usize {
        self.processed_keys.len()
    }

    pub fn is_empty(&self) -> bool {
        self.processed_keys.is_empty()
    }

    pub fn ttl_seconds(&self) -> i64 {
        self.ttl_seconds
    }
}
