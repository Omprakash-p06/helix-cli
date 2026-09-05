# Phase 12 — Razorpay AI Buildathon: Revenue Recovery Agent

> Canonical phase specification. Planning (RESEARCH.md, PLAN.md files) and execution MUST refer to this document. Do not reverse decisions recorded here.

---

## Objective

Build a deterministic AI Revenue Recovery Controller on Helix's existing agent infrastructure that:

1. **Detects revenue at risk** — identifies failed payments and categorizes the failure reason.
2. **Determines an intervention** — decides whether to retry, offer an alternate method, or escalate.
3. **Executes a bounded recovery workflow** — performs the intervention through a safe, auditable, policy-gated path.

**Core differentiator:** The AI diagnoses the payment problem; the deterministic policy decides whether money-moving action is allowed.

The LLM must **never** be the final authority over money. No path should allow `LLM → Razorpay API` directly.

---

## Core Principle

The LLM proposes; the policy engine disposes.

All monetary actions must pass through a deterministic policy engine that evaluates:
- Is retry allowed?
- Is this payment idempotent?
- Has the retry limit been reached?
- Is the failure retryable?
- Is the payment still valid?
- Would retrying create unacceptable risk?
- Is the expected recovery value worth the intervention?

The policy engine then returns one of: `ALLOW RETRY`, `OFFER ALTERNATE METHOD`, or `STOP + ESCALATE`.

---

## Required Research

Before creating implementation plans, inspect:

1. Helix's existing `ToolRuntime`, `PolicyContext`, and security policy framework — how monetary actions can be gated.
2. Helix's existing `AuditStore` and audit ledger pattern — how to extend for financial records.
3. Helix's existing `SafetyLoop` and `SnapshotManager` — how to extend for bounded recovery workflows.
4. Helix's `WebResearchPipeline` — how to fetch current Razorpay/API knowledge.
5. Helix's `ContextEngine` — how to enrich with merchant/payment context.
6. Helix's JSON/GBCF tool-calling pattern — how to produce typed `Diagnosis` output.
7. Razorpay test-mode API documentation — what endpoints are available for simulation.
8. Existing test patterns in `agent-rs/tests/` — how to create validation tests.

---

## Architecture Target

```text
                    Payment Event
                         │
                         ▼
                Revenue Risk Detector
                         │
                         ▼
                  Payment Context
                         │
                         ▼
                  Local AI Diagnosis
                         │
              ┌──────────┴──────────┐
              │                     │
       Diagnosis + Evidence    Confidence
              │                     │
              └──────────┬──────────┘
                         ▼
               Deterministic Policy
                    Engine
                         │
          ┌──────────────┼──────────────┐
          ▼              ▼              ▼
        RETRY       ALTERNATE       ESCALATE
                     METHOD
          │              │              │
          └──────────────┼──────────────┘
                         ▼
                 Razorpay Test API
                         │
                         ▼
                  Verification
                         │
                         ▼
                   Audit Ledger
```

**No path allows:** `LLM → Razorpay API` directly.

---

## Scope

### In Scope

1. **Payment Event Model** (`agent-rs/src/razorpay/events.rs`)
   - Typed payment event structures with `serde` serialization
   - Failure categories: `TRANSIENT_BANK_FAILURE`, `NETWORK_TIMEOUT`, `INSUFFICIENT_FUNDS`, `FRAUD_SUSPECTED`, `DUPLICATE_PAYMENT`, `CUSTOMER_ABANDONMENT`, `EXPIRED_PAYMENT`, `UNKNOWN_FAILURE`
   - Payment metadata: ID, amount, method, status, reason, attempts, customer info

2. **Synthetic Event Simulator** (`agent-rs/src/razorpay/simulator.rs`)
   - Generate 500 synthetic payment events across all 8 failure categories
   - Known outcomes for automated metric validation
   - Configurable distribution of failure types and amounts

3. **Diagnosis Engine** (`agent-rs/src/razorpay/diagnosis.rs`)
   - AI-powered failure classification returning `Diagnosis { category, confidence, evidence }`
   - Confidence scoring (0.0–1.0)
   - Evidence array of strings
   - Integration with Helix's grammar-enforced tool calling

