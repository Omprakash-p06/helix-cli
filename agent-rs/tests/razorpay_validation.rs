use agent_rs::razorpay::diagnosis::DiagnosisEngine;
use agent_rs::razorpay::events::{CustomerType, FailureCategory, PaymentEvent, PaymentMethod};
use agent_rs::razorpay::policy::PolicyEngine;

fn default_payment_event() -> PaymentEvent {
    PaymentEvent {
        payment_id: "PAY1000".to_string(),
        amount: 249900,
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
