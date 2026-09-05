# Helix CLI

> **Local-first AI coding agent with deterministic financial recovery**

Helix is a local-first AI coding and agent platform designed around one foundational principle:

> **AI can reason. Deterministic systems decide what is allowed to happen.**

Helix combines a local LLM, repository-aware context retrieval, deterministic tools, web research, sandboxed execution, audit logging, and structured agent workflows.

For the **Razorpay AI Buildathon 2026**, Helix includes a dedicated **AI Revenue Recovery** subsystem demonstrating how this architecture recovers failed payments safely—without delegating financial authority to probabilistic LLM outputs.

---

## Why Helix?

Most conventional AI agents follow an unconstrained loop:

```
User ──► LLM ──► Tool ──► Action
```

That architecture is convenient for code exploration, but it becomes dangerous when tools modify consequential state.

For financial workflows, a language model must **never** unilaterally decide:
- Whether money should be captured
- Whether a payment retry is permissible
- Whether a duplicate action is acceptable
- Whether a transaction violates business rules
- Whether a high-value transaction requires human escalation

Helix enforces a strict separation of concerns:

```
┌─────────────────────────────────┐
│              User               │
└────────────────┬────────────────┘
                 │
                 ▼
┌─────────────────────────────────┐
│     AI / Agent Reasoning        │
│  (Classification & Diagnosis)   │
└────────────────┬────────────────┘
                 │ Diagnostic proposal
                 ▼
┌─────────────────────────────────┐
│   Deterministic Policy Engine   │
│       (Hard Business Rules)     │
└────────────────┬────────────────┘
                 │
        ┌────────┴────────┐
        │ ALLOW           │ ESCALATE
        ▼                 ▼
┌───────────────┐  ┌───────────────┐
│Recovery Action│  │ Human Review  │
└───────┬───────┘  └───────────────┘
        │
        ▼
┌───────────────┐
│  Idempotency  │
└───────┬───────┘
        │
        ▼
┌───────────────┐
│ Audit Ledger  │ (SHA-256 Chained)
└───────────────┘
```

> **The LLM proposes. The policy engine decides. The action layer executes only an approved decision.**

---

## Razorpay AI Buildathon

**Track:** AI Revenue Recovery

Helix's Buildathon implementation focuses on recovering revenue from failed payments while enforcing deterministic safety boundaries. The system processes payment failures individually or in high-throughput batches:

1. **Diagnoses** the failure cause using AI reasoning or deterministic inference
2. **Classifies** the recovery opportunity
3. **Applies** deterministic business policies
4. **Prevents** unsafe or unapproved financial interventions
5. **Prevents** duplicate recovery actions via strict idempotency keys
6. **Executes** bounded recovery workflows
7. **Records** every financial decision in an append-only, SHA-256 hash-chained audit ledger
8. **Evaluates** recovery performance across a deterministic 500-event benchmark dataset

The system is intentionally **test-mode-first**. No real payment can ever be captured simply because an AI model suggested it.

---

## Core Architecture

```
                                     HELIX
                                       │
        ┌──────────────────────────────┼──────────────────────────────┐
        ▼                              ▼                              ▼
  AI Coding Agent               Research Engine                Recovery Engine
        │                              │                              │
        ▼                              ▼                              ▼
  Context Engine               Diagnosis Engine                Policy Engine
        │                              │                              │
        ▼                              ▼                              ▼
   Tool Runtime ───────────────────────┼──────────────────────► Idempotency
        │                              │                              │
        ▼                              ▼                              ▼
 Security / Sandbox             Evidence Store                 Recovery Adapter
        │                                                             │
        ▼                                                             ▼
   Audit Log ◄────────────────────────────────────────────────── SQLite Ledger
```

---

## AI Revenue Recovery Pipeline

The Razorpay recovery subsystem is split into separate reasoning and execution layers:

### 1. Payment Event
A payment failure enters the system as a typed event:
```rust
PaymentEvent {
    payment_id: String,
    amount: f64,
    failure_code: String,
    failure_message: String,
    attempt_count: u32,
    customer_context: CustomerInfo,
    metadata: HashMap<String, String>,
}
```

### 2. AI Diagnosis
The diagnosis layer interprets the failure details and produces a structured diagnosis proposal:
```
Failure: INSUFFICIENT_FUNDS
Diagnosis:
  Category: InsufficientFunds
  Confidence: 0.96
  Recommended Action: AlternatePayment
```
*The diagnosis is never permission to execute an action—it is strictly a proposal.*

