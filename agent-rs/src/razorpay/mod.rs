pub mod adapters;
pub mod audit;
pub mod dashboard;
pub mod diagnosis;
pub mod events;
pub mod idempotency;
pub mod policy;
pub mod recovery;
pub mod simulator;
pub mod demo;

pub use adapters::{
    AdapterError, RazorpayAdapter, RazorpayApiResponse, RazorpayError, RecoveryTool,
};
pub use audit::{AuditAction, AuditRecord, FinancialAuditLedger};
pub use dashboard::{format_dashboard, print_dashboard};
pub use demo::{run_recovery_cli, RazorpayRecoveryDemo};
pub use diagnosis::{DiagnosisEngine, DiagnosisToolInput, DiagnosisToolOutput};
pub use events::{
    CustomerType, Diagnosis, FailureCategory, PaymentBatch, PaymentEvent, PaymentMethod,
    PolicyConfig, PolicyDecision, RecommendedAction,
};
pub use idempotency::IdempotencyStore;
pub use policy::PolicyEngine;
pub use recovery::{RecoveryResult, RecoveryWorkflow};
pub use simulator::{
    expected_policy_decision, is_recoverable, DatasetMetrics, EvaluationDataset, KnownOutcome,
    Simulator,
};
