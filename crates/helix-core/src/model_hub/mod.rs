//! Hardware-aware model discovery: profiling, spec reading, caching, ranking.

pub mod catalog;
pub mod downloader;
pub mod governor;
pub mod hf_discovery;
mod hf_parse;
pub mod inventory;
pub mod offload;
pub mod offload_flags;
mod offload_types;
pub mod profiler;
pub mod ranker;
pub mod spec_reader;

pub use catalog::{ModelCatalog, ModelRecord, RecommendedSampling};
pub use downloader::{
    DownloadOutcome, DownloadProgress, DownloadRequest, RemoteFile, download_model, hf_base_url,
    hf_token, list_gguf_files, models_dir, select_gguf_files,
};
pub use hf_discovery::{
    ForceSync, adoption_score, fetch_arbitrary_repo, fetch_trending_models, search_remote_models,
    sync_catalog_with_discovery,
};
pub use offload::{
    BackendPreference, KvQuant, LoadMode, MagnitudeAvailability, ModelSpec, MoeOffloadMode,
    OffloadConfig, OffloadPlan, OffloadPreset, OffloadStore, OffloadWarning, compute_offload_plan,
};
pub use offload_flags::LlamaFlagSupport;
pub use profiler::{HardwareProfile, StorageClass, detect_hardware, detect_storage_class};
pub use ranker::{
    DISK_SAFETY_BUFFER_GB, FitMode, ModelCandidate, RankedModel, candidate_from_record,
    classify_fit_mode, rank_catalog, rank_models, select_quant,
};
pub use spec_reader::{
    OrchestrationProfile, ToolCallFormat, fetch_orchestration_spec, parse_orchestration_profile,
};
