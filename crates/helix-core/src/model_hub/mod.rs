//! Hardware-aware model discovery: profiling, spec reading, caching, ranking.

pub mod catalog;
mod catalog_meta;
pub mod downloader;
mod gguf_chunk;
pub mod gguf_probe;
pub mod gguf_remote;
pub mod governor;
pub mod hf_discovery;
mod hf_parse;
mod hf_quant;
pub mod hf_quants_list;
pub mod inventory;
pub mod local_discovery;
pub mod offload;
pub mod offload_flags;
mod offload_types;
pub mod profiler;
pub mod ranker;
pub mod remote_manifest;
pub mod spec_reader;
mod storage_probe;

pub use catalog::{ModelCatalog, ModelRecord, RecommendedSampling};
pub use catalog_meta::{read_curated_seed_file, write_seed_manifest_file};
pub use downloader::{
    DownloadOutcome, DownloadProgress, DownloadRequest, RemoteFile, download_model, hf_base_url,
    hf_token, list_gguf_files, models_dir, select_gguf_files,
};
pub use gguf_probe::{GgufHeaderFacts, parse_gguf_header, probe_local_gguf};
pub use hf_discovery::{
    ForceSync, adoption_score, fetch_arbitrary_repo, fetch_trending_models,
    get_following_redirects_safe, probe_remote_gguf, resolve_repo_ggufs_from_tree,
    search_remote_gguf, search_remote_models, sync_catalog_with_discovery,
};
pub use hf_quants_list::{
    IncludeAux, QuantFileEntry, detect_any_quant_tag, fetch_repo_quant_files, parse_tree_quants,
    quant_compat_note, recommended_pull_entry,
};
pub use local_discovery::{
    LOCAL_SERVER_ENDPOINTS, LocalServerModel, discover_local_models,
    discover_local_models_excluding, discover_models_from_endpoints, parse_v1_models_response,
};
pub use offload::{
    BackendPreference, KvQuant, LoadMode, MagnitudeAvailability, ModelSpec, MoeOffloadMode,
    OffloadConfig, OffloadPlan, OffloadPreset, OffloadStore, OffloadWarning, compute_offload_plan,
};
pub use offload_flags::LlamaFlagSupport;
pub use profiler::{HardwareProfile, StorageClass, detect_hardware, detect_storage_class};
pub use ranker::{
    DISK_SAFETY_BUFFER_GB, FitMode, ModelCandidate, RankedModel, SsdOffloadHint,
    candidate_from_record, classify_fit_mode, classify_fit_mode_with_hint,
    eligible_for_recommended, rank_catalog, rank_models, recency_promotion_boost, select_quant,
};
pub use remote_manifest::{
    DEFAULT_REMOTE_CATALOG_URL, MIN_VALID_MANIFEST_ENTRIES, ManifestSyncOutcome,
    remote_catalog_url, revalidate_if_stale, sync_remote_manifest, validate_remote_manifest,
};
pub use spec_reader::{
    OrchestrationProfile, ToolCallFormat, fetch_orchestration_spec, parse_orchestration_profile,
};