4. **Deterministic Policy Engine** (`agent-rs/src/razorpay/policy.rs`)
   - Pure Rust deterministic rules — no LLM involvement
   - Evaluates retry eligibility, idempotency, retry limits, payment validity, risk
   - Returns `ALLOW RETRY`, `OFFER ALTERNATE METHOD`, or `STOP + ESCALATE`
   - Hardcoded rejection of `FRAUD_SUSPECTED` payments
   - Alternate method offer for `INSUFFICIENT_FUNDS`
   - Retry candidates: `TRANSIENT_BANK_FAILURE`, `NETWORK_TIMEOUT`

5. **Idempotency Layer** (`agent-rs/src/razorpay/idempotency.rs`)
   - Idempotency key management
   - Dedup checking before any action
   - TTL-based key expiration

6. **Razorpay Test-Mode Adapter** (`agent-rs/src/razorpay/adapters/razorpay.rs`)
   - Rust HTTP client to Razorpay test-mode API
   - Only test-mode credentials accepted
   - Reuses Helix's `reqwest` infrastructure
   - Executes actions only after policy engine approval

7. **Recovery Workflow** (`agent-rs/src/razorpay/recovery.rs`)
   - Bounded recovery workflow orchestration using `SafetyLoop`
   - Rollback on failure
   - State protection via `SnapshotManager`

8. **Audit Ledger** (`agent-rs/src/razorpay/audit.rs`)
   - Financial action audit trail
   - Append-only records with hash-chain integrity
   - Reuses existing `AuditStore` pattern

9. **Evaluation Dataset & Metrics**
   - 500-event synthetic dataset generation
   - Metrics: total revenue at risk, eligible recovery amount, recovered amount, recovery rate, false recovery rate, unsafe intervention count, escalation rate, duplicate-action count, LLM diagnosis accuracy, policy violations
   - Automated metric validation test suite

### Out of Scope

Do NOT implement:
- Modifications to the generic Helix core on `main`
- Production Razorpay API integration (test-mode only)
- Cloud LLM providers or external APIs beyond Razorpay test-mode
- Full merchant dashboard web application
- OAuth/account systems
- Any changes to existing `agent_core/`, `context/`, `tool_runtime/`, or `repair/` modules beyond test/validation fixtures
- Any changes that would contaminate the `main` branch

---

## Branch Strategy

```bash
git checkout main
git pull
git checkout -b razorpay-buildathon
```

The branch `razorpay-buildathon` isolates all Razorpay-specific code under `agent-rs/src/razorpay/`. The `main` branch remains the clean/general Helix project.

---

## Code Structure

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
    ├── policy.rs          — Deterministic policy engine
    ├── recovery.rs        — Bounded recovery workflow orchestration
    ├── idempotency.rs     — Idempotency key management and dedup
    ├── simulator.rs       — Synthetic payment event generator
    ├── audit.rs           — Financial action audit ledger
    └── adapters/
        └── razorpay.rs    — Razorpay test-mode API adapter
