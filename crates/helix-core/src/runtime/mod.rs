//! Local inference runtime: Magnitude primary, `llama-server` fallback, probe.

pub mod client;
pub mod llamacpp;
pub mod magnitude;
pub mod oktin;
pub mod probe;
pub mod sidecar;

pub use llamacpp::LlamaServer;
pub use magnitude::{
    ChatStreamEvent, MAGNITUDE_ENDPOINT, MagnitudeRuntime, default_profile,
    ensure_magnitude_running,
};
pub use probe::{ProbeReport, ToolCalling, verify_tool_calling};
pub use sidecar::{
    LLAMA_SERVER_BIN, MAGNITUDE_BIN, RuntimeArch, RuntimeOs, current_platform,
    detect_existing_endpoint, discover_sidecar_model, find_runtime_binary, install_llama_server,
    resolve_runtime_binary, select_llama_asset, sidecar_bin_dir, update_llama_server,
};
