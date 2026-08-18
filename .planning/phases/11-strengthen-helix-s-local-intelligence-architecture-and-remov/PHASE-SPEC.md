# Phase 11 — Strengthen Helix's Local Intelligence Architecture and Remove GSD Runtime Integration

> Canonical phase specification. Planning (RESEARCH.md, PLAN.md files) and execution MUST refer to this document. Do not reverse decisions recorded here.

## Objective

Evolve Helix from a model-centric local coding agent into a deterministic-tool-first, model-assisted developer platform that remains useful on weak hardware.

The phase must:

1. Make the existing deterministic capabilities of Helix the foundation of agent intelligence rather than treating the LLM as responsible for repository discovery, context management, research, and verification.
2. Improve the ContextEngine so weak local models can operate effectively using precise, budget-aware retrieval instead of unnecessarily large prompts.
3. Improve the existing web-research pipeline so research can be invoked as a first-class part of coding workflows when fresh external knowledge is required.
4. Establish the architectural foundation for hardware/task-aware model routing without prematurely implementing cloud inference.
5. Remove the application's runtime dependency on GSD/gsd-sdk. GSD should remain available as an external development/planning workflow, but Helix itself must not depend on GSD to operate.
6. Fix the architectural and correctness problems that directly interfere with this work.
7. Preserve Helix's local-first, privacy-first philosophy.

## Core Principle

Do not rebuild capabilities that already exist.

The repository already contains:
- hardware/runtime profiles
- VRAM-aware model selection
- Tree-sitter symbol indexing
- FTS5 retrieval
- dependency graphs
- persistent memory
- token budgeting
- web research
- evidence storage
- tool execution
- permission policy
- sandboxing
- audit logging
- watchdog/recovery
- snapshots/rollback
- agent evaluation suites

The task is to compose and strengthen these systems into a coherent intelligence pipeline.

Do not introduce duplicate subsystems merely because another project implements them differently.

## Required Research

Before creating implementation plans, inspect the current codebase and determine:

1. Exactly how ContextEngine currently performs:
   - indexing
   - retrieval
   - dependency expansion
   - memory retrieval
   - repository skeleton generation
   - token budgeting
   - context compaction

2. Exactly how web research currently performs:
   - freshness detection
   - planning
   - parallel fetching
   - sanitization
   - evidence storage
   - synthesis
   - citation handling

3. Exactly how hardware detection and RuntimeProfile currently work:
   - VRAM detection
   - CPU-only detection
   - model selection
   - context size
   - GPU layers
   - batch/ubatch
   - CPU threads

4. Exactly how the LLM/tool loop currently works across:
   - terminal mode
   - TUI mode
   - web mode

5. Identify every runtime dependency on:
   - gsd-sdk
   - /gsd commands
   - GSD phase state
   - GSD artifacts
   - external GSD binaries
   - GSD-specific environment variables/configuration

6. Determine whether any GSD functionality is actually required for normal Helix operation. If not, remove it rather than replacing it with another orchestration framework.

7. Inspect existing tests and evaluation suites before designing new ones.

8. Inspect `PACKAGES` codebase docs where relevant:
   - `.planning/codebase/ARCHITECTURE.md`
   - `.planning/codebase/CONCERNS.md`
   - `.planning/codebase/STACK.md`
   - `.planning/codebase/CONVENTIONS.md`
   - `.planning/codebase/TESTING.md`
   - `.planning/codebase/INTEGRATIONS.md`

9. Inspect existing phase summaries and STATE.md so previous architectural decisions are not accidentally reversed.

10. Research current best practices for:
   - local small-model agent routing
   - model capability detection
   - exact tokenizer/context accounting with llama.cpp
   - repository-aware retrieval
   - research-before-coding agent workflows
   - removing embedded development-framework dependencies from production applications

Research must distinguish between:
- functionality already present in Helix
- functionality that is incomplete
- functionality that is genuinely missing
- functionality that should explicitly NOT be added in this phase

## Architecture Target

The intended architecture is approximately:

```
User request
    |
    v
Intent / task classification
    |
    +-----------------------------+
    |                             |
    v                             v
Deterministic workflow       LLM-assisted workflow
    |                             |
    |                     capability-aware routing
    |                             |
    |                  +----------+----------+
    |                  |                     |
    |                  v                     v
    |              local model         future cloud
    |                                  (NOT implemented now)
    |
    +-----------------------------+
                  |
                  v
           ContextEngine
                  |
       +----------+----------+
       |                     |
       v                     v
 Repository evidence      Research evidence
       |                     |
       +----------+----------+
                  |
                  v
              Planner
                  |
                  v
             Tool execution
                  |
                  v
              Verification
                  |
                  v
          Durable memory/audit
```

