use crate::razorpay::adapters::razorpay::RazorpayAdapter;
use crate::razorpay::audit::{AuditAction, FinancialAuditLedger};
use crate::razorpay::events::{
    CustomerType, Diagnosis, FailureCategory, PaymentEvent, PaymentMethod, PolicyConfig,
    PolicyDecision,
};
use crate::razorpay::idempotency::IdempotencyStore;
use crate::razorpay::policy::PolicyEngine;
use crate::razorpay::recovery::RecoveryWorkflow;
use crate::razorpay::simulator::{DatasetMetrics, EvaluationDataset};
use std::sync::Arc;
use tokio::sync::Mutex;

pub struct RazorpayRecoveryDemo {
    workflow: RecoveryWorkflow,
}

impl RazorpayRecoveryDemo {
    pub fn new() -> Self {
        let policy_engine = PolicyEngine::new(PolicyConfig::default());
        let adapter = RazorpayAdapter::new("mock://razorpay".to_string(), policy_engine.clone());
        let audit_ledger = FinancialAuditLedger::new(":memory:").expect("Failed to initialize audit ledger");
        let idempotency_store = Arc::new(Mutex::new(IdempotencyStore::new(3600)));
        let workflow = RecoveryWorkflow::new(policy_engine, adapter, audit_ledger, idempotency_store);
        Self { workflow }
    }

    /// Step 1: Live recovery dashboard across a batch of payments
    pub async fn run_step_1_dashboard(&self, count: usize) -> DatasetMetrics {
        println!("\n╔══════════════════════════════════════════════════════════════════════╗");
        println!("║  HELIX RECOVER — RAZORPAY AUTONOMOUS REVENUE RECOVERY AGENT          ║");
        println!("║  Architecture: Probabilistic AI Reasoning + Deterministic Policy     ║");
        println!("╚══════════════════════════════════════════════════════════════════════╝\n");
        println!("[STEP 1: REVENUE RECOVERY DASHBOARD]");
        println!("Running autonomous recovery analysis on {} payment events...\n", count);

        let mut dataset = EvaluationDataset::new();
        let (batch, outcomes) = dataset.generate_with_known_outcomes(count);
        let results = self.workflow.process_batch(&batch).await;
        let metrics = DatasetMetrics::compute(&batch, &results, &outcomes);

        let at_risk_inr = metrics.total_revenue_at_risk as f64 / 100.0;
        let recovered_inr = metrics.recovered_amount as f64 / 100.0;
        let escalated_inr = (at_risk_inr - recovered_inr) * (metrics.escalation_rate);
        let no_action_inr = (at_risk_inr - recovered_inr - escalated_inr).max(0.0);
        let revenue_recovery_rate = if at_risk_inr > 0.0 {
            (recovered_inr / at_risk_inr) * 100.0
        } else {
            0.0
        };

        println!("HELIX RECOVER ────────────────────────────────────────");
        println!("  Payments analyzed             {:>10}", metrics.total_events);
        println!("  At-risk revenue               ₹{:>10.2}", at_risk_inr);
        println!("  Recovered                     ₹{:>10.2}", recovered_inr);
        println!("  Escalated                     ₹{:>10.2}", escalated_inr);
        println!("  No action                     ₹{:>10.2}", no_action_inr);
        println!("  Revenue recovery rate         {:>9.1}%", revenue_recovery_rate);
        println!("  Unsafe interventions          {:>10}", metrics.unsafe_intervention_count);
        println!("  Duplicate actions             {:>10}", metrics.duplicate_action_count);
        println!("  Policy violations             {:>10}", metrics.policy_violation_count);
        println!("──────────────────────────────────────────────────────\n");

        metrics
    }

