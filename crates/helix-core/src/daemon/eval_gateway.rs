//! Scoped trial key minting, budget cutoffs, and verbatim `transactions.jsonl` logging.

use std::collections::HashMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::io::AsyncWriteExt;

/// One minted `sb_trial_<id>` scoped API key with optional token/USD budget caps.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrialKeyEntry {
    pub key_id: String,
    pub token: String,
    pub label: String,
    pub max_tokens: Option<u64>,
    pub max_usd: Option<f64>,
    pub used_tokens: u64,
    pub used_usd: f64,
}

/// Auth rejection returned by the eval-gateway before proxying upstream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GatewayRejection {
    Unauthorized(String),
    BudgetExceeded(String),
}

/// One verbatim JSONL audit record written to `transactions.jsonl`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TransactionRecord {
    pub timestamp: String,
    pub trial_key_id: Option<String>,
    pub http_status: u16,
    pub latency_ms: u64,
    pub transport_error: Option<String>,
    pub request: Value,
    pub response: Value,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub total_tokens: u64,
}

/// Mutable state for `--eval-gateway` key management and budget enforcement.
#[derive(Debug)]
pub struct EvalGatewayState {
    pub admin_token: String,
    pub upstream_api_key: Option<String>,
    pub transactions_log: Option<PathBuf>,
    pub default_max_tokens: Option<u64>,
    pub default_max_usd: Option<f64>,
    keys: HashMap<String, TrialKeyEntry>,
    counter: u64,
}

impl EvalGatewayState {
    /// Construct a fresh eval-gateway state store.
    pub fn new(
        admin_token: String,
        upstream_api_key: Option<String>,
        transactions_log: Option<PathBuf>,
        default_max_tokens: Option<u64>,
        default_max_usd: Option<f64>,
    ) -> Self {
        Self {
            admin_token,
            upstream_api_key,
            transactions_log,
            default_max_tokens,
            default_max_usd,
            keys: HashMap::new(),
            counter: 0,
        }
    }

    /// Check whether `provided` matches the configured admin token.
    pub fn verify_admin(&self, provided: Option<&str>) -> bool {
        provided.is_some_and(|tok| !self.admin_token.is_empty() && tok == self.admin_token)
    }

    /// Mint a new scoped `sb_trial_<id>` key with optional per-key caps.
    pub fn mint_key(
        &mut self,
        label: Option<String>,
        max_tokens: Option<u64>,
        max_usd: Option<f64>,
    ) -> TrialKeyEntry {
        self.counter = self.counter.saturating_add(1);
        let suffix = format!(
            "{:06x}{:02}",
            chrono::Utc::now().timestamp() & 0xff_ffff,
            self.counter
        );
        let key_id = format!("trial_{suffix}");
        let token = format!("sb_trial_{suffix}");
        let entry = TrialKeyEntry {
            key_id,
            token: token.clone(),
            label: label.unwrap_or_else(|| "eval".to_string()),
            max_tokens: max_tokens.or(self.default_max_tokens),
            max_usd: max_usd.or(self.default_max_usd),
            used_tokens: 0,
            used_usd: 0.0,
        };
        self.keys.insert(token, entry.clone());
        entry
    }

    /// Validate a bearer token and ensure its token/USD budgets are not exhausted.
    pub fn authorize(&self, bearer: Option<&str>) -> Result<String, GatewayRejection> {
        let Some(tok) = bearer else {
            return Err(GatewayRejection::Unauthorized(
                "missing trial bearer token".to_string(),
            ));
        };
        let Some(entry) = self.keys.get(tok) else {
            return Err(GatewayRejection::Unauthorized(
                "unknown or revoked trial bearer token".to_string(),
            ));
        };
        if let Some(cap) = entry.max_tokens
            && entry.used_tokens >= cap
        {
            return Err(GatewayRejection::BudgetExceeded(format!(
                "trial key {} exceeded token cap ({}/{})",
                entry.key_id, entry.used_tokens, cap
            )));
        }
        if let Some(cap) = entry.max_usd
            && entry.used_usd >= cap
        {
            return Err(GatewayRejection::BudgetExceeded(format!(
                "trial key {} exceeded USD cap ({:.4}/{:.4})",
                entry.key_id, entry.used_usd, cap
            )));
        }
        Ok(entry.key_id.clone())
    }

    /// Record token and estimated USD usage against a trial key.
    pub fn record_usage(&mut self, bearer: &str, total_tokens: u64) {
        if let Some(entry) = self.keys.get_mut(bearer) {
            entry.used_tokens = entry.used_tokens.saturating_add(total_tokens);
            #[expect(
                clippy::cast_precision_loss,
                reason = "Token count to micro-USD estimate is a display/budget heuristic"
            )]
            let delta_usd = (total_tokens as f64) * 0.000_002;
            entry.used_usd += delta_usd;
        }
    }
}

/// Append one verbatim JSONL transaction record to `path` (if configured).
pub async fn append_transaction(path: Option<&PathBuf>, record: &TransactionRecord) {
    let Some(log_path) = path else {
        return;
    };
    if let Some(parent) = log_path.parent()
        && !parent.as_os_str().is_empty()
        && let Err(err) = tokio::fs::create_dir_all(parent).await
    {
        eprintln!("[daemon] Could not create transactions log dir: {err}");
        return;
    }
    let Ok(mut line) = serde_json::to_string(record) else {
        return;
    };
    line.push('\n');
    match tokio::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path)
        .await
    {
        Ok(mut file) => {
            if let Err(err) = file.write_all(line.as_bytes()).await {
                eprintln!("[daemon] Failed writing transactions.jsonl: {err}");
            }
        }
        Err(err) => eprintln!("[daemon] Failed opening transactions.jsonl: {err}"),
    }
}

/// Extract `(prompt_tokens, completion_tokens, total_tokens)` from an OpenAI response JSON.
pub fn extract_usage_tokens(body: &Value) -> (u64, u64, u64) {
    let usage = &body["usage"];
    let prompt = usage["prompt_tokens"].as_u64().unwrap_or(0);
    let completion = usage["completion_tokens"].as_u64().unwrap_or(0);
    let total = usage["total_tokens"]
        .as_u64()
        .unwrap_or_else(|| prompt.saturating_add(completion));
    (prompt, completion, total)
}
