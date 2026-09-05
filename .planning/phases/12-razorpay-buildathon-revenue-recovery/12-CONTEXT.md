# Phase 12: Razorpay AI Buildathon — Revenue Recovery Agent — Context

**Gathered:** 2026-09-04
**Status:** Ready for planning

<domain>
## Phase Boundary

This phase adapts Helix's existing agent infrastructure into a deterministic AI Revenue Recovery Controller for the Razorpay AI Buildathon (Track 03). It adds a razorpay-specific application layer under `agent-rs/src/razorpay/` without modifying the generic Helix core on `main`. The branch `razorpay-buildathon` isolates all Razorpay work.

The central architecture ensures the LLM never directly decides or executes monetary actions: the LLM proposes a diagnosis and recommended intervention through typed actions, but all money-moving decisions pass through a deterministic policy engine before reaching the Razorpay test-mode adapter.

**In scope:**
- Payment event types and serializers
- Synthetic payment event simulator (500 events)
- AI-powered failure diagnosis with confidence scoring
- Deterministic policy engine (retry/alternate/escalate)
- Razorpay test-mode adapter with monetary-action protection
- Idempotency layer
- Financial action audit ledger
- Evaluation dataset and quantitative metrics
- Merchant dashboard summary (TUI/Web)

**Out of scope:**
- Modifications to the generic Helix core on `main`
- Production Razorpay API integration (test-mode only)
- Cloud LLM providers or external APIs beyond Razorpay test-mode
- Full merchant dashboard web application
- OAuth/account systems
- Any changes to existing `agent_core/`, `context/`, `tool_runtime/`, or `repair/` modules beyond test/validation fixtures
</domain>

<spec_lock>
## Requirements (locked via PHASE-SPEC.md)

**Requirements are locked.** See `12-razorpay-buildathon-revenue-recovery/PHASE-SPEC.md` for full requirements, boundaries, and success criteria.

Downstream agents MUST read `12-razorpay-buildathon-revenue-recovery/PHASE-SPEC.md` before planning or implementing. Requirements are not duplicated here.

**In scope (from PHASE-SPEC.md):** Payment event model, diagnosis engine, policy engine, Razorpay adapter, idempotency, audit ledger, evaluation dataset, merchant dashboard.
**Out of scope (from PHASE-SPEC.md):** Modifications to Helix core on `main`, production API integration, cloud LLM providers, full merchant dashboard web app.
</spec_lock>

<decisions>
## Implementation Decisions

### Architecture
- **D-01:** All Razorpay-specific code lives under `agent-rs/src/razorpay/`. The generic Helix core is never modified on `main`.
- **D-02:** The LLM must never directly call the Razorpay API. All monetary actions pass through the deterministic policy engine.
- **D-03:** The policy engine evaluates retry limits, idempotency, failure retryability, payment validity, risk, and expected recovery value before allowing any action.
- **D-04:** Test-mode API keys only. Production keys must never be referenced.
- **D-05:** The evaluation dataset consists of 500 synthetic payment events across 8 failure categories.
- **D-06:** The most important metric is ₹ recovered without violating policy constraints.

### Code Structure
- **D-07:** `agent-rs/src/razorpay/events.rs` — Payment event types and serializers.
- **D-08:** `agent-rs/src/razorpay/diagnosis.rs` — AI-powered failure classification with confidence scoring and evidence.
- **D-09:** `agent-rs/src/razorpay/policy.rs` — Deterministic policy engine with retry/alternate/escalate decisions.
- **D-10:** `agent-rs/src/razorpay/recovery.rs` — Bounded recovery workflow orchestration using SafetyLoop.
- **D-11:** `agent-rs/src/razorpay/idempotency.rs` — Idempotency key management and dedup.
- **D-12:** `agent-rs/src/razorpay/simulator.rs` — Synthetic payment event generator.
- **D-13:** `agent-rs/src/razorpay/audit.rs` — Financial action audit ledger.
- **D-14:** `agent-rs/src/razorpay/adapters/razorpay.rs` — Razorpay test-mode API adapter.

### Branch
- **D-15:** Branch name is `razorpay-buildathon`. Created from `main` with `git checkout -b razorpay-buildathon`.
- **D-16:** `main` remains the clean/general Helix project. The diff `git diff main...razorpay-buildathon` demonstrates all Razorpay changes.

### Evaluation
- **D-17:** Metrics include: total revenue at risk, eligible recovery amount, recovered amount, recovery rate, false recovery rate, unsafe intervention count, escalation rate, duplicate-action count, LLM diagnosis accuracy, policy violations.
- **D-18:** The simulator generates 500 events; the recovery workflow is executed; metrics are computed and validated.
</decisions>

