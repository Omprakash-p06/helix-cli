use agent_rs::razorpay::adapters::RazorpayAdapter;
use agent_rs::razorpay::audit::FinancialAuditLedger;
use agent_rs::razorpay::dashboard::{format_dashboard, print_dashboard};
use agent_rs::razorpay::events::{FailureCategory, PolicyConfig};
use agent_rs::razorpay::idempotency::IdempotencyStore;
use agent_rs::razorpay::policy::{PolicyDecision, PolicyEngine};
use agent_rs::razorpay::recovery::RecoveryWorkflow;
use agent_rs::razorpay::simulator::{DatasetMetrics, EvaluationDataset};
use std::collections::HashSet;
use std::sync::Arc;
use tokio::sync::Mutex;

#[test]
fn test_full_evaluation_pipeline() {
    let mut dataset = EvaluationDataset::new();
    let (batch, _outcomes) = dataset.generate_with_known_outcomes(500);

    // Verify 500 events generated
    assert_eq!(batch.events.len(), 500);

    // Verify all 8 categories represented
    let categories: HashSet<_> = batch.events.iter().map(|e| e.reason).collect();
    assert_eq!(categories.len(), 8);

    // Verify total revenue at risk is computed
    let total_at_risk: u64 = batch.events.iter().map(|e| e.amount).sum();
    assert!(total_at_risk > 0);
}

#[tokio::test]
async fn test_dataset_metrics_computation() {
    let mut dataset = EvaluationDataset::new();
    let (batch, outcomes) = dataset.generate_with_known_outcomes(500);

    let policy_engine = PolicyEngine::new(PolicyConfig::default());
    let adapter = RazorpayAdapter::new("mock://razorpay".to_string(), policy_engine.clone());
    let audit_ledger = FinancialAuditLedger::new(":memory:").unwrap();
    let idempotency_store = Arc::new(Mutex::new(IdempotencyStore::new(3600)));
    let workflow = RecoveryWorkflow::new(policy_engine, adapter, audit_ledger, idempotency_store);

    // Execute real recovery workflow across entire batch
    let results = workflow.process_batch(&batch).await;
    assert_eq!(results.len(), 500);

    let metrics = DatasetMetrics::compute(&batch, &results, &outcomes);
    assert_eq!(metrics.total_events, 500);
    assert!(metrics.total_revenue_at_risk > 0);
    assert!(metrics.recovered_amount > 0);
    assert!((0.0..=1.0).contains(&metrics.recovery_rate));
    assert_eq!(metrics.policy_violation_count, 0);
    assert_eq!(metrics.unsafe_intervention_count, 0);
    assert!(metrics.revenue_recovered_without_violation > 0);
    assert_eq!(
        metrics.revenue_recovered_without_violation,
        metrics.recovered_amount
    );

    // Verify dashboard formatting
    let formatted = format_dashboard(&metrics);
    assert!(formatted.contains("Helix Recover"));
    print_dashboard(&metrics);
}

#[test]
fn test_known_outcomes_match_policy() {
    let mut dataset = EvaluationDataset::new();
    let (_batch, outcomes) = dataset.generate_with_known_outcomes(500);

    for outcome in &outcomes {
        match outcome.expected_decision {
            PolicyDecision::AllowRetry => {
                assert!(outcome.is_retryable);
                assert!(outcome.expected_recovery);
            }
            PolicyDecision::OfferAlternateMethod => {
                assert!(!outcome.is_retryable);
                assert!(!outcome.expected_recovery);
            }
            PolicyDecision::Escalate => {
                assert!(!outcome.expected_recovery);
            }
        }
    }
}

#[tokio::test]
async fn test_revenue_recovered_without_violation() {
    let mut dataset = EvaluationDataset::new();
    let (batch, outcomes) = dataset.generate_with_known_outcomes(500);

    let policy_engine = PolicyEngine::new(PolicyConfig::default());
    let adapter = RazorpayAdapter::new("mock://razorpay".to_string(), policy_engine.clone());
    let audit_ledger = FinancialAuditLedger::new(":memory:").unwrap();
    let idempotency_store = Arc::new(Mutex::new(IdempotencyStore::new(3600)));
    let workflow = RecoveryWorkflow::new(policy_engine, adapter, audit_ledger, idempotency_store);

    // Execute real recovery workflow across entire batch
    let results = workflow.process_batch(&batch).await;

    let metrics = DatasetMetrics::compute(&batch, &results, &outcomes);
    assert_eq!(metrics.policy_violation_count, 0);
    assert_eq!(
        metrics.revenue_recovered_without_violation,
        metrics.recovered_amount
    );
    assert!(metrics.revenue_recovered_without_violation > 0);
}

#[tokio::test]
async fn test_workflow_process_batch_eval_end_to_end() {
    let mut dataset = EvaluationDataset::new();
    let (batch, outcomes) = dataset.generate_with_known_outcomes(500);

    let policy_engine = PolicyEngine::new(PolicyConfig::default());
    let adapter = RazorpayAdapter::new("mock://razorpay".to_string(), policy_engine.clone());
    let audit_ledger = FinancialAuditLedger::new(":memory:").unwrap();
    let idempotency_store = Arc::new(Mutex::new(IdempotencyStore::new(3600)));
    let workflow = RecoveryWorkflow::new(policy_engine, adapter, audit_ledger, idempotency_store);

    let results = workflow.process_batch(&batch).await;
    assert_eq!(results.len(), 500);

    // Verify all results pass cryptographic audit chain validation
    for result in &results {
        assert!(result.audit_chain_valid);
    }
    assert!(workflow.audit_ledger().validate_chain().unwrap());

    let metrics = DatasetMetrics::compute(&batch, &results, &outcomes);
    assert_eq!(metrics.total_events, 500);
    assert_eq!(metrics.unsafe_intervention_count, 0);
    assert_eq!(metrics.policy_violation_count, 0);
    assert_eq!(metrics.duplicate_action_count, 0);
    assert!(metrics.recovered_amount > 0);
}

#[test]
fn test_failure_categories_in_known_outcomes() {
    let mut dataset = EvaluationDataset::new();
    let (batch, outcomes) = dataset.generate_with_known_outcomes(500);

    assert_eq!(batch.events.len(), outcomes.len());
    let categories: HashSet<_> = batch.events.iter().map(|e| e.reason).collect();
    assert!(categories.contains(&FailureCategory::TRANSIENT_BANK_FAILURE));
    assert!(categories.contains(&FailureCategory::NETWORK_TIMEOUT));
    assert!(categories.contains(&FailureCategory::INSUFFICIENT_FUNDS));
    assert!(categories.contains(&FailureCategory::FRAUD_SUSPECTED));
    assert!(categories.contains(&FailureCategory::DUPLICATE_PAYMENT));
    assert!(categories.contains(&FailureCategory::CUSTOMER_ABANDONMENT));
    assert!(categories.contains(&FailureCategory::EXPIRED_PAYMENT));
    assert!(categories.contains(&FailureCategory::UNKNOWN_FAILURE));
}