The model should consume high-value evidence rather than being forced to rediscover the repository or reconstruct context from raw files.

## Scope

### In Scope

**A. Context architecture**

- Strengthen ContextEngine retrieval.
- Make retrieval explicitly relevance- and relationship-aware.
- Preserve symbol/dependency awareness.
- Make context construction model-budget-aware.
- Replace approximate universal token counting where practical with llama.cpp/model-specific token accounting.
- Improve long-session context preservation.
- Move durable useful information into persistent memory rather than repeatedly summarizing everything into the active conversation.
- Establish inspectable context/debug information so the system can explain why specific files/symbols/evidence were included.

**B. Research architecture**

- Strengthen the existing WebResearchPipeline.
- Add a clean research decision point to the coding workflow.
- When research is necessary, produce structured evidence that can be consumed by the planning/implementation stage.
- Preserve source provenance and citations.
- Avoid duplicating the existing research worker/evidence infrastructure.

**C. Hardware/model architecture**

- Formalize hardware capability profiles.
- Formalize model capability metadata.
- Separate:
    - hardware capability
    - model capability
    - task complexity
    - routing decision
- Create the architectural interface for task-aware model routing.
- Support deterministic/tool-only operation when no suitable model is available.
- Support small local models as first-class citizens.

Do NOT implement cloud inference in this phase.

**D. GSD removal**

Remove GSD as a runtime/application dependency.

Investigate and remove:
- gsd-sdk subprocess calls
- /gsd application commands
- GSD phase state machine inside Helix
- GSD-specific runtime integration
- unnecessary GSD environment variables
- dead imports/configuration
- tests that only exist for the embedded GSD integration

Preserve:
- normal Helix agent orchestration
- normal tool execution
- normal sessions/memory
- normal research
- normal verification
- normal TUI/web/terminal operation

The application must remain fully functional without gsd-sdk installed.

GSD remains an external development workflow used to plan and implement Helix, not a runtime dependency of Helix.

**E. Correctness work**

Fix issues that materially affect this architecture, especially:
- duplicated context compaction
- compaction empty-response panic
- approximate token accounting
- security-policy duplication where touched by the new architecture
- audit concurrency issue
- GSD-related dead paths
- backend capability probe bug
- schema-drift panic if encountered in the affected memory path

Do not turn this phase into a general codebase cleanup. Only fix adjacent problems required for reliability of the new architecture.

### Out of Scope

Do NOT implement:
- cloud LLM providers
- OAuth/account systems
- hosted multi-user deployment
- a replacement for GSD
- a new vector database unless existing retrieval demonstrably requires it
- a completely new RAG subsystem
- a complete rewrite of the TUI
- unrelated UI redesign
- unrelated model training
- autonomous internet-wide coding agents
- speculative multi-agent complexity without a concrete use case

Do not add abstractions merely because OpenCode, GPT Researcher, or another project has them. Adapt only ideas that solve an identified Helix problem.

## Low-Hardware Goal

The architecture must explicitly support this target:

A machine with approximately 4 GB VRAM, or CPU-only hardware with limited RAM, should still be able to use Helix for meaningful developer tasks.

The strategy is NOT: "fit a huge amount of context into a tiny model."

The strategy is: "give the small model a much smaller, higher-quality context and let deterministic systems perform structural work."

The resulting architecture should allow a small model to perform tasks such as:
- explain a repository subsystem
- locate relevant code
- diagnose a bug
- propose a change
- modify a small set of files
- run tests
- interpret failures
- perform focused research
- maintain useful session memory

without requiring the model to ingest the entire repository.

## Routing Model

Design, but do not overbuild, a capability model along these lines:

```
HardwareCapabilities:
- VRAM
- RAM
- CPU cores
- GPU availability
- backend
- estimated inference capacity

ModelCapabilities:
- parameter scale
- context length
- tool calling
- structured output
- tokenizer
- vision if applicable
- expected reasoning capability
- expected latency class

TaskRequirements:
- deterministic_possible
- reasoning_complexity
- context_complexity
- tool_complexity
- research_required
- expected_output_size

RoutingDecision:
- deterministic
- local_lite
- local_standard
- future_cloud
```

The routing layer must be replaceable and testable.

Do not hardcode model names into task-routing logic.

## Research Workflow

The intended coding flow should become capable of:

```
User request
    |
    v
Determine whether fresh external knowledge is required
    |
    +---- no ----> repository/context analysis
    |
    +---- yes ---> existing WebResearchPipeline
                         |
                         v
                    ResearchBrief
                         |
                         v
                  repository analysis
                         |
                         v
                       plan
                         |
                         v
                      execute
                         |
                         v
                     verify
```

