use crate::razorpay::events::{
    Diagnosis, FailureCategory, PaymentEvent,
};
pub use crate::razorpay::events::{PolicyConfig, PolicyDecision};
use std::collections::HashSet;

#[derive(Debug, Clone)]
pub struct PolicyEngine {
    config: PolicyConfig,
}

impl Default for PolicyEngine {
    fn default() -> Self {
        Self::new(PolicyConfig::default())
    }
}

impl PolicyEngine {
    pub fn new(config: PolicyConfig) -> Self {
        Self { config }
    }

    pub fn evaluate(&self, event: &PaymentEvent) -> PolicyDecision {
        self.evaluate_with_diagnosis(
            event,
            &Diagnosis {
                diagnosis: event.reason,
                confidence: 1.0,
                evidence: vec![],
                recommended_action: None,
                timestamp: 0,
            },
        )
    }

    pub fn evaluate_with_diagnosis(
        &self,
        event: &PaymentEvent,
        diagnosis: &Diagnosis,
    ) -> PolicyDecision {
        // Rule 1: FRAUD_SUSPECTED always escalates immediately
        if event.reason == FailureCategory::FRAUD_SUSPECTED {
            return PolicyDecision::Escalate;
        }

        // Rule 2: DUPLICATE_PAYMENT always escalates
        if event.reason == FailureCategory::DUPLICATE_PAYMENT {
            return PolicyDecision::Escalate;
        }

        // Rule 3: INSUFFICIENT_FUNDS offers alternate method
        if event.reason == FailureCategory::INSUFFICIENT_FUNDS {
            return PolicyDecision::OfferAlternateMethod;
        }

        // Rule 4: CUSTOMER_ABANDONMENT escalates
        if event.reason == FailureCategory::CUSTOMER_ABANDONMENT {
            return PolicyDecision::Escalate;
        }

        // Rule 5: EXPIRED_PAYMENT escalates
        if event.reason == FailureCategory::EXPIRED_PAYMENT {
            return PolicyDecision::Escalate;
        }

        // Rule 6: UNKNOWN_FAILURE escalates (insufficient info)
        if event.reason == FailureCategory::UNKNOWN_FAILURE {
            return PolicyDecision::Escalate;
        }

        // Rule 7: Check retry limits
        if event.attempts >= self.config.max_retries {
            return PolicyDecision::Escalate;
        }

        // Rule 8: Check amount bounds
        if event.amount < self.config.min_amount_for_recovery
            || event.amount > self.config.max_amount_for_recovery
        {
            return PolicyDecision::Escalate;
        }

        // Rule 9: Check confidence threshold
        if diagnosis.confidence < self.config.risk_threshold {
            return PolicyDecision::Escalate;
        }

        // Rule 10: TRANSIENT_BANK_FAILURE and NETWORK_TIMEOUT are retry candidates
        if event.reason == FailureCategory::TRANSIENT_BANK_FAILURE
            || event.reason == FailureCategory::NETWORK_TIMEOUT
        {
            return PolicyDecision::AllowRetry;
        }

        // Default: escalate for safety
        PolicyDecision::Escalate
    }

    pub fn is_retry_allowed(&self, event: &PaymentEvent) -> bool {
        self.evaluate(event) == PolicyDecision::AllowRetry
    }

    pub fn is_idempotency_valid(
        &self,
        event: &PaymentEvent,
        processed_keys: &HashSet<String>,
    ) -> bool {
        !processed_keys.contains(&event.idempotency_key)
    }

    pub fn config(&self) -> &PolicyConfig {
        &self.config
    }
}
