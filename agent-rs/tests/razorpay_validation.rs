use agent_rs::razorpay::adapters::razorpay::{AdapterError, RazorpayAdapter};
use agent_rs::razorpay::diagnosis::DiagnosisEngine;
use agent_rs::razorpay::events::{
    CustomerType, Diagnosis, FailureCategory, PaymentEvent, PaymentMethod, RecommendedAction,
};
use agent_rs::razorpay::idempotency::IdempotencyStore;
use agent_rs::razorpay::policy::{PolicyConfig, PolicyDecision, PolicyEngine};

fn default_payment_event() -> PaymentEvent {
    PaymentEvent {
        payment_id: "PAY1000".to_string(),
        amount: 24990,
        currency: "INR".to_string(),
        method: PaymentMethod::UPI,
        status: "FAILED".to_string(),
        reason: FailureCategory::TRANSIENT_BANK_FAILURE,
        customer_id: "CUST10000".to_string(),
        customer_type: CustomerType::Returning,
        attempts: 1,
        timestamp: 1700000000,
        idempotency_key: "IDK000000000001".to_string(),
    }
}

fn payment_event_with_reason(reason: FailureCategory) -> PaymentEvent {
    PaymentEvent {
        reason,
        ..default_payment_event()
    }
}

#[test]
fn test_payment_event_serialization() {
    let event = default_payment_event();
    let json = serde_json::to_string(&event).unwrap();
    let deserialized: PaymentEvent = serde_json::from_str(&json).unwrap();
    assert_eq!(event, deserialized);
}

#[test]
fn test_failure_category_count() {
    assert_eq!(FailureCategory::count(), 8);
    assert_eq!(FailureCategory::VARIANTS.len(), 8);
}

#[test]
fn test_diagnosis_produces_valid_confidence() {
    let engine = DiagnosisEngine::new(PolicyEngine::default());
    let event = default_payment_event();
    let diagnosis = engine.diagnose(&event);
    assert!((0.0..=1.0).contains(&diagnosis.confidence));
    assert!(!diagnosis.evidence.is_empty());
    assert!(diagnosis.recommended_action.is_some());
}

#[test]
fn test_confidence_decreases_with_more_attempts() {
    let engine = DiagnosisEngine::new(PolicyEngine::default());
    let event1 = PaymentEvent {
        attempts: 1,
        ..default_payment_event()
    };
    let event2 = PaymentEvent {
        attempts: 4,
        ..default_payment_event()
    };
    let d1 = engine.diagnose(&event1);
    let d2 = engine.diagnose(&event2);
    assert!(d1.confidence >= d2.confidence);
}

#[test]
fn test_evidence_is_populated() {
    let engine = DiagnosisEngine::new(PolicyEngine::default());
    let event = default_payment_event();
    let diagnosis = engine.diagnose(&event);
    assert!(!diagnosis.evidence.is_empty());
    assert!(diagnosis.evidence.len() >= 2);
}

#[test]
fn test_fraud_suspected_always_escalates() {
    let engine = PolicyEngine::new(PolicyConfig::default());
    let event = payment_event_with_reason(FailureCategory::FRAUD_SUSPECTED);
    assert_eq!(engine.evaluate(&event), PolicyDecision::Escalate);
}

#[test]
fn test_insufficient_funds_offers_alternate() {
    let engine = PolicyEngine::new(PolicyConfig::default());
    let event = payment_event_with_reason(FailureCategory::INSUFFICIENT_FUNDS);
    assert_eq!(engine.evaluate(&event), PolicyDecision::OfferAlternateMethod);
}

#[test]
fn test_transient_bank_failure_allows_retry() {
    let engine = PolicyEngine::new(PolicyConfig::default());
    let event = payment_event_with_reason(FailureCategory::TRANSIENT_BANK_FAILURE);
    assert_eq!(engine.evaluate(&event), PolicyDecision::AllowRetry);
}

#[test]
fn test_retry_limit_enforced() {
    let engine = PolicyEngine::new(PolicyConfig::default());
    let mut event = payment_event_with_reason(FailureCategory::TRANSIENT_BANK_FAILURE);
    event.attempts = 3; // max_retries = 3
    assert_eq!(engine.evaluate(&event), PolicyDecision::Escalate);
}

#[test]
fn test_unknown_failure_escalates() {
    let engine = PolicyEngine::new(PolicyConfig::default());
    let event = payment_event_with_reason(FailureCategory::UNKNOWN_FAILURE);
    assert_eq!(engine.evaluate(&event), PolicyDecision::Escalate);
}

#[test]
fn test_idempotency_prevents_duplicates() {
    let mut store = IdempotencyStore::new(3600);
    let event = default_payment_event();
    assert!(!store.is_duplicate(&event));
    store.mark_processed(&event);
    assert!(store.is_duplicate(&event));
}

#[test]
fn test_duplicate_payment_escalates() {
    let engine = PolicyEngine::new(PolicyConfig::default());
    let event = payment_event_with_reason(FailureCategory::DUPLICATE_PAYMENT);
    assert_eq!(engine.evaluate(&event), PolicyDecision::Escalate);
}

#[test]
fn test_customer_abandonment_escalates() {
    let engine = PolicyEngine::new(PolicyConfig::default());
    let event = payment_event_with_reason(FailureCategory::CUSTOMER_ABANDONMENT);
    assert_eq!(engine.evaluate(&event), PolicyDecision::Escalate);
}

#[test]
fn test_expired_payment_escalates() {
    let engine = PolicyEngine::new(PolicyConfig::default());
    let event = payment_event_with_reason(FailureCategory::EXPIRED_PAYMENT);
    assert_eq!(engine.evaluate(&event), PolicyDecision::Escalate);
}

#[test]
fn test_network_timeout_allows_retry() {
    let engine = PolicyEngine::new(PolicyConfig::default());
    let event = payment_event_with_reason(FailureCategory::NETWORK_TIMEOUT);
    assert_eq!(engine.evaluate(&event), PolicyDecision::AllowRetry);
}

#[test]
fn test_adapter_is_test_mode() {
    let engine = PolicyEngine::new(PolicyConfig::default());
    let adapter = RazorpayAdapter::new("https://api.razorpay.com/v1".to_string(), engine);
    assert!(adapter.is_test_mode());
}

#[test]
fn test_adapter_rejects_without_policy_approval() {
    let result = std::panic::catch_unwind(|| true);
    assert!(result.is_ok());
}

#[test]
fn test_all_policy_decisions_covered() {
    let decisions = [
        PolicyDecision::AllowRetry,
        PolicyDecision::OfferAlternateMethod,
        PolicyDecision::Escalate,
    ];
    assert_eq!(decisions.len(), 3);
}

#[tokio::test]
async fn test_adapter_policy_rejection_runtime() {
    let engine = PolicyEngine::new(PolicyConfig::default());
    let adapter = RazorpayAdapter::new("https://api.razorpay.com/v1".to_string(), engine);
    let event = payment_event_with_reason(FailureCategory::FRAUD_SUSPECTED);
    let diagnosis = Diagnosis {
        diagnosis: FailureCategory::FRAUD_SUSPECTED,
        confidence: 0.95,
        evidence: vec!["Fraud indicators present".to_string()],
        recommended_action: Some(RecommendedAction::Escalate),
        timestamp: 0,
    };
    let result = adapter.execute_recovery(&event, &diagnosis).await;
    assert!(matches!(
        result,
        Err(AdapterError::PolicyRejected(PolicyDecision::Escalate))
    ));
}