Research should be invoked only when useful.

Examples requiring research:
- current library/API behavior
- current framework documentation
- current dependency versions
- unfamiliar external technology
- current platform behavior

Examples that should normally remain local:
- explaining existing code
- finding callers
- refactoring local code
- running tests
- inspecting git history
- repository architecture questions

## GSD Removal Requirements

The final application must satisfy:

1. A clean checkout with no gsd-sdk installed can launch Helix.
2. Normal terminal mode works.
3. TUI mode works.
4. Web mode works.
5. Tool execution works.
6. Memory/session functionality works.
7. Research functionality works.
8. Model startup/watchdog functionality works.
9. No runtime code invokes gsd-sdk.
10. No normal user workflow depends on /gsd commands.
11. No dead GSD configuration remains unless explicitly documented as development-only.
12. Tests no longer require GSD to execute.
13. README/documentation no longer implies GSD is required to run Helix.

Do not simply disable GSD with a flag. Remove the runtime dependency and dead integration cleanly.

## Testing Requirements

Create tests for the new architectural contracts.

At minimum cover:
1. Hardware capability detection.
2. Model capability representation.
3. Task classification/routing decisions.
4. Deterministic/tool-only fallback.
5. Context retrieval budget enforcement.
6. Model-specific/exact token counting where implemented.
7. Context selection relevance.
8. Research-required vs local-only routing.
9. ResearchBrief integration into context/planning.
10. Long-session memory preservation.
11. GSD-free startup.
12. GSD-free terminal mode.
13. GSD-free TUI mode.
14. GSD-free web mode.
15. No gsd-sdk invocation from the application.
16. Existing agent/tool/security evaluation suites continue passing.

Prefer deterministic unit/integration tests over tests requiring a live large model.

Where model behavior must be tested, use the existing evaluation harness rather than inventing a parallel benchmark system.

## Implementation Constraints

Follow existing project conventions.

Do not rewrite large files unnecessarily.

If the research reveals that `main.rs`, `tui.rs`, `tools.rs`, `setup.py`, or `system_check.py` need decomposition, only extract the seams required by this phase.

Favor existing subsystems over parallel implementations:
- existing facades
- existing ContextEngine
- existing ToolRuntime
- existing WebResearchPipeline
- existing RuntimeProfile
- existing evaluation infrastructure

Any new abstraction must have:
- a clear owner
- a concrete consumer
- tests
- a reason it cannot be represented by an existing subsystem

## Planning Requirements

Produce a GSD phase plan, not implementation code.

The research must first map the existing architecture and identify the smallest set of changes required.

Split the phase into executable plans based on dependency and context boundaries.

Prefer waves similar to:

```
Wave 1:
- architectural extraction/correctness prerequisites
- GSD runtime dependency removal

Wave 2:
- ContextEngine improvements
- capability/routing foundation

Wave 3:
- research-before-coding integration
- end-to-end evaluation
```

Adjust this structure if codebase research reveals a better dependency graph.

Each PLAN.md must contain:
- objective
- context
- dependencies
- exact files to modify
- task-level actions
- verification commands
- success criteria
- must-haves
- architectural risks

Every task must identify:
- what changes
- where it changes
- why it changes
- how it is verified
- what constitutes completion

Do not produce vague tasks such as "improve context management."

Use concrete implementation boundaries such as:
"Extract shared compaction logic from terminal/TUI/web paths into X, update all three callers, preserve behavior, add empty-response handling, and add regression tests."

## Success Criteria

The phase is successful when:

1. Helix can operate without gsd-sdk.
2. GSD is no longer part of Helix's runtime architecture.
3. Existing deterministic capabilities are explicitly composed into the agent workflow.
4. Context retrieval becomes more precise and model-budget-aware.
5. Long-session context preservation is more reliable.
6. Research can become a first-class evidence-producing step before implementation.
7. Hardware capability, model capability, and task complexity are separated architecturally.
8. Tool-only/local-lite operation has a defined path.
9. The architecture is suitable for small local models rather than assuming large-model reasoning.
10. Existing functionality remains intact.
11. The new behavior is covered by automated tests.
12. The result can be evaluated objectively against the existing agentic evaluation suites.

## Deliverables

- Research: phase RESEARCH.md documenting current architecture, relevant external research, gaps, risks, and recommended implementation boundaries.
- Planning: one or more executable PLAN.md files, dependency/wave structure, explicit verification strategy, explicit GSD-removal checklist.

Do not implement the phase while planning.