### 3. Deterministic Policy Engine
The policy engine evaluates the diagnostic proposal against hard business rules:

| Condition | Policy Decision |
|---|---|
| Amount outside configured recovery range | **Escalate** |
| Too many retry attempts | **Escalate** |
| Fraud-related failure code | **Escalate** |
| Duplicate payment signature | **Escalate** |
| Abandoned payment flow | **Escalate** |
| Insufficient funds | **Alternate Payment Offer** |
| Recoverable transient bank failure | **Retry within limit** |
| Unsafe or unknown failure condition | **Escalate** |

*Crucial guarantee:* These policy rules do not depend on model confidence; the AI cannot override or bypass them.

### 4. Idempotency
Every recovery action receives a unique idempotency key before execution:

```
Payment Event ──► Policy Decision ──► Idempotency Check
                                            │
               ┌────────────────────────────┴────────────────────────────┐
               ▼                                                         ▼
    Already Executed Key                                          New Unique Key
    ──► Reject duplicate action                                   ──► Safe Execution
```

### 5. Recovery Adapter
Interacts with the payment gateway:
```
Policy Approved?  ──► YES
        │
Idempotency Valid? ──► YES
        │
Live Mode Allowed? ──► YES (requires explicit HELIX_PAYMENT_LIVE_MODE=true)
        │
        ▼
Execute Payment Recovery Operation
```
The adapter defaults to mock/test endpoints (`mock://`). Live calls are rejected unless an explicit kill-switch flag is provided.

### 6. Financial Audit Ledger
All recovery decisions, actions, and policy outcomes are written to an append-only SQLite ledger using SHA-256 cryptographic hash chaining:

```
Record 1 ──► [Hash: H1]
               ▲
               │ (previous_hash = H1)
Record 2 ──► [Hash: H2]
               ▲
               │ (previous_hash = H2)
Record 3 ──► [Hash: H3]
```

Any modification, deletion, or ledger tampering breaks the cryptographic chain and triggers an immediate verification alert.

---

## Deterministic Evaluation

Helix includes a seeded payment failure simulator and an evaluation test suite.

The test suite runs the complete recovery workflow across **500 synthetic payment events** to measure:
- **Recovery Rate**
- **Recovered Revenue**
- **Escalation Rate**
- **Unsafe Interventions** (target: `0`)
- **Duplicate Actions** (target: `0`)
- **Policy Violations** (target: `0`)
- **Audit-Chain Integrity** (target: `Valid`)

The evaluation criteria:
> *Not just "Did the model produce plausible text?", but "How much revenue was safely recovered within the hard security boundary?"*

---

## Safety Model

| Layer | Primary Responsibilities |
|---|---|
| **AI Layer** | Failure interpretation, classification, root-cause diagnosis, action proposals |
| **Deterministic Layer** | Business rules, authorization, financial thresholds, eligibility, human escalation, idempotency verification |
| **Execution Layer** | Performing approved operations, enforcing sandbox boundaries, blocking unvetted commands |
| **Audit Layer** | Immutably recording proposals and decisions, SHA-256 hash chaining, tamper detection |

A hallucination or failure in the AI layer never cascades into an unauthorized financial action.

---

## Local-First AI

Helix is built for local inference without external API dependencies.

- **Primary Target:** `Google Gemma 3 4B Instruct Q4_K_M` (Open-weight, Apache 2.0, fast local inference, function-calling capable).
- **Graceful Hardware Fallback:**
  - **Full GPU:** CUDA / Vulkan offload, maximum context size, full agent capabilities
  - **Limited Hardware (CPU / Low VRAM):** OpenVINO / CPU backend, smaller context budget, quantized GGUF
  - **Offline / No Model:** Deterministic tools, repository utilities, and autonomous recovery demo execution

---

## Repository-Aware Coding Agent

Outside of payment recovery, Helix operates as an autonomous coding agent:
- **Repository Exploration:** Symbol indexing via Tree-sitter & SQLite FTS5 search
- **Token Budgeting:** Compaction, context pruning, and multi-turn cache tracking
- **Security Sandbox:** Restricted commands, path traversal protection, read-only/write tiers
- **Web Research Pipeline:** Multi-worker query fanout, source synthesis, and untrusted-data isolation

