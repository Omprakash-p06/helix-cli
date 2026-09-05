use agent_rs::razorpay::events::FailureCategory;
use agent_rs::razorpay::simulator::Simulator;

#[test]
fn test_generate_batch_count() {
    let mut sim = Simulator::new();
    let batch = sim.generate_batch(500);
    assert_eq!(batch.events.len(), 500);
}

#[test]
fn test_all_categories_represented() {
    let mut sim = Simulator::new();
    let batch = sim.generate_batch(500);
    let categories: std::collections::HashSet<_> = batch.events.iter().map(|e| e.reason).collect();
    assert!(categories.contains(&FailureCategory::TRANSIENT_BANK_FAILURE));
    assert!(categories.contains(&FailureCategory::NETWORK_TIMEOUT));
    assert!(categories.contains(&FailureCategory::INSUFFICIENT_FUNDS));
    assert!(categories.contains(&FailureCategory::FRAUD_SUSPECTED));
    assert!(categories.contains(&FailureCategory::DUPLICATE_PAYMENT));
    assert!(categories.contains(&FailureCategory::CUSTOMER_ABANDONMENT));
    assert!(categories.contains(&FailureCategory::EXPIRED_PAYMENT));
    assert!(categories.contains(&FailureCategory::UNKNOWN_FAILURE));
}
