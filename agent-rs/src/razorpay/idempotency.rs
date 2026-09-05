use crate::razorpay::events::PaymentEvent;
use std::collections::HashSet;

#[derive(Debug, Clone)]
pub struct IdempotencyStore {
    processed_keys: HashSet<String>,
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
            processed_keys: HashSet::new(),
            ttl_seconds,
        }
    }

    pub fn is_duplicate(&self, event: &PaymentEvent) -> bool {
        self.processed_keys.contains(&event.idempotency_key)
    }

    pub fn is_key_processed(&self, key: &str) -> bool {
        self.processed_keys.contains(key)
    }

    pub fn mark_processed(&mut self, event: &PaymentEvent) {
        self.processed_keys.insert(event.idempotency_key.clone());
    }

    pub fn mark_key_processed(&mut self, key: String) {
        self.processed_keys.insert(key);
    }

    pub fn cleanup_expired(&mut self, _events: &[PaymentEvent]) {
        // TTL-based cleanup hook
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
