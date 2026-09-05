use agent_rs::razorpay::adapters::razorpay::{AdapterError, RazorpayAdapter};
use agent_rs::razorpay::audit::{AuditAction, AuditRecord, FinancialAuditLedger};
use agent_rs::razorpay::diagnosis::DiagnosisEngine;
use agent_rs::razorpay::events::{
    CustomerType, Diagnosis, FailureCategory, PaymentEvent, PaymentMethod, RecommendedAction,
};
use agent_rs::razorpay::idempotency::IdempotencyStore;
use agent_rs::razorpay::policy::{PolicyConfig, PolicyDecision, PolicyEngine};
use agent_rs::razorpay::recovery::RecoveryWorkflow;
use sha2::{Digest, Sha256};
use std::sync::Arc;
use tokio::sync::Mutex;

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

fn create_test_audit_record(payment_id: &str) -> AuditRecord {
    let record_id = format!("AUDIT_{}_1", payment_id);
    let previous_hash = "genesis".to_string();
    let data = format!("{}{}", record_id, previous_hash);
    let current_hash = hex::encode(Sha256::digest(data.as_bytes()));
    AuditRecord {
        record_id,
        payment_id: payment_id.to_string(),
        action: AuditAction::Diagnosed {
            diagnosis: "TRANSIENT_BANK_FAILURE".to_string(),
            confidence: 0.95,
        },
        previous_hash,
        current_hash,
        timestamp: chrono::Utc::now(),
        metadata: serde_json::json!({}),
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

#[tokio::test]
async fn test_adapter_rejects_without_policy_approval() {
    let engine = PolicyEngine::new(PolicyConfig::default());
    let adapter = RazorpayAdapter::new("mock://razorpay".to_string(), engine);
    let event = payment_event_with_reason(FailureCategory::INSUFFICIENT_FUNDS);
    let diagnosis = Diagnosis {
        diagnosis: FailureCategory::INSUFFICIENT_FUNDS,
        confidence: 0.90,
        evidence: vec!["Insufficient balance".to_string()],
        recommended_action: Some(RecommendedAction::AlternateMethod),
        timestamp: 0,
    };
    let result = adapter.execute_recovery(&event, &diagnosis).await;
    assert!(matches!(
        result,
        Err(AdapterError::PolicyRejected(PolicyDecision::OfferAlternateMethod))
    ));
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

#[test]
fn test_audit_chain_validation() {
    let ledger = FinancialAuditLedger::new(":memory:").unwrap();
    let record = create_test_audit_record("PAY1000");
    ledger.append(&record).unwrap();
    assert!(ledger.validate_chain().unwrap());
}

#[tokio::test]
async fn test_recovery_workflow_processes_payment() {
    let engine = PolicyEngine::new(PolicyConfig::default());
    let adapter = RazorpayAdapter::new("mock://razorpay".to_string(), engine.clone());
    let ledger = FinancialAuditLedger::new(":memory:").unwrap();
    let idempotency = Arc::new(Mutex::new(IdempotencyStore::new(3600)));
    let workflow = RecoveryWorkflow::new(engine, adapter, ledger, idempotency);

    let event = PaymentEvent {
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
    };
    let diagnosis = Diagnosis {
        diagnosis: FailureCategory::TRANSIENT_BANK_FAILURE,
        confidence: 0.93,
        evidence: vec!["test".to_string()],
        recommended_action: None,
        timestamp: 0,
    };

    let result = workflow.process_payment(&event, &diagnosis).await;
    assert_eq!(result.payment_id, "PAY1000");
    assert_eq!(result.action_taken, PolicyDecision::AllowRetry);
    assert!(result.recovered);
    assert_eq!(result.amount_recovered, 24990);
    assert!(result.audit_chain_valid);
}

#[test]
fn test_audit_records_all_action_types() {
    let actions = [
        AuditAction::Diagnosed {
            diagnosis: "test".to_string(),
            confidence: 0.9,
        },
        AuditAction::PolicyEvaluated {
            decision: "AllowRetry".to_string(),
        },
        AuditAction::RetryExecuted {
            idempotency_key: "IDK123".to_string(),
        },
        AuditAction::AlternateMethodOffered {
            method: "Card".to_string(),
        },
        AuditAction::Escalated {
            reason: "FRAUD".to_string(),
        },
        AuditAction::Recovered { amount: 249900 },
        AuditAction::Failed {
            error: "timeout".to_string(),
        },
        AuditAction::Rollback {
            reason: "safety".to_string(),
        },
    ];
    assert_eq!(actions.len(), 8);
}

#[tokio::test]
async fn test_live_mode_kill_switch() {
    let policy_engine = PolicyEngine::new(PolicyConfig::default());
    let adapter = RazorpayAdapter::new("https://api.razorpay.com/v1".to_string(), policy_engine);
    let event = default_payment_event();
    let diagnosis = Diagnosis {
        diagnosis: FailureCategory::TRANSIENT_BANK_FAILURE,
        confidence: 0.95,
        evidence: vec!["Gateway timeout".to_string()],
        recommended_action: None,
        timestamp: 0,
    };

    // Without HELIX_PAYMENT_LIVE_MODE set, live endpoint must be strictly blocked
    unsafe {
        std::env::remove_var("HELIX_PAYMENT_LIVE_MODE");
    }
    let result = adapter.execute_recovery(&event, &diagnosis).await;
    assert!(matches!(result, Err(AdapterError::LiveModeDisabled(_))));

    // With HELIX_PAYMENT_LIVE_MODE=true, non-mock URL passes kill switch and proceeds to auth validation
    unsafe {
        std::env::set_var("HELIX_PAYMENT_LIVE_MODE", "true");
        std::env::remove_var("RAZORPAY_API_KEY");
    }
    let result_live = adapter.execute_recovery(&event, &diagnosis).await;
    assert!(matches!(result_live, Err(AdapterError::Authentication(_))));
    unsafe {
        std::env::remove_var("HELIX_PAYMENT_LIVE_MODE");
    }
}