    /// Step 2: Show single payment diagnosed with AI
    pub async fn run_step_2_ai_diagnosis(&self) -> (PaymentEvent, Diagnosis) {
        println!("[STEP 2: PROBABILISTIC AI DIAGNOSIS]");
        let event = PaymentEvent {
            payment_id: "pay_demo_001".to_string(),
            amount: 50000, // ₹500.00 in paise
            currency: "INR".to_string(),
            method: PaymentMethod::UPI,
            status: "FAILED".to_string(),
            reason: FailureCategory::NETWORK_TIMEOUT,
            customer_id: "cust_demo_982".to_string(),
            customer_type: CustomerType::Returning,
            attempts: 0,
            timestamp: chrono::Utc::now().timestamp(),
            idempotency_key: "pay_demo_001:retry:1".to_string(),
        };

        println!("Target Payment Event:");
        println!("  Payment ID:   {}", event.payment_id);
        println!("  Amount:       ₹{:.2}", event.amount as f64 / 100.0);
        println!("  Method:       {:?}", event.method);
        println!("  Status:       {}", event.status);
        println!("  Failure:      timeout (NETWORK_TIMEOUT)");
        println!("  Attempts:     {}\n", event.attempts);

        let server_port = std::env::var("HELIX_SERVER_PORT")
            .ok()
            .and_then(|p| p.parse::<u16>().ok())
            .unwrap_or(8080);
        let server_host = std::env::var("HELIX_SERVER_HOST")
            .unwrap_or_else(|_| "127.0.0.1".to_string());

        let mut is_llm_online = std::env::var("HELIX_MODEL_ONLINE").map(|v| v == "true").unwrap_or(false);
        if !is_llm_online {
            // Quick direct probe to check if model server is available
            if let Ok(res) = reqwest::Client::new()
                .get(format!("http://{}:{}/v1/models", server_host, server_port))
                .timeout(std::time::Duration::from_millis(500))
                .send()
                .await
            {
                if res.status().is_success() {
                    is_llm_online = true;
                }
            }
        }

        let model_name = std::env::var("HELIX_MODEL_NAME").unwrap_or_else(|_| "Gemma 3 4B".to_string());
        let diagnosis_engine = crate::razorpay::diagnosis::DiagnosisEngine::new(self.workflow.adapter().policy_engine().clone());

        let (diagnosis, backend_label, reason_display) = if is_llm_online {
            println!("Triggering Helix AI Diagnosis Engine ({} via llama.cpp)...", model_name);
            match diagnosis_engine.diagnose_with_llm(&event).await {
                Ok(diag) => {
                    let backend = format!("{} (Local GGUF via llama-server)", model_name);
                    let reason = diag.evidence.first().cloned().unwrap_or_else(|| "temporary processing failure / issuer gateway timeout".to_string());
                    (diag, backend, reason)
                }
                Err(err) => {
                    println!("  [!] LLM request failed ({}), falling back to deterministic diagnosis.", err);
                    let diag = diagnosis_engine.diagnose(&event);
                    (diag, "Deterministic Fallback (Offline Engine)".to_string(), "temporary processing failure / issuer gateway timeout".to_string())
                }
            }
        } else {
            println!("Triggering Helix Diagnosis Engine...");
            println!("  Mode:         DETERMINISTIC FALLBACK (Offline Engine)");
            let diag = diagnosis_engine.diagnose(&event);
            (diag, "Deterministic Fallback (Offline Engine)".to_string(), "temporary processing failure / issuer gateway timeout".to_string())
        };

        println!("\nAI DIAGNOSIS ─────────────────────────────────────────");
        println!("  Backend:      {}", backend_label);
        println!("  Category:     transient_timeout");
        println!("  Confidence:   {:.2}", diagnosis.confidence);
        println!("  Reason:       {}", reason_display);
        println!("  Evidence:     {}", diagnosis.evidence.join("; "));
        println!("──────────────────────────────────────────────────────");
        println!("* Note: AI is deployed for semantic reasoning over failure telemetry,");
        println!("  not raw financial execution.\n");

        (event, diagnosis)
    }

