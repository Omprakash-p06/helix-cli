# Phase 12 Research: Razorpay AI Buildathon — Revenue Recovery Agent

**Phase:** 12 — Razorpay AI Buildathon — Revenue Recovery Agent
**Status:** RESEARCH COMPLETE
**Date:** 2026-09-04

---

## Executive Summary

Phase 12 adapts Helix's existing agent infrastructure into a **deterministic AI Revenue Recovery Controller** for the Razorpay AI Buildathon (Track 03 — AI Revenue Recovery). The central architecture ensures the LLM never directly decides or executes monetary actions: the LLM proposes a diagnosis and recommended intervention through typed actions, but all money-moving decisions pass through a deterministic policy engine before reaching the Razorpay test-mode adapter.

Helix already possesses every subsystem needed:

| Helix capability | Razorpay adaptation |
| --- | --- |
| Agent loop | Revenue-recovery agent |
| Deterministic-first routing | Deterministic recovery policies |
| Tool runtime | Razorpay/test-mode actions |
| Security policy (`PolicyContext`) | Monetary-action guardrails |
| Audit DB | Financial action audit trail |
| Context engine | Merchant/payment context |
| Diagnostics | Payment-failure diagnosis |
| Repair/SafetyLoop | Bounded recovery workflow |
| Web research | Current Razorpay/API knowledge |
| Local LLM | Failure classification/reasoning |
| Snapshots | State/recovery protection |
| Tests/eval harness | Synthetic payment dataset |

The branch `razorpay-buildathon` isolates all Razorpay-specific code under `agent-rs/src/razorpay/` while preserving the generic Helix core intact.

---

## Problem Domain

### Track 03 — AI Revenue Recovery

The Razorpay Buildathon (deadline: **September 5, 2026**) requires an agent that:

1. **Detects revenue at risk** — identifies failed payments and categorizes the failure reason.
2. **Determines an intervention** — decides whether to retry, offer an alternate method, or escalate.
3. **Executes a bounded recovery workflow** — performs the intervention through a safe, auditable path.

### Example Payment Event

```text
Payment #1042
₹2,499
UPI
FAILED
Reason: BANK_TIMEOUT
Customer: returning customer
Attempts: 1
```

The model produces a diagnosis:

```json
{
  "diagnosis": "TRANSIENT_BANK_FAILURE",
  "confidence": 0.93,
  "evidence": [
    "issuer timeout",
    "no fraud indicators",
    "previous successful payment"
  ]
}
```

But the model **does not get to say "charge again."** The deterministic policy engine evaluates:

- Is retry allowed?
- Is this payment idempotent?
- Has the retry limit been reached?
- Is the failure retryable?
- Is the payment still valid?
- Would retrying create unacceptable risk?
- Is the expected recovery value worth the intervention?

Then: `ALLOW RETRY`, `OFFER ALTERNATE METHOD`, or `STOP + ESCALATE`.

---

## Current Architecture & Codebase Map

### Helix Core (preserved on `main`)

- **`agent-rs/src/agent_core/`** — orchestration, routing, diagnostics, web_research, tool_runtime, security
- **`agent-rs/src/context/`** — ContextEngine, Indexer, RetrievalEngine, MemoryEngine, Skeleton, Budget
- **`agent-rs/src/agent_core/web_research/`** — FreshnessClassifier, Planner, Worker, Store, Synthesizer
- **`agent-rs/src/tool_runtime/`** — ToolRuntime, PolicyContext, permission tiers, auditing
- **`agent-rs/src/repair/`** — SafetyLoop, snapshots, confidence scoring
- **`agent-rs/src/audit.rs`** — append-only audit log with hash-chain integrity
- **`agent-rs/tests/`** — Rust unit/integration tests, eval harness

### Razorpay Application Layer (new, under `agent-rs/src/razorpay/`)

```text
agent-rs/src/
├── agent_core/
│   ├── routing/
│   ├── diagnostics/
│   ├── web_research/
│   └── ...
│
└── razorpay/
    ├── events.rs          — Payment event types and serializers
    ├── diagnosis.rs       — AI-powered failure classification
    ├── policy.rs          — Deterministic policy engine (retry/alternate/escalate)
    ├── recovery.rs        — Bounded recovery workflow orchestration
    ├── idempotency.rs     — Idempotency key management and dedup
    ├── simulator.rs       — Synthetic payment event generator
    ├── audit.rs           — Financial action audit ledger
    └── adapters/
        └── razorpay.rs    — Razorpay test-mode API adapter
```

---

## Synthetic Evaluation Dataset

Track 3 requires demonstrating **measurable money recovered across a batch with compliant escalation rules and stopping criteria**.

### Dataset Specification

- **500 payment events** with categories:
  - `TRANSIENT_BANK_FAILURE`
  - `NETWORK_TIMEOUT`
  - `INSUFFICIENT_FUNDS`
  - `FRAUD_SUSPECTED`
  - `DUPLICATE_PAYMENT`
  - `CUSTOMER_ABANDONMENT`
  - `EXPIRED_PAYMENT`
  - `UNKNOWN_FAILURE`

### Metrics to Measure

