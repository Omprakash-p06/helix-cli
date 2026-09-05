use crate::razorpay::events::{
    CustomerType, FailureCategory, PaymentBatch, PaymentEvent, PaymentMethod,
};
use std::time::{SystemTime, UNIX_EPOCH};

/// A fast, lightweight deterministic pseudo-random number generator (SplitMix64).
#[derive(Debug, Clone)]
pub struct SimpleRng {
    state: u64,
}

impl SimpleRng {
    pub fn new(seed: u64) -> Self {
        Self {
            state: if seed == 0 { 0x9e3779b97f4a7c15 } else { seed },
        }
    }

    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        z ^ (z >> 31)
    }

    pub fn gen_range_u64(&mut self, min: u64, max: u64) -> u64 {
        if min >= max {
            return min;
        }
        let range = max - min + 1;
        min + (self.next_u64() % range)
    }

    pub fn gen_range_u32(&mut self, min: u32, max: u32) -> u32 {
        if min >= max {
            return min;
        }
        let range = (max - min + 1) as u64;
        min + (self.next_u64() % range) as u32
    }

    pub fn choose<'a, T>(&mut self, slice: &'a [T]) -> Option<&'a T> {
        if slice.is_empty() {
            None
        } else {
            let idx = (self.next_u64() % slice.len() as u64) as usize;
            Some(&slice[idx])
        }
    }

    pub fn choose_weighted<'a, T>(&mut self, items: &'a [T], weights: &[u32]) -> Option<&'a T> {
        if items.is_empty() || items.len() != weights.len() {
            return None;
        }
        let total_weight: u64 = weights.iter().map(|&w| w as u64).sum();
        if total_weight == 0 {
            return None;
        }
        let mut roll = self.next_u64() % total_weight;
        for (item, &weight) in items.iter().zip(weights.iter()) {
            if roll < weight as u64 {
                return Some(item);
            }
            roll -= weight as u64;
        }
        items.last()
    }
}

pub struct Simulator {
    rng: SimpleRng,
}

impl Default for Simulator {
    fn default() -> Self {
        Self::new()
    }
}

impl Simulator {
    pub fn new() -> Self {
        let seed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(123456789);
        Self {
            rng: SimpleRng::new(seed),
        }
    }

    pub fn with_seed(seed: u64) -> Self {
        Self {
            rng: SimpleRng::new(seed),
        }
    }

    pub fn generate_batch(&mut self, count: usize) -> PaymentBatch {
        let mut events = Vec::with_capacity(count);
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(1700000000);

        let categories = FailureCategory::VARIANTS;
        // Weights: Transient bank (30%), Network timeout (20%), Insufficient funds (15%),
        // Fraud (5%), Duplicate (5%), Abandonment (10%), Expired (10%), Unknown (5%)
        let weights = [30, 20, 15, 5, 5, 10, 10, 5];

        for i in 0..count {
            // To ensure all 8 categories are represented even in small batches,
            // the first 8 events guarantee one of each category.
            let category = if i < categories.len() && i < count {
                categories[i]
            } else {
                *self.rng.choose_weighted(categories, &weights).unwrap_or(&FailureCategory::TRANSIENT_BANK_FAILURE)
            };

            let event = self.generate_event(i, category, now);
            events.push(event);
        }

        PaymentBatch {
            events,
            generated_at: now,
        }
    }

    fn generate_event(&mut self, index: usize, category: FailureCategory, timestamp: i64) -> PaymentEvent {
        let methods = [
            PaymentMethod::UPI,
            PaymentMethod::Card,
            PaymentMethod::NetBanking,
            PaymentMethod::Wallet,
            PaymentMethod::EMI,
        ];
        let customer_types = [CustomerType::New, CustomerType::Returning, CustomerType::VIP];

        let method = *self.rng.choose(&methods).unwrap_or(&PaymentMethod::UPI);
        let customer_type = *self.rng.choose(&customer_types).unwrap_or(&CustomerType::New);

        let attempts = match category {
            FailureCategory::TRANSIENT_BANK_FAILURE | FailureCategory::NETWORK_TIMEOUT => {
                self.rng.gen_range_u32(1, 3)
            }
            FailureCategory::FRAUD_SUSPECTED | FailureCategory::DUPLICATE_PAYMENT => {
                self.rng.gen_range_u32(1, 2)
            }
            _ => 1,
        };

        let amount = self.rng.gen_range_u64(1000, 50000); // 1000 to 50000 paise (₹10 to ₹500)

        PaymentEvent {
            payment_id: format!("PAY{:06}", index + 1000),
            amount,
            currency: "INR".to_string(),
            method,
            status: "FAILED".to_string(),
            reason: category,
            customer_id: format!("CUST{:05}", self.rng.gen_range_u32(10000, 99999)),
            customer_type,
            attempts,
            timestamp,
            idempotency_key: format!("IDK{:012}", index + 1),
        }
    }
}