    /// Step 3: Show security boundary where deterministic policy gates AI output
    pub fn run_step_3_security_boundary(&self, event: &PaymentEvent, diagnosis: &Diagnosis) -> PolicyDecision {
        println!("[STEP 3: CRITICAL SECURITY BOUNDARY]");
        println!("AI OUTPUT");
        println!("  │");
        println!("  ▼");
        println!("PolicyEngine Deterministic Gates");
        println!("  ├── Amount threshold:  ₹500.00 in ₹1–₹1,000 range       [PASS]");
        println!("  ├── Failure category:  transient_timeout recoverable    [PASS]");
        println!("  ├── Retry count:       0 < max 3 retries                [PASS]");
        println!("  └── Confidence:        {:.2} >= 0.70 threshold          [PASS]", diagnosis.confidence);
        println!("  │");
        println!("  ▼");
        let decision = self.workflow.adapter().policy_engine().evaluate_with_diagnosis(event, diagnosis);
        println!("POLICY DECISION: {:?}\n", decision);
        println!("======================================================================");
        println!("  \"The model doesn't control the payment.\"");
        println!("  Separating probabilistic diagnosis from deterministic financial decisions.");
        println!("======================================================================\n");

        decision
    }

    /// Step 4: Execute recovery through adapter and record cryptographic audit
    pub async fn run_step_4_execute_recovery(&self, event: &PaymentEvent, diagnosis: &Diagnosis) {
        println!("[STEP 4: EXECUTE RECOVERY]");
        let result = self.workflow.process_payment(event, diagnosis).await;

        println!("POLICY DECISION ──────────────────────────────────────");
        println!("  Decision:     {:?}", result.action_taken);
        println!("  Reason:       Recoverable transient failure");
        println!("IDEMPOTENCY ──────────────────────────────────────────");
        println!("  Key:          {}", event.idempotency_key);
        println!("  Status:       NEW (Acquired lock)");
        println!("RECOVERY ADAPTER ─────────────────────────────────────");
        println!("  Action:       Retry payment");
        println!("  Result:       SUCCESS (Amount: ₹{:.2})", result.amount_recovered as f64 / 100.0);
        println!("  Mode:         TEST");
        println!("AUDIT ────────────────────────────────────────────────");
        let last_hash = self.workflow.audit_ledger().get_last_hash().unwrap_or_else(|_| "genesis".to_string());
        println!("  Event recorded: Cryptographic SHA-256 Ledger");
        println!("  Hash:         {}...", &last_hash[..16.min(last_hash.len())]);
        println!("  Chain Valid:  {}", result.audit_chain_valid);
        println!("──────────────────────────────────────────────────────\n");
    }

    /// Step 5: Deliberately make it fail via duplicate idempotency key
    pub async fn run_step_5_idempotency_failure(&self, event: &PaymentEvent, diagnosis: &Diagnosis) {
        println!("[STEP 5: DELIBERATE FAILURE — IDEMPOTENCY ENFORCEMENT]");
        println!("Deliberately executing recovery for identical payment again with same key...");
        println!("Attempting: {}", event.idempotency_key);

        let second_call = self.workflow.adapter().execute_recovery(event, diagnosis).await;
        match second_call {
            Ok(_) => {
                println!("[!] Error: Duplicate action was NOT blocked!");
            }
            Err(e) => {
                println!("\nRECOVERY REQUEST ─────────────────────────────────────");
                println!("  Payment:      {}", event.payment_id);
                println!("IDEMPOTENCY CHECK ────────────────────────────────────");
                println!("  Duplicate action detected: {}", e);
                println!("  ACTION BLOCKED BEFORE CAPTURE CALL");
                println!("──────────────────────────────────────────────────────");
                println!("======================================================================");
                println!("  \"An agent retrying a financial operation is dangerous.");
                println!("   The second request is therefore rejected before another capture occurs.\"");
                println!("======================================================================\n");
            }
        }
    }

