//! Hardware-aware model discovery: profiling, spec reading, caching, ranking.

pub mod catalog;
pub mod profiler;
pub mod ranker;
pub mod spec_reader;

pub use catalog::{ModelCatalog, ModelRecord};
pub use profiler::{HardwareProfile, detect_hardware};
pub use ranker::{
    DISK_SAFETY_BUFFER_GB, ModelCandidate, RankedModel, candidate_from_record, rank_catalog,
    rank_models, select_quant,
};
pub use spec_reader::{
    OrchestrationProfile, ToolCallFormat, fetch_orchestration_spec, parse_orchestration_profile,
};