<canonical_refs>
## Canonical References

### Phase Spec (locked requirements)
- `.planning/phases/12-razorpay-buildathon-revenue-recovery/PHASE-SPEC.md` — the canonical phase request: objective, in/out-of-scope, policy engine rules, success criteria.

### Codebase Maps
- `.planning/codebase/ARCHITECTURE.md` — layered architecture, data flow, key abstractions.
- `.planning/codebase/STACK.md` — Rust/Python/TS stack, dependencies.
- `.planning/codebase/CONCERNS.md` — existing security concerns and documented failures.
- `.planning/codebase/CONVENTIONS.md` — Rust/Python/TS conventions, error handling, test conventions.
- `.planning/codebase/TESTING.md` — test layout and evaluation harness.
- `.planning/codebase/INTEGRATIONS.md` — external integrations.

### Key Source Files
- `agent-rs/src/agent_core/` — existing agent infrastructure to build upon.
- `agent-rs/src/tool_runtime/` — ToolRuntime, PolicyContext, permission tiers.
- `agent-rs/src/audit.rs` — existing audit ledger pattern.
- `agent-rs/src/repair/` — SafetyLoop, snapshots, confidence scoring.
- `agent-rs/src/agent_core/web_research/` — WebResearchPipeline for current Razorpay knowledge.
- `agent-rs/src/context/` — ContextEngine for merchant/payment context.
- `agent-rs/src/main.rs` — agent loop to extend.
- `agent-rs/src/server.rs` — web API to extend.

### Prior-Phase Context
- `.planning/phases/07-security-hardening-logical-vulnerability-remediation/07-CONTEXT.md` — ToolRuntime sole-gateway, capability-based security decisions.
- `.planning/phases/09-web-research-agent-deep-research-pipeline/09-CONTEXT.md` — WebResearchPipeline architecture.
- `.planning/phases/03-guided-repair-human-approved-fixes/03-VALIDATION.md` — validation strategy pattern.
</canonical_refs>

<code_context>
## Existing Code Insights

### Reusable Assets
- **ToolRuntime** — deterministic execution gateway; all Razorpay actions route through this.
- **PolicyContext** — existing security policy framework; extends with monetary-action rules.
- **AuditStore** — append-only audit log; extends with financial action records.
- **SnapshotManager** — state/recovery protection; extends with recovery snapshots.
- **SafetyLoop** — bounded recovery workflow; extends with policy-gated recovery steps.
- **WebResearchPipeline** — current Razorpay/API knowledge fetching.
- **ContextEngine** — merchant/payment context enrichment.
- **reqwest client infrastructure** — HTTP client for Razorpay test-mode adapter.
- **`serde` + JSON tool calling** — typed action serialization for diagnosis output.
- **GBNF grammar enforcement** — structured diagnosis output (diagnosis, confidence, evidence).

### Established Patterns
- `Arc`-shared singletons built once in `main.rs` and threaded to all UIs.
- `Provenance`-tagged content filtering keeps `Untrusted` content out of privileged prompt positions.
- SQLite-backed subsystems in `helix_context.db` with per-subsystem `rusqlite::Connection`.
- `cargo test --package agent-rs` for all Rust validation.
- `pytest tests/` for Python tooling.

### Integration Points
- Diagnosis → Policy Engine: typed diagnosis output flows into the policy engine.
- Policy Engine → Razorpay Adapter: only after policy approval does the adapter execute.
- Razorpay Adapter → Audit Ledger: every action is recorded.
- Simulator → Evaluation: 500 events generated, metrics computed.
</code_context>

<specifics>
## Specific Ideas

- The policy engine should reject `FRAUD_SUSPECTED` payments immediately without LLM deliberation.
- `INSUFFICIENT_FUNDS` should trigger alternate method offer, not retry.
- `TRANSIENT_BANK_FAILURE` and `NETWORK_TIMEOUT` are the primary retry candidates.
- Idempotency keys must be checked before any action to prevent duplicate recovery.
- The evaluation dataset should have known outcomes for automated metric validation.
</specifics>

<deferred>
## Deferred Ideas

- **Production Razorpay API integration** — deferred; test-mode only for the buildathon.
- **Full merchant dashboard web app** — deferred; TUI/Web summary is sufficient for the submission.
- **Real-time payment streaming** — deferred; batch processing is sufficient for evaluation.
- **Advanced ML-based failure prediction** — deferred; rule-based classification with AI diagnosis is sufficient.
</deferred>

---

*Phase: 12-razorpay-buildathon-revenue-recovery*
*Context gathered: 2026-09-04*