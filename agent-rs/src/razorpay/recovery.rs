use crate::razorpay::adapters::razorpay::RazorpayAdapter;
use crate::razorpay::audit::{AuditAction, AuditRecord, FinancialAuditLedger};
use crate::razorpay::events::{Diagnosis, PaymentBatch, PaymentEvent, PolicyDecision};
use crate::razorpay::idempotency::IdempotencyStore;
use crate::razorpay::policy::PolicyEngine;
use chrono::Utc;
use sha2::{Digest, Sha256};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use tokio::sync::Mutex;

static AUDIT_COUNTER: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone)]
pub struct RecoveryResult {
    pub payment_id: String,
    pub action_taken: PolicyDecision,
    pub recovered: bool,
    pub amount_recovered: u64,
    pub steps_executed: u32,
    pub audit_chain_valid: bool,
}

pub struct RecoveryWorkflow {
    policy_engine: PolicyEngine,
    adapter: RazorpayAdapter,
    audit_ledger: FinancialAuditLedger,
    idempotency_store: Arc<Mutex<IdempotencyStore>>,
    max_steps: u32,
}

impl RecoveryWorkflow {
    pub fn new(
        policy_engine: PolicyEngine,
        adapter: RazorpayAdapter,
        audit_ledger: FinancialAuditLedger,
        idempotency_store: Arc<Mutex<IdempotencyStore>>,
    ) -> Self {
        Self {
            policy_engine,
            adapter,
            audit_ledger,
            idempotency_store,
            max_steps: 5,
        }
    }

    pub fn audit_ledger(&self) -> &FinancialAuditLedger {
        &self.audit_ledger
    }

    pub fn adapter(&self) -> &RazorpayAdapter {
        &self.adapter
    }

    pub fn idempotency_store(&self) -> &Arc<Mutex<IdempotencyStore>> {
        &self.idempotency_store
    }

    pub fn max_steps(&self) -> u32 {
        self.max_steps
    }

    pub async fn process_payment(
        &self,
        event: &PaymentEvent,
        diagnosis: &Diagnosis,
    ) -> RecoveryResult {
        let decision = self
            .policy_engine
            .evaluate_with_diagnosis(event, diagnosis);
        let mut steps = 0;

        // Record diagnosis in audit
        let diag_rec = self.create_audit_record(
            event,
            AuditAction::Diagnosed {
                diagnosis: format!("{:?}", diagnosis.diagnosis),
                confidence: diagnosis.confidence,
            },
        );
        let _ = self.audit_ledger.append(&diag_rec);

        // Record policy evaluation
        let pol_rec = self.create_audit_record(
            event,
            AuditAction::PolicyEvaluated {
                decision: format!("{:?}", decision),
            },
        );
        let _ = self.audit_ledger.append(&pol_rec);

        let mut recovered = false;
        let mut amount_recovered = 0;

        match decision {
            PolicyDecision::AllowRetry => {
                steps += 1;
                if steps <= self.max_steps {
                    match self.adapter.execute_recovery(event, diagnosis).await {
                        Ok(api_response) => {
                            if api_response.status == "captured" {
                                recovered = true;
                                amount_recovered = event.amount;
                                let rec_record = self.create_audit_record(
                                    event,
                                    AuditAction::Recovered {
                                        amount: event.amount,
                                    },
                                );
                                let _ = self.audit_ledger.append(&rec_record);
                            }
                        }
                        Err(e) => {
                            let fail_record = self.create_audit_record(
                                event,
                                AuditAction::Failed {
                                    error: e.to_string(),
                                },
                            );
                            let _ = self.audit_ledger.append(&fail_record);
                        }
                    }
                }
            }
            PolicyDecision::OfferAlternateMethod => {
                steps += 1;
                let alt_record = self.create_audit_record(
                    event,
                    AuditAction::AlternateMethodOffered {
                        method: format!("{:?}", event.method),
                    },
                );
                let _ = self.audit_ledger.append(&alt_record);
            }
            PolicyDecision::Escalate => {
                steps += 1;
                let esc_record = self.create_audit_record(
                    event,
                    AuditAction::Escalated {
                        reason: format!("{:?}", event.reason),
                    },
                );
                let _ = self.audit_ledger.append(&esc_record);
            }
        }

        RecoveryResult {
            payment_id: event.payment_id.clone(),
            action_taken: decision,
            recovered,
            amount_recovered,
            steps_executed: steps,
            audit_chain_valid: self.audit_ledger.validate_chain().unwrap_or(false),
        }
    }

    pub async fn process_batch(&self, batch: &PaymentBatch) -> Vec<RecoveryResult> {
        let mut results = Vec::with_capacity(batch.events.len());
        for event in &batch.events {
            let diagnosis = Diagnosis {
                diagnosis: event.reason,
                confidence: 0.9,
                evidence: vec![format!("Failure reason: {:?}", event.reason)],
                recommended_action: None,
                timestamp: Utc::now().timestamp(),
            };
            let result = self.process_payment(event, &diagnosis).await;
            results.push(result);
        }
        results
    }

    fn create_audit_record(
        &self,
        event: &PaymentEvent,
        action: AuditAction,
    ) -> AuditRecord {
        let counter = AUDIT_COUNTER.fetch_add(1, Ordering::SeqCst);
        let record_id = format!("AUDIT_{}_{}_{}", event.payment_id, Utc::now().timestamp_micros(), counter);
        let previous_hash = self
            .audit_ledger
            .get_last_hash()
            .unwrap_or_else(|_| "genesis".to_string());
        let data = format!("{}{}", record_id, previous_hash);
        let current_hash = hex::encode(Sha256::digest(data.as_bytes()));

        AuditRecord {
            record_id,
            payment_id: event.payment_id.clone(),
            action,
            previous_hash,
            current_hash,
            timestamp: Utc::now(),
            metadata: serde_json::json!({
                "amount": event.amount,
                "method": format!("{:?}", event.method),
                "attempts": event.attempts,
            }),
        }
    }
}