---

## Setup and Runtime

### `setup.py` — Idempotent Environment Preparation
Prepares hardware backends, dependencies, and runtime directories without duplicating logic or destructively rebuilding:

```bash
# Standard setup (hardware profiling, build, config generation)
python setup.py

# Minimal setup skipping multi-gigabyte model downloads (for recovery demo)
python setup.py --skip-model

# Non-interactive / CI mode accepting recommended hardware defaults
python setup.py --skip-model -y

# Verify existing offline artifacts without modifying files
python setup.py --offline-check

# Force rebuild of agent binary and llama.cpp
python setup.py --rebuild
```

### `start.py` — Thin System Launcher
Orchestrates process lifecycles, monitors health, and guarantees zero orphan processes on exit:

```bash
# Normal interactive mode (starts inference server + Rust agent)
python start.py

# Autonomous Razorpay recovery demonstration (bypasses model server boot)
python start.py --recover
```

---

## Razorpay Recovery Demo

The recovery demo runs reliably on any machine without needing a model server or active internet connection:

```bash
# Run the interactive recovery showcase (8-step live walkthrough)
python start.py --recover

# Run recovery on a batch of payment events
python start.py --recover --batch 50

# Run full 500-event benchmark evaluation
python start.py --recover --eval

# Inspect cryptographic SHA-256 audit ledger
python start.py --recover --audit

# Combined 500-event evaluation + audit verification
cargo run --manifest-path agent-rs/Cargo.toml -- recover --batch 500 --eval --audit
```

### Example Recovery Flow in the Terminal

```
Payment: pay_123 ── Amount: ₹850.00 ── Failure: insufficient_funds ── Attempt: 1
  │
  ▼
AI Diagnosis ──────────── Category: InsufficientFunds | Confidence: 0.96 | Action: AlternatePayment
  │
  ▼
Policy Engine ─────────── Amount within limit [✓]
                          Attempts within limit [✓]
                          Fraud score safe [✓]
                          Decision: ALLOW ALTERNATE PAYMENT
  │
  ▼
Idempotency ───────────── Key generated: idemp_pay_123_altpay [✓ New Action]
  │
  ▼
Recovery Adapter ──────── Executing alternate payment offer (Test Mode)
  │
  ▼
Audit Ledger ──────────── Hash: 9e2b... (SHA-256 chained)
```

If the exact same recovery action is re-triggered:
```
Duplicate Signature Detected ──► REJECT ──► Zero duplicate payment actions ──► Audit event logged
```

---

## Demo Safety Boundary

- **Default:** `test_mode = true` using `mock://` endpoints. No live API credentials required.
- **Live Payments Kill Switch:** Any non-mock endpoint strictly requires:
  ```bash
  export HELIX_PAYMENT_LIVE_MODE=true
  export RAZORPAY_API_KEY="rzp_live_..."
  export RAZORPAY_API_SECRET="..."
  ```
  *Live mode is disabled by default and rejected at the adapter boundary.*

---

## Project Structure

```
helix-cli/
├── agent-rs/                     # Rust agent orchestrator & core engines
│   ├── src/
│   │   ├── agent/                # Main loop, tool dispatch, session state
│   │   ├── context/              # Tree-sitter indexing & FTS5 symbol retrieval
│   │   ├── research/             # Multi-agent web research pipeline
│   │   ├── security/             # Execution policies, sandboxing, path guards
│   │   ├── tools/                # Deterministic developer tools
│   │   ├── tui/                  # Ratatui streaming terminal interface
│   │   └── razorpay/             # AI Revenue Recovery Subsystem
│   │       ├── adapters/         # Razorpay client & mock adapters
│   │       ├── audit.rs          # Cryptographic SHA-256 SQLite ledger
│   │       ├── dashboard.rs      # Recovery metrics dashboard
│   │       ├── demo.rs           # Interactive recovery showcase
│   │       ├── diagnosis.rs      # Diagnostic classifier & reasoning engine
│   │       ├── events.rs         # Payment event models & categories
│   │       ├── idempotency.rs    # In-memory & persistent idempotency stores
│   │       ├── policy.rs         # Deterministic business rules engine
│   │       ├── recovery.rs       # End-to-end recovery coordinator
│   │       └── simulator.rs      # Seeded payment failure generator
│   └── tests/                    # Integration & validation test suites
├── scripts/                      # System helpers & runtime profiling
│   ├── config.py                 # Generated hardware parameters
│   ├── helix.py                  # CLI command router
│   ├── model_install.py          # HuggingFace discovery & GGUF download
│   ├── start_server.py           # Model server process manager
│   └── system_check.py           # Hardware tiering & backend detection
├── web-ui/                       # React / TypeScript web interface
├── models/                       # GGUF model weights
├── logs/                         # Execution logs & audit databases
├── .helix/                       # Runtime configuration & session cache
├── setup.py                      # Resumable environment & backend installer
├── start.py                      # Subprocess supervisor & recovery launcher
└── README.md
```