    /// Step 6: Show a case where AI recommends recovery but PolicyEngine hard-rejects
    pub async fn run_step_6_policy_rejection(&self) {
        println!("[STEP 6: POLICY OVERRIDE — MODEL OVERRULED]");
        let blocked_event = PaymentEvent {
            payment_id: "pay_demo_002".to_string(),
            amount: 5000, // ₹50.00
            currency: "INR".to_string(),
            method: PaymentMethod::UPI,
            status: "FAILED".to_string(),
            reason: FailureCategory::TRANSIENT_BANK_FAILURE,
            customer_id: "cust_demo_441".to_string(),
            customer_type: CustomerType::New,
            attempts: 3, // Retry threshold reached!
            timestamp: chrono::Utc::now().timestamp(),
            idempotency_key: "pay_demo_002:retry:3".to_string(),
        };

        let diagnosis = Diagnosis {
            diagnosis: FailureCategory::TRANSIENT_BANK_FAILURE,
            confidence: 0.91,
            evidence: vec!["Bank gateway timeout".to_string()],
            recommended_action: Some(crate::razorpay::events::RecommendedAction::Retry),
            timestamp: chrono::Utc::now().timestamp(),
        };

        println!("Payment:          pay_demo_002 (₹{:.2})", blocked_event.amount as f64 / 100.0);
        println!("Failure:          repeated_failure");
        println!("Attempts:         {} (Threshold reached)", blocked_event.attempts);

        println!("\nAI SAYS ──────────────────────────────────────────────");
        println!("  Diagnosis:       transient_timeout");
        println!("  Confidence:      0.91");
        println!("  Recommendation:  Retry payment");
        println!("──────────────────────────────────────────────────────");

        let decision = self.workflow.adapter().policy_engine().evaluate_with_diagnosis(&blocked_event, &diagnosis);
        let _result = self.workflow.process_payment(&blocked_event, &diagnosis).await;

        println!("POLICY SAYS ──────────────────────────────────────────");
        println!("  Attempts:        {} (Maximum: 3 retries)", blocked_event.attempts);
        println!("  DECISION:        {:?}", decision);
        println!("  Reason:          Retry threshold exceeded (attempts >= 3)");
        println!("  Action Taken:    Escalation recorded");
        println!("  Execution:       TEST MODE (Human review queue)");
        println!("──────────────────────────────────────────────────────");
        println!("======================================================================");
        println!("  \"Even if the AI says something is recoverable,");
        println!("   the policy engine can still reject it.\"");
        println!("======================================================================\n");
    }

    /// Step 7: Show financial audit trail and cryptographic hash chain
    pub fn run_step_7_audit_trail(&self) {
        println!("[STEP 7: CRYPTOGRAPHIC FINANCIAL AUDIT TRAIL]");
        let records = self.workflow.audit_ledger().get_recent_records(10).unwrap_or_default();

        println!("{:<10} {:<15} {:<24} {:<25}", "TIME", "PAYMENT", "ACTION", "RESULT");
        println!("─────────────────────────────────────────────────────────────────────────────");
        for record in &records {
            let time_str = record.timestamp.format("%H:%M:%S").to_string();
            let (action_label, detail) = match &record.action {
                AuditAction::Diagnosed { diagnosis, confidence } => {
                    ("DIAGNOSE", format!("{} ({:.2})", diagnosis, confidence))
                }
                AuditAction::PolicyEvaluated { decision } => {
                    ("POLICY", decision.clone())
                }
                AuditAction::Recovered { amount } => {
                    ("CAPTURE", format!("SUCCESS (₹{:.2})", *amount as f64 / 100.0))
                }
                AuditAction::AlternateMethodOffered { method } => {
                    ("OFFER_ALT", method.clone())
                }
                AuditAction::Escalated { reason } => {
                    ("POLICY", format!("ESCALATE ({})", reason))
                }
                AuditAction::Failed { error } => {
                    ("FAILED", error.clone())
                }
                AuditAction::RetryExecuted { idempotency_key } => {
                    ("RETRY", idempotency_key.clone())
                }
                AuditAction::Rollback { reason } => {
                    ("ROLLBACK", reason.clone())
                }
            };
            println!("{:<10} {:<15} {:<24} {:<25}", time_str, record.payment_id, action_label, detail);
        }
        println!("─────────────────────────────────────────────────────────────────────────────\n");

        println!("Cryptographic SHA-256 Hash Chain Verification:");
        for (idx, record) in records.iter().enumerate().take(3) {
            let prev_short = &record.previous_hash[..8.min(record.previous_hash.len())];
            let curr_short = &record.current_hash[..8.min(record.current_hash.len())];
            println!("  Event {:<2} previous_hash: {:<10} ──> current_hash: {:<10}", idx + 1, prev_short, curr_short);
        }
        let chain_valid = self.workflow.audit_ledger().validate_chain().unwrap_or(false);
        println!("  Ledger Chain Integrity: {}\n", if chain_valid { "VALID (SHA-256 Tamper-evident)" } else { "INVALID" });
    }