```

---

## Policy Rules

The deterministic policy engine enforces these rules:

| Failure Category | Policy Decision | Rationale |
| --- | --- | --- |
| `TRANSIENT_BANK_FAILURE` | ALLOW RETRY (if attempts < limit) | Transient, likely to succeed on retry |
| `NETWORK_TIMEOUT` | ALLOW RETRY (if attempts < limit) | Network issues, likely transient |
| `INSUFFICIENT_FUNDS` | OFFER ALTERNATE METHOD | Retry will fail; offer different payment method |
| `FRAUD_SUSPECTED` | STOP + ESCALATE | Immediate escalation; no automatic retry |
| `DUPLICATE_PAYMENT` | STOP + ESCALATE | Potential duplicate; requires investigation |
| `CUSTOMER_ABANDONMENT` | STOP + ESCALATE | Customer not present; cannot recover |
| `EXPIRED_PAYMENT` | STOP + ESCALATE | Payment expired; needs new authorization |
| `UNKNOWN_FAILURE` | STOP + ESCALATE | Insufficient information; requires human review |

---

## Testing Requirements

1. **Policy Engine Tests:**
   - Verify each failure category maps to the correct policy decision.
   - Verify retry limits are enforced.
   - Verify idempotency keys prevent duplicate actions.
   - Verify `FRAUD_SUSPECTED` is always escalated.
   - Verify `INSUFFICIENT_FUNDS` triggers alternate method offer.

2. **Diagnosis Engine Tests:**
   - Verify diagnosis output format matches the typed struct.
   - Verify confidence scoring is within 0.0–1.0.
   - Verify evidence array is populated.

3. **Simulator Tests:**
   - Verify 500 events are generated.
   - Verify all 8 failure categories are represented.
   - Verify known outcomes are correct.

4. **Integration Tests:**
   - Verify end-to-end recovery workflow: event → diagnosis → policy → action → audit.
   - Verify zero LLM-direct-API paths.
   - Verify all monetary actions pass through the policy engine.

5. **Evaluation Metrics Tests:**
   - Verify recovery rate, false recovery rate, and policy violation count.
   - Verify ₹ recovered without violating policy constraints.

6. **No Regressions:**
   - `cargo test --package agent-rs` passes cleanly.
   - `cargo clippy --package agent-rs` passes cleanly.

---

## Implementation Constraints

- Follow existing project conventions.
- Do not rewrite large files unnecessarily.
- Favor existing subsystems over parallel implementations.
- Any new abstraction must have a clear owner, concrete consumer, tests, and a reason it cannot be represented by an existing subsystem.
- All Razorpay code must be isolated under `agent-rs/src/razorpay/`.
- No changes to `main` branch.

---

## Planning Requirements

Produce a GSD phase plan with 6 executable PLAN.md files:

1. **Plan 12-01: Payment Simulator & Event Model** — Payment event types, serializers, and synthetic event generator.
2. **Plan 12-02: Revenue Risk Detector & Diagnosis Engine** — AI-powered failure classification with confidence scoring.
3. **Plan 12-03: Deterministic Policy Engine** — Retry/Alternate/Escalate decision logic with guardrails.
4. **Plan 12-04: Razorpay Test-Mode Adapter & Idempotency Layer** — Safe API integration with monetary-action protection.
5. **Plan 12-05: Audit Ledger & Verification** — Financial action audit trail and recovery metrics.
6. **Plan 12-06: Evaluation Dataset & Merchant Dashboard** — 500-event synthetic dataset with quantitative metrics.

Each PLAN.md must contain: objective, context, dependencies, exact files to modify, task-level actions, verification commands, success criteria, must-haves, architectural risks.

Every task must identify: what changes, where it changes, why it changes, how it is verified, what constitutes completion.

---

## Success Criteria

The phase is successful when:

1. All Razorpay code is isolated under `agent-rs/src/razorpay/` on the `razorpay-buildathon` branch.
2. `main` branch is unaffected by Razorpay changes.
3. The LLM never directly calls the Razorpay API — all monetary actions pass through the deterministic policy engine.
4. The policy engine correctly classifies all 8 failure categories with appropriate decisions.
5. The idempotency layer prevents duplicate recovery actions.
6. The evaluation dataset demonstrates quantified recovery across 500 payment events.
7. The most important metric is achieved: ₹ recovered without violating policy constraints.
8. All tests pass: `cargo test --package agent-rs` and `cargo clippy --package agent-rs`.
9. The audit ledger records all financial actions with hash-chain integrity.
10. The recovery workflow is bounded and rolls back on failure.
11. Test-mode API keys only; production keys never referenced.
12. The result can be demonstrated for the Razorpay AI Buildathon submission.

---

## Deliverables

- **Research:** `12-RESEARCH.md` documenting the architecture, codebase map, policy rules, evaluation metrics, and validation strategy.
- **Context:** `12-CONTEXT.md` documenting decisions, canonical references, and code insights.
- **Planning:** Six executable PLAN.md files (12-01 through 12-06) with dependency/wave structure, explicit verification strategy, and success criteria.
- **Spec:** This `PHASE-SPEC.md` document.

Do not implement the phase while planning.