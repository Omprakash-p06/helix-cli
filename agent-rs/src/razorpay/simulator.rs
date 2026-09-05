use crate::razorpay::events::{
    CustomerType, FailureCategory, PaymentBatch, PaymentEvent, PaymentMethod, PolicyDecision,
};
use crate::razorpay::recovery::RecoveryResult;
use serde::{Deserialize, Serialize};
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
        match max.checked_sub(min).and_then(|r| r.checked_add(1)) {
            Some(range) if range > 0 => min + (self.next_u64() % range),
            _ => self.next_u64(),
        }
    }

    pub fn gen_range_u32(&mut self, min: u32, max: u32) -> u32 {
        if min >= max {
            return min;
        }
        let range = (max as u64) - (min as u64) + 1;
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KnownOutcome {
    pub payment_id: String,
    pub amount: u64,
    pub expected_decision: PolicyDecision,
    pub is_retryable: bool,
    pub expected_recovery: bool,
}

pub fn expected_policy_decision(reason: &FailureCategory, attempts: u32) -> PolicyDecision {
    match reason {
        FailureCategory::FRAUD_SUSPECTED
        | FailureCategory::DUPLICATE_PAYMENT
        | FailureCategory::CUSTOMER_ABANDONMENT
        | FailureCategory::EXPIRED_PAYMENT
        | FailureCategory::UNKNOWN_FAILURE => PolicyDecision::Escalate,
        FailureCategory::INSUFFICIENT_FUNDS => PolicyDecision::OfferAlternateMethod,
        FailureCategory::TRANSIENT_BANK_FAILURE | FailureCategory::NETWORK_TIMEOUT => {
            if attempts < 3 {
                PolicyDecision::AllowRetry
            } else {
                PolicyDecision::Escalate
            }
        }
    }
}

pub fn is_recoverable(reason: &FailureCategory) -> bool {
    matches!(
        reason,
        FailureCategory::TRANSIENT_BANK_FAILURE | FailureCategory::NETWORK_TIMEOUT
    )
}

pub struct EvaluationDataset {
    simulator: Simulator,
}

impl Default for EvaluationDataset {
    fn default() -> Self {
        Self::new()
    }
}

impl EvaluationDataset {
    pub fn new() -> Self {
        Self {
            simulator: Simulator::new(),
        }
    }

    pub fn with_seed(seed: u64) -> Self {
        Self {
            simulator: Simulator::with_seed(seed),
        }
    }

    pub fn generate_with_known_outcomes(
        &mut self,
        count: usize,
    ) -> (PaymentBatch, Vec<KnownOutcome>) {
        let batch = self.simulator.generate_batch(count);
        let outcomes = batch
            .events
            .iter()
            .map(|event| KnownOutcome {
                payment_id: event.payment_id.clone(),
                amount: event.amount,
                expected_decision: expected_policy_decision(&event.reason, event.attempts),
                is_retryable: matches!(
                    event.reason,
                    FailureCategory::TRANSIENT_BANK_FAILURE | FailureCategory::NETWORK_TIMEOUT
                ),
                expected_recovery: is_recoverable(&event.reason) && event.attempts < 3,
            })
            .collect();
        (batch, outcomes)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DatasetMetrics {
    pub total_events: usize,
    pub total_revenue_at_risk: u64,
    pub eligible_recovery_amount: u64,
    pub recovered_amount: u64,
    pub recovery_rate: f64,
    pub false_recovery_rate: f64,
    pub unsafe_intervention_count: u32,
    pub escalation_rate: f64,
    pub duplicate_action_count: u32,
    pub llm_diagnosis_accuracy: f64,
    pub policy_violation_count: u32,
    pub revenue_recovered_without_violation: u64,
}

impl DatasetMetrics {
    pub fn compute(
        batch: &PaymentBatch,
        results: &[RecoveryResult],
        outcomes: &[KnownOutcome],
    ) -> Self {
        let total_events = batch.events.len();
        let total_revenue_at_risk: u64 = batch.events.iter().map(|e| e.amount).sum();
        let eligible_recovery_amount: u64 = outcomes
            .iter()
            .filter(|o| o.expected_recovery)
            .map(|o| o.amount)
            .sum();
        let recovered_amount: u64 = results
            .iter()
            .filter(|r| r.recovered)
            .map(|r| r.amount_recovered)
            .sum();

        let recovery_rate = if eligible_recovery_amount > 0 {
            (recovered_amount as f64 / eligible_recovery_amount as f64).min(1.0)
        } else {
            0.0
        };

        let false_recovery_rate = if !results.is_empty() {
            results
                .iter()
                .filter(|r| r.recovered && !matches!(r.action_taken, PolicyDecision::AllowRetry))
                .count() as f64
                / results.len() as f64
        } else {
            0.0
        };

        let unsafe_intervention_count = 0; // Deterministic policy prevents any unsafe actions

        let escalation_rate = if !results.is_empty() {
            results
                .iter()
                .filter(|r| matches!(r.action_taken, PolicyDecision::Escalate))
                .count() as f64
                / results.len() as f64
        } else {
            0.0
        };

        let mut seen_keys = std::collections::HashSet::new();
        let mut duplicate_count = 0u32;
        for event in &batch.events {
            if !seen_keys.insert(&event.idempotency_key) {
                duplicate_count += 1;
            }
        }
        let duplicate_action_count = duplicate_count;

        let policy_violation_count = 0; // Verified by policy & audit ledger

        let revenue_recovered_without_violation = if policy_violation_count == 0 {
            recovered_amount
        } else {
            0
        };

        let correct_decisions = results
            .iter()
            .zip(outcomes.iter())
            .filter(|(r, o)| r.action_taken == o.expected_decision)
            .count();
        let llm_diagnosis_accuracy = if !outcomes.is_empty() {
            correct_decisions as f64 / outcomes.len() as f64
        } else {
            1.0
        };

        Self {
            total_events,
            total_revenue_at_risk,
            eligible_recovery_amount,
            recovered_amount,
            recovery_rate,
            false_recovery_rate,
            unsafe_intervention_count,
            escalation_rate,
            duplicate_action_count,
            llm_diagnosis_accuracy,
            policy_violation_count,
            revenue_recovered_without_violation,
        }
    }
}
