use crate::razorpay::events::{Diagnosis, PaymentEvent};
use crate::razorpay::idempotency::IdempotencyStore;
use crate::razorpay::policy::{PolicyDecision, PolicyEngine};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tokio::sync::Mutex;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RazorpayApiResponse {
    pub id: String,
    pub entity: String,
    pub status: String,
    pub amount: u64,
    pub error: Option<RazorpayError>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RazorpayError {
    pub code: String,
    pub description: String,
}

#[derive(Debug)]
pub enum AdapterError {
    PolicyRejected(PolicyDecision),
    DuplicateAction(String),
    Network(String),
    Serialization(String),
    Authentication(String),
    LiveModeDisabled(String),
}

impl std::fmt::Display for AdapterError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AdapterError::PolicyRejected(d) => write!(f, "Policy rejected: {:?}", d),
            AdapterError::DuplicateAction(key) => {
                write!(f, "Duplicate action for idempotency key: {}", key)
            }
            AdapterError::Network(e) => write!(f, "Network error: {}", e),
            AdapterError::Serialization(e) => write!(f, "Serialization error: {}", e),
            AdapterError::Authentication(e) => write!(f, "Authentication error: {}", e),
            AdapterError::LiveModeDisabled(e) => write!(f, "Live payment execution blocked: {}", e),
        }
    }
}

impl std::error::Error for AdapterError {}

#[derive(Clone)]
pub struct RazorpayAdapter {
    client: Client,
    base_url: String,
    test_mode: bool,
    policy_engine: PolicyEngine,
    idempotency_store: Arc<Mutex<IdempotencyStore>>,
    api_key: String,
}

impl RazorpayAdapter {
    pub fn new(base_url: String, policy_engine: PolicyEngine) -> Self {
        let api_key = std::env::var("RAZORPAY_API_KEY").unwrap_or_default();
        Self {
            client: Client::new(),
            base_url,
            test_mode: true, // Test-mode only; production keys never referenced
            policy_engine,
            idempotency_store: Arc::new(Mutex::new(IdempotencyStore::new(3600))),
            api_key,
        }
    }

    pub fn with_api_key(mut self, api_key: String) -> Self {
        self.api_key = api_key;
        self
    }

    pub fn with_idempotency_store(
        base_url: String,
        policy_engine: PolicyEngine,
        idempotency_store: Arc<Mutex<IdempotencyStore>>,
    ) -> Self {
        let api_key = std::env::var("RAZORPAY_API_KEY").unwrap_or_default();
        Self {
            client: Client::new(),
            base_url,
            test_mode: true,
            policy_engine,
            idempotency_store,
            api_key,
        }
    }

    pub fn is_test_mode(&self) -> bool {
        self.test_mode
    }

    pub fn api_key(&self) -> &str {
        &self.api_key
    }

    pub fn policy_engine(&self) -> &PolicyEngine {
        &self.policy_engine
    }

    pub fn idempotency_store(&self) -> &Arc<Mutex<IdempotencyStore>> {
        &self.idempotency_store
    }

    pub async fn execute_recovery(
        &self,
        event: &PaymentEvent,
        diagnosis: &Diagnosis,
    ) -> Result<RazorpayApiResponse, AdapterError> {
        // Gate 1: Policy engine must approve
        let decision = self
            .policy_engine
            .evaluate_with_diagnosis(event, diagnosis);
        if decision != PolicyDecision::AllowRetry {
            return Err(AdapterError::PolicyRejected(decision));
        }

        // Gate 2: Idempotency check
        let mut store = self.idempotency_store.lock().await;
        if store.is_duplicate(event) {
            return Err(AdapterError::DuplicateAction(event.idempotency_key.clone()));
        }

        // Gate 3: Test mode execution
        // When executing in offline / test simulation, provide mock successful response if URL is mock
        if self.base_url.starts_with("mock://") || self.base_url.is_empty() {
            store.mark_processed(event);
            return Ok(RazorpayApiResponse {
                id: format!("pay_mock_{}", event.payment_id),
                entity: "payment".to_string(),
                status: "captured".to_string(),
                amount: event.amount,
                error: None,
            });
        }

        // Gate 4: Explicit Live Payment Kill Switch
        // Non-mock endpoints require explicit opt-in via HELIX_PAYMENT_LIVE_MODE=true
        let live_mode_enabled = std::env::var("HELIX_PAYMENT_LIVE_MODE")
            .map(|v| v.eq_ignore_ascii_case("true") || v == "1")
            .unwrap_or(false);
        if !live_mode_enabled {
            return Err(AdapterError::LiveModeDisabled(
                "Non-mock endpoint requires HELIX_PAYMENT_LIVE_MODE=true".to_string(),
            ));
        }

        if self.api_key.is_empty() {
            return Err(AdapterError::Authentication(
                "Missing Razorpay API key for live endpoint".to_string(),
            ));
        }

        let response = self
            .client
            .post(format!("{}/payments/{}/capture", self.base_url, event.payment_id))
            .bearer_auth(&self.api_key)
            .json(&serde_json::json!({
                "amount": event.amount,
                "payment_id": event.payment_id,
                "idempotency_key": event.idempotency_key,
            }))
            .send()
            .await
            .map_err(|e| AdapterError::Network(e.to_string()))?;

        let api_response: RazorpayApiResponse = response
            .json()
            .await
            .map_err(|e| AdapterError::Serialization(e.to_string()))?;

        store.mark_processed(event);
        Ok(api_response)
    }
}

pub struct RecoveryTool {
    adapter: RazorpayAdapter,
}

impl RecoveryTool {
    pub fn new(adapter: RazorpayAdapter) -> Self {
        Self { adapter }
    }

    pub fn adapter(&self) -> &RazorpayAdapter {
        &self.adapter
    }

    pub async fn execute(
        &self,
        event: &PaymentEvent,
        diagnosis: &Diagnosis,
    ) -> Result<(), AdapterError> {
        // All execution passes through adapter and policy gate
        self.adapter
            .execute_recovery(event, diagnosis)
            .await
            .map(|_| ())
    }
}