---

## Technology Stack

| Component | Technology |
|---|---|
| **Agent Core** | Rust (Tokio, Reqwest, Rusqlite, Ratatui) |
| **Runtime Orchestration** | Python 3.10+ (Subprocess supervision, signal traps) |
| **Local Inference** | llama.cpp (CUDA, Vulkan, OpenVINO, CPU) |
| **Fallback Inference** | KoboldCPP |
| **Primary Model Target** | Google Gemma 3 4B Q4_K_M GGUF |
| **Code Parsing** | Tree-sitter |
| **Context Graph** | Petgraph + SQLite FTS5 |
| **Research Pipeline** | Multi-worker parallel web research |
| **Security** | Sandboxed execution + explicit security tiers |
| **Auditability** | SQLite + SHA-256 cryptographic hash chaining |
| **Payment Simulator** | Deterministic pseudo-random seeded failure generator |

---

## Testing

Run the full automated test suites:

```bash
# Python test suite (52 tests)
pytest tests/

# Rust test suites (31 binaries, 110+ unit & integration tests)
cargo test --manifest-path agent-rs/Cargo.toml

# Dedicated Razorpay safety & policy validation tests (23 tests)
cargo test --manifest-path agent-rs/Cargo.toml --test razorpay_validation

# Deterministic payment simulator tests
cargo test --manifest-path agent-rs/Cargo.toml --test simulator_validation
```

---

## Current Limitations

Helix is a Buildathon proof-of-concept and prototype:
- **Distributed Idempotency:** Current idempotency store is local SQLite/in-memory; enterprise production requires distributed Redis/Postgres clusters.
- **Audit-Log Rotation:** Needs automated archival and remote ledger replication.
- **Live Gateway Hardening:** End-to-end webhook verification with live signature checking is mocked for testing.
- **Monolithic Agent Entrypoint:** `main.rs` contains multiple orchestration duties that can be decomposed further.

---

## Design Principles

1. **Local First:** Prefer local inference and local data retention.
2. **Deterministic Where Correctness Matters:** Financial business rules must never depend on probabilistic model text.
3. **AI Proposes; Systems Authorize:** Models advise; deterministic policies hold final execution authority.
4. **Fail Closed:** When conditions cannot be proven safe, halt or escalate to a human.
5. **Everything Important is Observable:** Maintain an immutable, tamper-evident audit ledger.
6. **Degrade Gracefully:** Missing hardware reduces inference capability without breaking deterministic recovery.
7. **Measure Real Outcomes:** Quantify recovered revenue and zero policy violations rather than evaluating subjective text quality.

---

## Buildathon Demo Walkthrough

The recommended demonstration sequence:
1. **Show Failed Payment:** Inject simulated transaction failure.
2. **AI Diagnosis:** View structured root-cause hypothesis.
3. **Policy Evaluation:** Hard business rules assess amount, attempts, and risk.
4. **Recovery Execution:** Perform safe action in test mode.
5. **Repeat Same Action:** Trigger the identical action to show replay protection.
6. **Idempotency Rejection:** Confirm the second action is immediately rejected.
7. **Inspect Audit Record:** View SHA-256 hash-chained proof in SQLite.
8. **Run 500-Event Evaluation:** Execute `start.py --recover --eval` to view aggregate performance.
9. **Show Outcome Metrics:** Review recovered revenue, 100% policy compliance, and 0 unsafe interventions.

---

## Links

- **Repository:** [https://github.com/Omprakash-p06/helix-cli](https://github.com/Omprakash-p06/helix-cli)
- **Model Target:** [Google Gemma 3 4B Instruct GGUF](https://huggingface.co/google/gemma-3-4b-it)
