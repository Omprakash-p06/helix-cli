use helix_core::agent_core::routing::classifier::RoutingClassifier;
use helix_core::agent_core::routing::{HardwareCapabilities, ModelCapabilities, RoutingDecision};
use helix_core::context::ContextBudgetTier;

#[test]
fn test_capabilities_recommended_tier_lite_for_low_vram() {
    let low_vram_hw = HardwareCapabilities::from_environment(
        4.0,
        helix_core::runtime_profile::Acceleration::GpuAssisted,
        8,
    );
    assert_eq!(
        low_vram_hw.recommended_context_tier(),
        ContextBudgetTier::LocalLite
    );

    let cpu_only_hw = HardwareCapabilities::from_environment(
        0.0,
        helix_core::runtime_profile::Acceleration::CpuOnly,
        4,
    );
    assert_eq!(
        cpu_only_hw.recommended_context_tier(),
        ContextBudgetTier::LocalLite
    );

    let high_vram_hw = HardwareCapabilities::from_environment(
        16.0,
        helix_core::runtime_profile::Acceleration::GpuAssisted,
        16,
    );
    assert_eq!(
        high_vram_hw.recommended_context_tier(),
        ContextBudgetTier::LocalStandard
    );
}

#[test]
fn test_classifier_routes_git_status_to_deterministic() {
    let classifier = RoutingClassifier::new();
    let hw = HardwareCapabilities::from_environment(
        8.0,
        helix_core::runtime_profile::Acceleration::GpuAssisted,
        8,
    );
    let model = ModelCapabilities {
        model_id: "test-model".to_string(),
        context_window: 32768,
        function_calling: true,
        is_available: true,
    };

    let decision = classifier.classify("git status", &hw, &model);
    assert!(
        matches!(decision, RoutingDecision::Deterministic { ref tool_name, .. } if tool_name == "run_terminal_command"),
        "Expected Deterministic routing for 'git status', got {:?}",
        decision
    );
}

#[test]
fn test_classifier_routes_offline_model_to_tool_only_fallback() {
    let classifier = RoutingClassifier::new();
    let hw = HardwareCapabilities::from_environment(
        8.0,
        helix_core::runtime_profile::Acceleration::GpuAssisted,
        8,
    );
    let offline_model = ModelCapabilities {
        model_id: "test-model".to_string(),
        context_window: 32768,
        function_calling: true,
        is_available: false,
    };

    let decision = classifier.classify("Refactor the error handling module", &hw, &offline_model);
    assert!(
        matches!(decision, RoutingDecision::ToolOnlyFallback { .. }),
        "Expected ToolOnlyFallback for offline model, got {:?}",
        decision
    );
}

#[test]
fn test_classifier_routes_coding_request_to_llm() {
    let classifier = RoutingClassifier::new();
    let hw = HardwareCapabilities::from_environment(
        12.0,
        helix_core::runtime_profile::Acceleration::GpuAssisted,
        12,
    );
    let model = ModelCapabilities {
        model_id: "test-model".to_string(),
        context_window: 32768,
        function_calling: true,
        is_available: true,
    };

    let decision = classifier.classify("Refactor the parser function to use nom", &hw, &model);
    assert!(
        matches!(
            decision,
            RoutingDecision::LocalStandard {
                context_budget: 32000,
                ..
            }
        ),
        "Expected LocalStandard LLM routing for coding request, got {:?}",
        decision
    );
}

#[test]
fn test_classifier_routes_find_caller_to_deterministic() {
    let classifier = RoutingClassifier::new();
    let hw = HardwareCapabilities::from_environment(
        12.0,
        helix_core::runtime_profile::Acceleration::GpuAssisted,
        12,
    );
    let model = ModelCapabilities {
        model_id: "test-model".to_string(),
        context_window: 32768,
        function_calling: true,
        is_available: true,
    };

    let decision = classifier.classify("where is TokenCounter used", &hw, &model);
    assert!(
        matches!(decision, RoutingDecision::Deterministic { ref tool_name, .. } if tool_name == "search_codebase"),
        "Expected Deterministic search_codebase routing for 'where is TokenCounter used', got {:?}",
        decision
    );
}
