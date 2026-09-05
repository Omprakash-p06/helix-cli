use agent_rs::razorpay::dashboard::{format_dashboard, print_dashboard};
use agent_rs::razorpay::events::FailureCategory;
use agent_rs::razorpay::policy::PolicyDecision;
use agent_rs::razorpay::recovery::RecoveryResult;
use agent_rs::razorpay::simulator::{DatasetMetrics, EvaluationDataset};
use std::collections::HashSet;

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

#[test]
fn test_dataset_metrics_computation() {
    let mut dataset = EvaluationDataset::new();
    let (batch, outcomes) = dataset.generate_with_known_outcomes(500);

    // Create mock results
    let results: Vec<RecoveryResult> = batch
        .events
        .iter()
        .map(|event| RecoveryResult {
            payment_id: event.payment_id.clone(),
            action_taken: PolicyDecision::AllowRetry,
            recovered: true,
            amount_recovered: event.amount,
            steps_executed: 1,
            audit_chain_valid: true,
        })
        .collect();

    let metrics = DatasetMetrics::compute(&batch, &results, &outcomes);
    assert_eq!(metrics.total_events, 500);
    assert!(metrics.total_revenue_at_risk > 0);
    assert!(metrics.recovered_amount > 0);
    assert!((0.0..=1.0).contains(&metrics.recovery_rate));
    assert_eq!(metrics.policy_violation_count, 0);
    assert_eq!(metrics.unsafe_intervention_count, 0);
    assert!(metrics.revenue_recovered_without_violation > 0);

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

#[test]
fn test_revenue_recovered_without_violation() {
    let mut dataset = EvaluationDataset::new();
    let (batch, outcomes) = dataset.generate_with_known_outcomes(500);

    let results: Vec<RecoveryResult> = batch
        .events
        .iter()
        .map(|event| RecoveryResult {
            payment_id: event.payment_id.clone(),
            action_taken: PolicyDecision::AllowRetry,
            recovered: true,
            amount_recovered: event.amount,
            steps_executed: 1,
            audit_chain_valid: true,
        })
        .collect();

    let metrics = DatasetMetrics::compute(&batch, &results, &outcomes);
    assert_eq!(metrics.policy_violation_count, 0);
    assert_eq!(
        metrics.revenue_recovered_without_violation,
        metrics.recovered_amount
    );
    assert!(metrics.revenue_recovered_without_violation > 0);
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
