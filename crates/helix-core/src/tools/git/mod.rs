//! Consolidated 6-tool Git suite designed for local LLMs.

pub mod branch;
pub mod commit;
pub mod diff;
pub mod exec;
pub mod inspect;
pub mod remote;
pub mod search;

pub use branch::GitBranchFlowTool;
pub use commit::GitCommitFlowTool;
pub use diff::GitDiffTool;
pub use exec::{GitRepoState, RepoOperationState, discover_repo_root, inspect_repo_state};
pub use inspect::GitInspectTool;
pub use remote::GitRemoteAndResetTool;
pub use search::GitSearchTool;
