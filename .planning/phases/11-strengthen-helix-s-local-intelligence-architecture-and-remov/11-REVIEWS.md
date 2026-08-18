---
phase: 11
reviewers: [claude-sonnet-4.6]
reviewed_at: 2026-08-19T00:35:00+05:30
plans_reviewed:
  - 11-01-PLAN.md
  - 11-02-PLAN.md
  - 11-03-PLAN.md
  - 11-04-PLAN.md
  - 11-05-PLAN.md
  - 11-06-PLAN.md
reviewer_notes: |
  External CLIs were unavailable for independent review:
  - gemini CLI: IneligibleTierError (Gemini Code Assist free tier no longer supported; must migrate to Antigravity)
  - codex CLI: workspace .agents/ config injected GSD skills into its system prompt, preventing clean headless execution
  Review conducted by Claude Sonnet 4.6 (current session runtime) as independent architectural analysis.
---

# Cross-AI Plan Review — Phase 11

## Claude Sonnet 4.6 — Architectural Review

### Summary

The Phase 11 plans form a coherent, disciplined decomposition of a complex architectural pivot. The wave structure is sound and dependency ordering is correct. The plans correctly prioritize correctness (wave 1) before capability extension (waves 2–3), which is the right instinct. The overall scope is well-bounded and the decisions made (D-01 through D-15) in CONTEXT.md are appropriately locked — the plans faithfully implement those decisions without drift.

However, five categories of concerns stand out on close reading: (1) the TokenCounter introduces a **synchronous-in-async hot path risk** that may silently degrade performance; (2) the compaction extraction is missing **context window parameter threading** needed for multi-model correctness; (3) the Routing Classifier lacks a **cost bound on pattern matching** that could slow message dispatch; (4) the ResearchBrief injection in 11-06 has a **Provenance tagging gap** not explicitly addressed by the plan tasks; and (5) several test scenarios in the eval suite require a **live model server** and will be silently skipped or always-pass in CI.

---

### Strengths

- **Wave parallelization is correct.** 11-01 and 11-02 are genuinely independent and can run in parallel. 11-03 and 11-04 both correctly depend only on 11-01 (not on each other). 11-05 and 11-06 correctly gate on the wave-2 outputs. No circular dependencies exist.
- **Compaction extraction (11-01-T1) solves a real DRY problem.** Three identical 40-line copy-paste LLM compaction blocks is a maintenance hazard. Extracting to `compact_conversation_if_needed` reduces bug surface significantly.
- **Audit lock fix (11-01-T2) is correct and complete.** Acquiring the mutex once across `get_last_hash` + `INSERT` is the textbook fix for this class of concurrency bug. The helper-function pattern (`get_last_hash_internal`) avoids dead-lock by using the already-held connection reference.
- **LRU cache design in TokenCounter (11-03-T1) is pragmatic.** 256 entries with a simple `HashMap + VecDeque` avoids the `lru` crate dependency, which is appropriate for a privacy-first local tool. The 200ms HTTP timeout is reasonable for a local-only server.
- **4-stage relevance ranking (11-04-T2) is well-scored.** ExactSymbol (10.0) >> SubstringSymbol (6.0) > DocComment (4.0) > DependencyNeighbor (3.0) creates clear stratification. Exact matches will always dominate, preventing neighbor noise from overwhelming relevant results.
- **Capability struct separation (11-05-T1) is architecturally clean.** Separating `HardwareCapabilities`, `ModelCapabilities`, `TaskRequirements`, and `RoutingDecision` into distinct types prevents the common mistake of conflating hardware limits with model quality limits.
- **ToolOnlyFallback is explicit and named.** Making it a dedicated `RoutingDecision` variant (not just a conditional in a single branch) means it's testable, loggable, and can be evolved independently.
- **GSD removal is surgical, not destructive.** Repurposing autofill (D-05) rather than deleting it preserves the UX mechanism while removing the GSD-specific content. This is exactly the right approach.

