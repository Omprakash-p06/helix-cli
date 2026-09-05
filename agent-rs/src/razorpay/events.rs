use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum PaymentMethod {
    UPI,
    Card,
    NetBanking,
    Wallet,
    EMI,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[allow(non_camel_case_types)]
pub enum FailureCategory {
    TRANSIENT_BANK_FAILURE,
    NETWORK_TIMEOUT,
    INSUFFICIENT_FUNDS,
    FRAUD_SUSPECTED,
    DUPLICATE_PAYMENT,
    CUSTOMER_ABANDONMENT,
    EXPIRED_PAYMENT,
    UNKNOWN_FAILURE,
}

impl FailureCategory {
    pub const VARIANTS: &'static [FailureCategory] = &[
        FailureCategory::TRANSIENT_BANK_FAILURE,
        FailureCategory::NETWORK_TIMEOUT,
        FailureCategory::INSUFFICIENT_FUNDS,
        FailureCategory::FRAUD_SUSPECTED,
        FailureCategory::DUPLICATE_PAYMENT,
        FailureCategory::CUSTOMER_ABANDONMENT,
        FailureCategory::EXPIRED_PAYMENT,
        FailureCategory::UNKNOWN_FAILURE,
    ];

    pub fn all() -> &'static [FailureCategory] {
        Self::VARIANTS
    }

    pub fn count() -> usize {
        Self::VARIANTS.len()
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum CustomerType {
    New,
    Returning,
    VIP,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PaymentEvent {
    pub payment_id: String,
    pub amount: u64,          // in paise (₹2,499 → 249900)
    pub currency: String,     // "INR"
    pub method: PaymentMethod,
    pub status: String,       // "FAILED"
    pub reason: FailureCategory,
    pub customer_id: String,
    pub customer_type: CustomerType,
    pub attempts: u32,
    pub timestamp: i64,
    pub idempotency_key: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaymentBatch {
    pub events: Vec<PaymentEvent>,
    pub generated_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PolicyDecision {
    AllowRetry,
    OfferAlternateMethod,
    Escalate,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PolicyConfig {
    pub max_retries: u32,
    pub min_amount_for_recovery: u64,   // in paise
    pub max_amount_for_recovery: u64,   // in paise
    pub risk_threshold: f64,            // 0.0 to 1.0
}

impl Default for PolicyConfig {
    fn default() -> Self {
        Self {
            max_retries: 3,
            min_amount_for_recovery: 100,    // ₹1.00 (100 paise)
            max_amount_for_recovery: 100000, // ₹1,000.00 (100,000 paise)
            risk_threshold: 0.7,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RecommendedAction {
    Retry,
    AlternateMethod,
    Escalate,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Diagnosis {
    pub diagnosis: FailureCategory,
    pub confidence: f64,        // 0.0 to 1.0
    pub evidence: Vec<String>,
    pub recommended_action: Option<RecommendedAction>,
    pub timestamp: i64,
}
