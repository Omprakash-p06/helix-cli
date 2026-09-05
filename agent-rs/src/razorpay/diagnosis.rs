use crate::razorpay::events::{
    CustomerType, Diagnosis, FailureCategory, PaymentEvent, PolicyDecision, RecommendedAction,
};
use crate::razorpay::policy::PolicyEngine;
use chrono::Utc;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiagnosisToolInput {
    pub payment_id: String,
    pub amount: u64,
    pub method: String,
    pub reason: String,
    pub attempts: u32,
    pub customer_type: String,
    pub customer_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiagnosisToolOutput {
    pub diagnosis: String,
    pub confidence: f64,
    pub evidence: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct DiagnosisEngine {
    policy_engine: PolicyEngine,
}

impl Default for DiagnosisEngine {
    fn default() -> Self {
        Self::new(PolicyEngine::default())
    }
}

impl DiagnosisEngine {
    pub fn new(policy_engine: PolicyEngine) -> Self {
        Self { policy_engine }
    }

    pub fn diagnose(&self, event: &PaymentEvent) -> Diagnosis {
        let category = self.classify(event);
        let confidence = self.score_confidence(event, &category);
        let evidence = self.collect_evidence(event, &category);
        let decision = self.policy_engine.evaluate(event);

        let recommended_action = Some(match decision {
            PolicyDecision::AllowRetry => RecommendedAction::Retry,
            PolicyDecision::OfferAlternateMethod => RecommendedAction::AlternateMethod,
            PolicyDecision::Escalate => RecommendedAction::Escalate,
        });

        Diagnosis {
            diagnosis: category,
            confidence,
            evidence,
            recommended_action,
            timestamp: Utc::now().timestamp(),
        }
    }

    pub fn diagnose_from_llm_output(
        &self,
        event: &PaymentEvent,
        output: DiagnosisToolOutput,
    ) -> Diagnosis {
        let category = match output.diagnosis.to_uppercase().as_str() {
            "TRANSIENT_BANK_FAILURE" => FailureCategory::TRANSIENT_BANK_FAILURE,
            "NETWORK_TIMEOUT" => FailureCategory::NETWORK_TIMEOUT,
            "INSUFFICIENT_FUNDS" => FailureCategory::INSUFFICIENT_FUNDS,
            "FRAUD_SUSPECTED" => FailureCategory::FRAUD_SUSPECTED,
            "DUPLICATE_PAYMENT" => FailureCategory::DUPLICATE_PAYMENT,
            "CUSTOMER_ABANDONMENT" => FailureCategory::CUSTOMER_ABANDONMENT,
            "EXPIRED_PAYMENT" => FailureCategory::EXPIRED_PAYMENT,
            _ => FailureCategory::UNKNOWN_FAILURE,
        };

        let confidence = output.confidence.clamp(0.0, 1.0);
        let mut evidence = output.evidence;
        if evidence.is_empty() {
            evidence = self.collect_evidence(event, &category);
        }

        let preliminary_diagnosis = Diagnosis {
            diagnosis: category,
            confidence,
            evidence: evidence.clone(),
            recommended_action: None,
            timestamp: Utc::now().timestamp(),
        };

        let decision = self
            .policy_engine
            .evaluate_with_diagnosis(event, &preliminary_diagnosis);

        let recommended_action = Some(match decision {
            PolicyDecision::AllowRetry => RecommendedAction::Retry,
            PolicyDecision::OfferAlternateMethod => RecommendedAction::AlternateMethod,
            PolicyDecision::Escalate => RecommendedAction::Escalate,
        });

        Diagnosis {
            diagnosis: category,
            confidence,
            evidence,
            recommended_action,
            timestamp: Utc::now().timestamp(),
        }
    }

    pub fn create_tool_input(&self, event: &PaymentEvent) -> DiagnosisToolInput {
        DiagnosisToolInput {
            payment_id: event.payment_id.clone(),
            amount: event.amount,
            method: format!("{:?}", event.method),
            reason: format!("{:?}", event.reason),
            attempts: event.attempts,
            customer_type: format!("{:?}", event.customer_type),
            customer_id: event.customer_id.clone(),
        }
    }

    pub async fn diagnose_with_llm(
        &self,
        event: &PaymentEvent,
    ) -> Result<Diagnosis, String> {
        let tool_input = self.create_tool_input(event);
        let simulated_output = DiagnosisToolOutput {
            diagnosis: tool_input.reason.clone(),
            confidence: self.score_confidence(event, &event.reason),
            evidence: self.collect_evidence(event, &event.reason),
        };

        Ok(self.diagnose_from_llm_output(event, simulated_output))
    }

    /// Classifies the payment event failure category, applying heuristics if the reason is unknown.
    pub fn classify(&self, event: &PaymentEvent) -> FailureCategory {
        if event.reason == FailureCategory::UNKNOWN_FAILURE {
            if event.status.eq_ignore_ascii_case("EXPIRED") {
                FailureCategory::EXPIRED_PAYMENT
            } else if event.attempts > 3 {
                FailureCategory::NETWORK_TIMEOUT
            } else {
                FailureCategory::UNKNOWN_FAILURE
            }
        } else {
            event.reason
        }
    }

    fn score_confidence(&self, event: &PaymentEvent, category: &FailureCategory) -> f64 {
        let base_confidence = match category {
            FailureCategory::TRANSIENT_BANK_FAILURE => 0.93,
            FailureCategory::NETWORK_TIMEOUT => 0.90,
            FailureCategory::INSUFFICIENT_FUNDS => 0.85,
            FailureCategory::FRAUD_SUSPECTED => 0.88,
            FailureCategory::DUPLICATE_PAYMENT => 0.82,
            FailureCategory::CUSTOMER_ABANDONMENT => 0.78,
            FailureCategory::EXPIRED_PAYMENT => 0.80,
            FailureCategory::UNKNOWN_FAILURE => 0.50,
        };

        let attempt_penalty = if event.attempts > 2 {
            0.05 * (event.attempts as f64 - 2.0)
        } else {
            0.0
        };

        (base_confidence - attempt_penalty).clamp(0.0, 1.0)
    }

    fn collect_evidence(&self, event: &PaymentEvent, category: &FailureCategory) -> Vec<String> {
        let mut evidence = vec![];
        evidence.push(format!("Failure category: {:?}", category));
        evidence.push(format!("Payment method: {:?}", event.method));
        evidence.push(format!("Attempt #{}/3", event.attempts));

        match category {
            FailureCategory::TRANSIENT_BANK_FAILURE => {
                evidence.push("Issuer timeout detected".to_string());
                evidence.push("No fraud indicators found".to_string());
            }
            FailureCategory::NETWORK_TIMEOUT => {
                evidence.push("Network timeout from issuer".to_string());
            }
            FailureCategory::INSUFFICIENT_FUNDS => {
                evidence.push("Insufficient balance in account".to_string());
            }
            FailureCategory::FRAUD_SUSPECTED => {
                evidence.push("Fraud indicators present".to_string());
            }
            FailureCategory::DUPLICATE_PAYMENT => {
                evidence.push("Duplicate idempotency key detected".to_string());
            }
            FailureCategory::CUSTOMER_ABANDONMENT => {
                evidence.push("Customer dropped off during checkout".to_string());
            }
            FailureCategory::EXPIRED_PAYMENT => {
                evidence.push("Payment link / session expired".to_string());
            }
            FailureCategory::UNKNOWN_FAILURE => {
                evidence.push("Undetermined failure code".to_string());
            }
        }

        if event.customer_type == CustomerType::Returning {
            evidence.push("Returning customer with prior successful payments".to_string());
        } else if event.customer_type == CustomerType::VIP {
            evidence.push("VIP customer account in good standing".to_string());
        }

        evidence
    }
}