---

### Concerns

#### 11-01 — Correctness Fixes

**[HIGH] Compaction function is missing `context_size` parameter sourcing.**
`compact_conversation_if_needed` takes `context_size: usize` as a parameter, but the plan's call-site replacement code in main.rs passes `app_config.context_size`. This is correct for the terminal/TUI loops. However, the `server.rs` replacement passes `state.config.context_size`. This is only correct if `AppConfig` is properly updated when `BackendCapabilities` returns a new `context_window` from the probe. If the probe bug (fixed in T2) was silently defaulting to 0 or a wrong value, the compaction threshold was always wrong — and fixing the probe (T2) could change compaction behavior in surprising ways mid-session. The plans should document that after the probe fix, the config's `context_size` field needs re-validation (not just the URL construction).

**[MEDIUM] Audit lock fix needs DROP ORDER documentation.**
The fix holds the mutex across both `get_last_hash` and `INSERT`. In Rust, `MutexGuard` is dropped at end-of-scope unless explicitly bound. If `append_event` does any `.await` between the `lock()` and the `INSERT` (e.g., async I/O for hashing), the guard will be held across an await point — which is a `Send` bound violation for `tokio::sync::Mutex`. The plan doesn't clarify whether `audit.rs` uses `std::sync::Mutex` or `tokio::sync::Mutex`. This distinction matters critically. If it's `tokio::sync::Mutex`, holding across await works; if it's `std::sync::Mutex`, holding across await is a runtime deadlock risk.

**[LOW] Test `test_audit_concurrent_appends_preserve_chain` uses threads, not async tasks.**
If `audit.rs` uses `tokio::sync::Mutex`, the test must use `tokio::spawn` and `#[tokio::test]`, not `std::thread::spawn`. Spawning OS threads against a tokio mutex from outside the runtime context will panic. The test should match the actual mutex type.

#### 11-02 — GSD Runtime Removal

**[HIGH] Native commands (/research, /diagnose) need implementations, not just dispatch stubs.**
The plan adds `/research`, `/diagnose`, `/repair`, `/context`, `/status` as native commands in main.rs, but the action items don't specify what these commands *execute* — the plan says "Triggers web research and displays summary" but the WebResearchPipeline is wired in 11-06 (wave 3). This creates a dependency gap: 11-02 (wave 1) removes `/gsd` and adds `/research`, but `/research` won't function until 11-06 (wave 3) wires `build_context_with_research`. The execution agent must add stub implementations for wave-1 commands (e.g., "Research not yet available — run a full context build or upgrade to wave-3") rather than leaving them as no-ops that silently do nothing.

**[MEDIUM] TUI command palette change may break existing keyboard shortcuts.**
Removing `CommandCategory::GSD` and renaming to `Tool`/`Diagnostic` will affect any keyboard shortcut that was bound to the old category. The plan doesn't audit whether users have custom keybindings in their config that reference GSD command IDs. Since this is a local tool, a breaking change here would require a note in the release changelog.

**[LOW] `gsd_removal_validation.rs` test coverage is weak for the actual removal.**
The tests verify the command palette structure, but don't verify that running the binary with `--no-gsd` or inspecting the compiled binary doesn't reference `gsd-sdk`. A `cargo check` build test or a grep assertion (no `extern crate gsd` / `use gsd`) in the test would be stronger.

#### 11-03 — TokenCounter Facade

**[HIGH] `count_tokens_sync` is called in `apply_budget` (non-async context) but requires the LRU cache to be pre-populated.**
`count_tokens_sync` falls back to `cl100k_base` on cache miss — it never attempts `/tokenize`. This means all retrieval candidates passed through `apply_budget` will be counted by the tiktoken fallback, not the model-exact counter. If the goal (D-03) is to replace tiktoken at ALL call sites, `apply_budget` effectively keeps tiktoken for the budget enforcement path. This is only acceptable if explicitly documented as a known approximation for budget enforcement (the exact count path is still the async `count_tokens`). The plan should explicitly state that `apply_budget` uses the sync/approximate counter and that this is intentional.