| Metric | Description |
| --- | --- |
| Total revenue at risk | Sum of all failed payment amounts |
| Eligible recovery amount | Revenue eligible for recovery attempt |
| Recovered amount | Revenue successfully recovered |
| Recovery rate | Recovered / Eligible |
| False recovery rate | Incorrectly recovered / Total recovered |
| Unsafe intervention count | Policy-violating actions taken |
| Escalation rate | Payments escalated vs. recovered |
| Duplicate-action count | Duplicate recovery attempts blocked |
| LLM diagnosis accuracy | Correct diagnoses / Total |
| Policy violations | Count of policy rule violations |

**Most important metric:** ₹ recovered without violating the policy constraints.

---

## Standard Stack & Technology Choices

| Component | Standard / Technology | Rationale |
| --- | --- | --- |
| **Payment events** | Rust `struct` types with `serde` serialization | Type-safe event model; integrates with Helix's JSON tool-calling |
| **Diagnosis engine** | LLM-backed classification returning typed `Diagnosis` struct | Reuses Helix's grammar-enforced tool calling (GBNF) |
| **Policy engine** | Pure Rust deterministic rules | No LLM involvement in monetary decisions |
| **Idempotency** | Keyed store with TTL and dedup | Prevents duplicate recovery actions |
| **API adapter** | Rust HTTP client to Razorpay test-mode API | Reuses Helix's `reqwest` client infrastructure |
| **Audit ledger** | SQLite (existing `helix_context.db` pattern) | Append-only, tamper-evident financial records |
| **Simulator** | Python/Rust event generator | Synthetic 500-event dataset with known outcomes |
| **Evaluation** | Rust test suite + Python eval script | Reuses existing `cargo test` and `pytest` patterns |

---

## Architecture Patterns & Implementation Seams

### 1. Typed Action Barrier

```text
LLM
 │
 │ proposes
 ▼
Typed Action (Diagnosis + Recommended Intervention)
 │
 ▼
Policy Engine (deterministic)
 │
 ├── bounds (amount limits, retry limits)
 ├── idempotency (dedup)
 ├── authorization (merchant permission tier)
 ├── state validation (payment still valid)
 └── risk assessment
 │
 ▼
Razorpay Adapter (test-mode only)
 │
 ▼
Audit Ledger
```

**No path allows:** `LLM → Razorpay API` directly.

### 2. Reusing Existing Subsystems

- **ToolRuntime** — All Razorpay actions go through `ToolRuntime` with `PolicyContext`.
- **AuditStore** — Financial actions append to the existing audit ledger.
- **SnapshotManager** — Recovery state is snapshotted before execution.
- **SafetyLoop** — Bounded recovery workflow with rollback on failure.
- **WebResearchPipeline** — Current Razorpay API knowledge fetched before planning.
- **ContextEngine** — Merchant/payment context enriched before diagnosis.

---

## Don't Hand-Roll

- **Do NOT introduce a new database** — use existing SQLite pattern (`helix_context.db`).
- **Do NOT build a new HTTP client** — reuse Helix's `reqwest` infrastructure.
- **Do NOT implement cloud Razorpay API integration** — test-mode only for the buildathon.
- **Do NOT rewrite the agent loop** — reuse Helix's existing agent orchestration.
- **Do NOT build a full merchant dashboard web app** — a simple TUI/Web summary is sufficient.
- **Do NOT contaminate the `main` branch** — all Razorpay code lives on `razorpay-buildathon`.

---

## Common Pitfalls & Edge Cases

1. **LLM attempting direct API calls:** The policy engine must be the sole gateway. Any path allowing the LLM to call Razorpay directly violates the security model.
2. **Duplicate recovery attempts:** Idempotency keys must be checked before any action. The policy engine must reject duplicate requests.
3. **Retry limit exhaustion:** Payments that have reached the retry limit must be escalated, not retried again.
4. **Fraud-suspected payments:** Must be escalated immediately; no automatic retry for `FRAUD_SUSPECTED`.
5. **Insufficient funds:** Should trigger alternate method offer, not a retry.
6. **Non-idempotent operations:** Any operation that isn't idempotent must be explicitly blocked by the policy engine.
7. **Test-mode contamination:** Ensure test-mode API keys are used; production keys must never be referenced.
8. **Branch contamination:** Razorpay-specific code must not leak into the generic Helix core on `main`.

---

## Branch Strategy

```bash
git checkout main
git pull
git checkout -b razorpay-buildathon
```

```text
Helix repository
│
├── main                    ← original Helix
│
└── razorpay-buildathon     ← Razorpay submission
```

The branch preserves `main` as the clean/general Helix project. The diff `git diff main...razorpay-buildathon` provides a clean demonstration of all Razorpay changes.

---

## Validation Strategy

1. **Deterministic Unit/Integration Tests:**
   - `cargo test --package agent-rs --test razorpay_validation` — policy engine, idempotency, diagnosis.
   - `cargo test --package agent-rs --test simulator_validation` — dataset generation and metrics.
2. **Policy Compliance Verification:**
   - Verify zero LLM-direct-API paths exist in the razorpay module.
   - Verify all monetary actions pass through the policy engine.
3. **Evaluation Dataset Metrics:**
   - Run the simulator to generate 500 events.
   - Execute the recovery workflow.
   - Verify recovery rate, false recovery rate, and policy violation count.
4. **No Regressions:**
   - `cargo test --package agent-rs` passes cleanly.
   - `cargo clippy --package agent-rs` passes cleanly.
5. **Branch Isolation:**
   - Verify `main` branch is unaffected by Razorpay changes.
   - Verify `git diff main...razorpay-buildathon` shows only expected changes.