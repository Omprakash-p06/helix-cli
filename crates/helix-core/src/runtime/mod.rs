//! Local inference runtime: Magnitude primary, `llama-server` fallback, probe.

pub mod client;
pub mod llamacpp;
pub mod magnitude;
pub mod probe;

pub use llamacpp::LlamaServer;
pub use magnitude::{
    ChatStreamEvent, MAGNITUDE_ENDPOINT, MagnitudeRuntime, default_profile,
    ensure_magnitude_running,
};
pub use probe::{ProbeReport, ToolCalling, verify_tool_calling};