**[MEDIUM] The 200ms HTTP timeout may be too aggressive for a cold llama-server startup.**
If llama-server is loading a model (which can take 5–30 seconds on CPU-only hardware), the first TokenCounter query will hit the 200ms timeout and fall back. This is correct behavior (fail-fast), but the `fallback_count` counter will increment for every token count during model load, potentially misleading operators who check this metric. Consider either: (a) documenting this expected behavior, or (b) adding a "warm server" check at startup that uses a longer timeout.

**[MEDIUM] The LRU eviction policy (`HashMap + VecDeque`) has O(n) `position()` on cache hit.**
`self.order.iter().position(|&k| k == key)` is O(capacity) = O(256) for each cache hit. For 256 entries this is acceptable but should be documented. If capacity grows in a future phase, this becomes a bottleneck. Consider adding a `// O(capacity) — acceptable for cache_size <= 256` comment.

**[LOW] No test covers the case where `/tokenize` returns a different count than cl100k_base.**
All tests use an offline server, which means they only test the fallback path. There's no test verifying that a live `/tokenize` response actually overrides cl100k and is cached correctly. This gap means the primary success path (exact model counting) has zero test coverage in this plan.

#### 11-04 — Strengthen ContextEngine

**[MEDIUM] `find_dependency_neighbors` fetches "up to 15 neighbor symbols" but the plan doesn't cap by token budget.**
The retrieval pipeline applies budget after all 4 stages, but neighbors fetched from `import_edges` could themselves bring in symbols from large files. If a `from_file` imports 15 modules and each has 15 symbols, the neighbor expansion produces 225 candidates before budget enforcement. This is unlikely to cause problems with the budget enforcement downstream, but the implementation agent should be aware that the "up to 15 neighbor symbols" cap is per import target, not total. Document this behavior in the function docstring.

**[MEDIUM] `ContextBudgetTier::LocalLite` hard-codes `8_000` tokens.**
The spec says 8k–16k band for LocalLite. The plan uses `8_000` as `default_token_budget()` which is the minimum of the band. For a 16k-context CPU-only model, this is overly conservative. The value should either be configurable or derived from `HardwareCapabilities::context_window` (which is available by wave 3 from 11-05). Since 11-04 runs in wave 2 before 11-05, this is a chicken-and-egg problem. Document that `LocalLite` defaults to the band minimum and is intended to be overridden by the routing layer in wave 3.

**[LOW] `search_doc_comments` uses `LIKE` which can't use FTS5 indexes.**
The schema description mentions FTS5 for memory, but the `symbols` table uses a `LIKE` query for doc comments. For large codebases (>10k symbols), LIKE with `%query%` is a full table scan. Consider using FTS5 for the symbols table doc_comment column or limit the candidate count aggressively (the current LIMIT 20 is reasonable).

#### 11-05 — Capability-Aware Routing Layer

**[HIGH] Pattern matching in RoutingClassifier uses regex at request time without compilation.**
The plan mentions "pattern-match regexes" for detecting git/cargo/pytest/diagnose requests. If the classifier compiles regex patterns on each `classify()` call, this is O(n * m) where n = number of patterns and m = request length, with regex JIT overhead per request. For a local agent handling interactive requests, this is acceptable, but the patterns should be pre-compiled in the `RoutingClassifier::new()` constructor and stored as `Regex` fields. The plan doesn't specify this — the implementation agent might naively use `Regex::new()` inside `classify()`.

**[MEDIUM] `HardwareCapabilities::from_environment` takes `vram_gb` as a parameter but doesn't detect it from the system.**
The function signature requires the caller to provide VRAM information. Where does this come from? `RuntimeProfile` in `runtime_profile.rs` may have this, but the plan doesn't specify how the caller knows VRAM at the time of `RoutingClassifier` construction. This coupling needs to be resolved — either the function reads from `RuntimeProfile` directly, or the caller is specified as main.rs wiring (alongside other singletons at line 608-633). The plan should specify the data source.