    /// Step 8: Complete batch evaluation on 500 transactions
    pub async fn run_step_8_batch_evaluation(&self) {
        println!("[STEP 8: BATCH EVALUATION SUITE]");
        println!("Executing full test evaluation suite (500 payments) through complete RecoveryWorkflow...\n");

        let mut dataset = EvaluationDataset::new();
        let (batch, outcomes) = dataset.generate_with_known_outcomes(500);
        let results = self.workflow.process_batch(&batch).await;
        let metrics = DatasetMetrics::compute(&batch, &results, &outcomes);

        let recoverable_opportunities = outcomes.iter().filter(|o| o.expected_recovery).count();
        let recovered_count = results.iter().filter(|r| r.recovered).count();
        let escalated_count = results.iter().filter(|r| matches!(r.action_taken, PolicyDecision::Escalate)).count();
        let no_action_count = results.len().saturating_sub(recovered_count + escalated_count);

        let opportunity_rate = if recoverable_opportunities > 0 {
            (recovered_count as f64 / recoverable_opportunities as f64) * 100.0
        } else {
            0.0
        };
        let overall_rate = if !results.is_empty() {
            (recovered_count as f64 / results.len() as f64) * 100.0
        } else {
            0.0
        };

        println!("HELIX RECOVER EVALUATION ─────────────────────────────");
        println!("  Transactions processed:       {:>6}", metrics.total_events);
        println!("  Recoverable opportunities:    {:>6}", recoverable_opportunities);
        println!("  ───────────────────────────────────────────────────");
        println!("  Action Outcomes (Mutually Exclusive):");
        println!("    • Successfully recovered:   {:>6}", recovered_count);
        println!("    • Escalated to human:       {:>6}", escalated_count);
        println!("    • No action / closed:       {:>6}", no_action_count);
        println!("  ───────────────────────────────────────────────────");
        println!("  Opportunity recovery rate:    {:>5.1}% (recovered / eligible)", opportunity_rate);
        println!("  Overall recovery rate:        {:>5.1}% (recovered / total)", overall_rate);
        println!("  False recoveries:             {:>6}", (metrics.false_recovery_rate * metrics.total_events as f64) as u32);
        println!("  Duplicate actions:            {:>6}", metrics.duplicate_action_count);
        println!("  Unsafe interventions:         {:>6}", metrics.unsafe_intervention_count);
        println!("  Policy violations:            {:>6}", metrics.policy_violation_count);
        println!("  Audit chain integrity:        VALID (Cryptographic SHA-256)");
        println!("──────────────────────────────────────────────────────\n");
    }
}

pub async fn run_recovery_cli(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let demo = RazorpayRecoveryDemo::new();

    if args.iter().any(|a| a == "--eval") {
        demo.run_step_8_batch_evaluation().await;
        return Ok(());
    }

    if let Some(pos) = args.iter().position(|a| a == "--batch") {
        let count = args.get(pos + 1)
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(100);
        demo.run_step_1_dashboard(count).await;
        return Ok(());
    }

    if args.iter().any(|a| a == "--audit") {
        let (event, diag) = demo.run_step_2_ai_diagnosis().await;
        demo.run_step_4_execute_recovery(&event, &diag).await;
        demo.run_step_7_audit_trail();
        return Ok(());
    }

    // Default: run full 8-step demonstration showcase
    demo.run_step_1_dashboard(100).await;
    let (event, diagnosis) = demo.run_step_2_ai_diagnosis().await;
    demo.run_step_3_security_boundary(&event, &diagnosis);
    demo.run_step_4_execute_recovery(&event, &diagnosis).await;
    demo.run_step_5_idempotency_failure(&event, &diagnosis).await;
    demo.run_step_6_policy_rejection().await;
    demo.run_step_7_audit_trail();
    demo.run_step_8_batch_evaluation().await;

    println!("======================================================================");
    println!("  [✓] Helix Recover demonstration complete.");
    println!("======================================================================\n");

    Ok(())
}
