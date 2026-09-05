use agent_rs::razorpay::events::{CustomerType, FailureCategory, PaymentEvent, PaymentMethod};

#[test]
fn test_payment_event_serialization() {
    let event = PaymentEvent {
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
    };
    let json = serde_json::to_string(&event).unwrap();
    let deserialized: PaymentEvent = serde_json::from_str(&json).unwrap();
    assert_eq!(event, deserialized);
}

#[test]
fn test_failure_category_count() {
    assert_eq!(FailureCategory::count(), 8);
    assert_eq!(FailureCategory::VARIANTS.len(), 8);
}