**[LOW] The test `test_classifier_routes_coding_request_to_llm` is underdetermined.**
"Refactor the parser function" should route to LLM — but the classifier in the plan uses `ModelCapabilities::is_available` to decide. If the test constructs a mock with `is_available = false`, the result is `ToolOnlyFallback`, not LLM routing. The test must explicitly set `is_available = true` and specify expected tier (LocalLite or LocalStandard) to be meaningful.

#### 11-06 — Pre-Plan Web Research Integration & E2E Eval

**[HIGH] ResearchBrief Provenance tagging is mentioned but not tracked in the plan's tasks.**
CONTEXT.md specifies that ResearchBrief content must preserve the `Provenance::Untrusted` tagging (from Phase 07's security model) when injected into the agent context. The plan's action items say "prepend its formatted brief" but don't specify that the `<untrusted_web_content>` wrapper must be preserved in `build_context_with_research`. If the brief is injected as plain text without the provenance boundary, it violates the established security contract from Phase 07. This is a HIGH severity gap — a missing security invariant, not just a missing feature.

**[MEDIUM] eval_suite_deterministic_first.rs scenario sc6 (`long-session memory retention across compactions`) requires multi-compaction state machine.**
This test requires driving 3+ compaction cycles and verifying memory entries survive. This cannot be a pure unit test — it requires a mock LLM server that responds to compaction requests. Without one, `sc6` will always pass trivially (nothing to compact, nothing to lose). The plan should specify that a lightweight mock HTTP server fixture is required for this scenario.

**[MEDIUM] 11-06 is wave 3 but wires `build_context_with_research` into ALL 3 entry points.**
Both 11-05 (wire routing into entry points) and 11-06 (wire research into entry points) modify the same entry points (terminal, TUI, server). This creates a merge conflict risk between wave-3 plans if they run in parallel. The wave structure says these CAN be parallel, but in practice the overlapping edit surface means sequential execution within wave 3 is safer. The plans should document this sequential dependency.

**[LOW] `eval_suite_reporting.rs` update is underspecified.**
The plan says "Add deterministic-first evaluation scenario verification to reporting suite" but doesn't specify what format changes are needed. The existing `EvalResult` struct and reporting format should be explicitly listed in the plan's action items.

---

### Suggestions

1. **11-01-T1:** Add a note in `compact_conversation_if_needed` that `context_size` must reflect the actual backend's context window (post-probe-fix). Add a verification step that `BackendCapabilities.context_window` is non-zero after probe succeeds.

2. **11-01-T2:** Clarify in the plan whether `audit.rs` uses `std::sync::Mutex` or `tokio::sync::Mutex`. If the SHA-256 computation is synchronous (as expected for a SQLite-backed audit log), `std::sync::Mutex` is correct and holding the lock across the computation is safe.

3. **11-02:** Add a wave-1 stub implementation for `/research` that prints a friendly message ("Web research will be available in a future build. Use /context to inspect code context.") so the command isn't silently empty.

4. **11-03-T1:** Add a `// TODO: consider tokio::sync::RwLock for LRU cache to allow concurrent reads` comment and document that the current Mutex-guarded cache serializes all token count calls.

5. **11-03-T2:** Explicitly document in `apply_budget`'s docstring that token budget enforcement uses `count_tokens_sync` (cl100k approximation), not the exact server-side counter. This sets correct expectations.

6. **11-04-T2:** Add a note to `build` or constructor of `ContextEngine` that `ContextBudgetTier::LocalLite` defaults to 8k and should be overridden after routing layer initialization in wave 3.

7. **11-05-T1:** Specify in `HardwareCapabilities::from_environment` doc comment where `vram_gb`, `is_cpu_only`, and `cpu_cores` are sourced from (answer: `RuntimeProfile` / `runtime_profile.rs`). Add an associated method `from_runtime_profile(profile: &RuntimeProfile) -> Self` as the primary constructor.

8. **11-05-T2:** Pre-compile regex patterns in `RoutingClassifier::new()` and store as struct fields. Pattern: `pub struct RoutingClassifier { git_pattern: Regex, cargo_pattern: Regex, diagnose_pattern: Regex, freshness_classifier: FreshnessClassifier }`.

9. **11-06-T1:** Add explicit task to verify that `brief.to_context_string()` wraps content in `<untrusted_web_content>` tags (not just cites sources), and that this boundary is preserved through the token-budget enforcement step.

10. **11-06-T2:** Mark `sc6` as requiring a mock HTTP server fixture in the test file's module doc, and add a `#[ignore]` attribute unless the `HELIX_TEST_WITH_MOCK_SERVER` env var is set.

---

### Risk Assessment — **MEDIUM**

**Justification:**

The plans are well-structured and the primary correctness concerns (empty choices panic, audit lock, probe bug) are addressed with clear, targeted fixes. The dependency ordering is sound.

The medium risk rating comes from:

1. **Provenance gap in 11-06** (HIGH severity concern): Missing the `<untrusted_web_content>` wrapper for ResearchBrief is a security invariant violation that could undermine the Phase 07 security model. This must be fixed before execution.

2. **ToolOnlyFallback command stubs in 11-02**: The wave-1 GSD removal leaves `/research` as a stub until wave 3. Users who immediately test the binary after wave 1/2 execution will see commands that don't work. This creates a confusing intermediate state.

3. **Wave-3 entry-point collision**: 11-05 and 11-06 both write to the same terminal/TUI/server entry-point files. Sequential execution within wave 3 (11-05 first, then 11-06) should be enforced.

The plans do NOT have systemic architecture problems — they are individually correct. The concerns are specific, addressable fixups rather than fundamental redesign requirements.

---

## Consensus Summary

*(Single reviewer — consensus not applicable. See above for complete analysis.)*

### Top Agreed Strengths
1. Wave dependency ordering is correct — no circular dependencies or premature capability assumptions
2. GSD removal is surgical (autofill mechanism preserved, content replaced) — not destructive
3. Capability type separation (`HardwareCapabilities` / `ModelCapabilities` / `TaskRequirements`) is architecturally clean

### Top Concerns to Address Before Execution

| Priority | Plan | Concern |
|---|---|---|
| **P0** | 11-06 | ResearchBrief `<untrusted_web_content>` Provenance tagging must be explicit in plan tasks |
| **P1** | 11-02 | `/research` command stub needed before wave 3 wires the actual implementation |
| **P1** | 11-05 | Pre-compile regex patterns in `RoutingClassifier::new()` |
| **P2** | 11-01 | Clarify `std::sync::Mutex` vs `tokio::sync::Mutex` for audit.rs lock hold |
| **P2** | 11-03 | Document that `apply_budget` uses cl100k approximation (intentional, not a bug) |
| **P2** | 11-06 | 11-05 and 11-06 should be executed sequentially in wave 3 (not parallel) |

### Divergent Views
*(None — single reviewer)*

---

## Reviewer Notes — CLI Detection Issues

```
Gemini CLI (gemini.ps1):
  Status: IneligibleTierError
  Reason: "This client is no longer supported for Gemini Code Assist for individuals.
           To continue using Gemini, please migrate to the Antigravity suite of products."
  Action needed: Run `gemini` interactively and complete the migration flow.

Codex CLI (codex.ps1):
  Status: Workspace context hijack
  Reason: .agents/ directory in helix-cli workspace injects GSD SKILL.md into Codex's
          system prompt, causing it to follow the review.md workflow as task instructions
          rather than analyze the prompt content.
  Workaround: Run `codex exec` from a directory without .agents/ config, or
              pass --no-workspace to disable workspace skill loading.
```
