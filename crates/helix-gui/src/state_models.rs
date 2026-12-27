//! Reactive `Models` slot state: debounced live Hugging Face search, pull progress, and errors.

use helix_core::model_hub::{
    DownloadProgress, LocalServerModel, OffloadConfig, OffloadPlan, StorageClass,
    governor::HardwareGovernor, inventory::ModelRow,
};
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ModelTab {
    #[default]
    Recommended,
    Trending,
    Installed,
}

#[derive(Debug, Clone, Default)]
pub struct OffloadUiState {
    pub config: OffloadConfig,
    pub storage: StorageClass,
    pub advanced_open: bool,
    pub preview_open: bool,
    pub override_plan: Option<OffloadPlan>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetworkMode {
    Online,
    Offline,
}

#[derive(Debug, Clone, Default)]
pub struct PullStatus {
    pub repo_id: String,
    pub quant: String,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
}

impl PullStatus {
    #[expect(
        clippy::cast_precision_loss,
        reason = "Display MB and percent values fit cleanly in f64"
    )]
    pub fn label(&self) -> String {
        let dl_mb = self.downloaded_bytes as f64 / 1_048_576.0;
        if self.total_bytes > 0 {
            let tot_mb = self.total_bytes as f64 / 1_048_576.0;
            let pct = ((self.downloaded_bytes.min(self.total_bytes) as f64
                / self.total_bytes as f64)
                * 100.0)
                .round();
            format!("{pct:.0}% · {dl_mb:.0} / {tot_mb:.0} MB")
        } else {
            format!("{dl_mb:.0} MB")
        }
    }
}

#[derive(Debug, Default)]
pub struct RemoteSearch {
    pub last_query: String,
    pub pending_query: Option<String>,
    pub debounce_due: Option<f64>,
    pub in_flight: Option<String>,
    pub seq: u64,
    pub results: Vec<ModelRow>,
    pub error: String,
}

#[derive(Debug, Default)]
pub struct Models {
    pub rows: Vec<ModelRow>,
    pub endpoints: Vec<String>,
    pub local_models: Vec<LocalServerModel>,
    pub synced_label: Option<String>,
    pub hardware: Option<HardwareGovernor>,
    pub busy: Option<String>,
    pub error: String,
    pub tab: ModelTab,
    pub offload: OffloadUiState,
    pub remote: RemoteSearch,
    pub active_pull: Option<PullStatus>,
    pub pull_cancel: Option<CancellationToken>,
    pub confirm_delete: Option<String>,
}

impl Models {
    /// Debounce duration (seconds) before firing a live Hugging Face keyword search.
    pub const SEARCH_DEBOUNCE_SECS: f64 = 0.30;

    /// Track search input edits; returns `true` when a 300ms debounce wakeup is needed.
    pub fn on_search_input(&mut self, raw: &str, now: f64, net: NetworkMode) -> bool {
        let q = raw.trim();
        if q == self.remote.last_query {
            return false;
        }
        self.remote.last_query = q.to_owned();
        if q.len() < 2 || net == NetworkMode::Offline {
            self.remote.pending_query = None;
            self.remote.debounce_due = None;
            self.remote.in_flight = None;
            self.remote.results.clear();
            self.remote.error.clear();
            return false;
        }
        self.remote.pending_query = Some(q.to_owned());
        self.remote.debounce_due = Some(now + Self::SEARCH_DEBOUNCE_SECS);
        true
    }

    /// Pop a debounced query once its 300ms timer expires.
    pub fn take_due_search(&mut self, now: f64) -> Option<(u64, String)> {
        if self.remote.debounce_due.is_some_and(|due| now >= due) {
            self.remote.debounce_due = None;
            if let Some(q) = self.remote.pending_query.take() {
                self.remote.seq = self.remote.seq.saturating_add(1);
                self.remote.in_flight = Some(q.clone());
                self.remote.error.clear();
                return Some((self.remote.seq, q));
            }
        }
        None
    }

    /// Trigger a live Hugging Face search immediately (e.g. pressing Enter in the search box).
    pub fn trigger_search_now(&mut self, raw: &str, net: NetworkMode) -> Option<(u64, String)> {
        let q = raw.trim();
        if q.len() < 2 || net == NetworkMode::Offline {
            return None;
        }
        self.remote.last_query = q.to_owned();
        self.remote.pending_query = None;
        self.remote.debounce_due = None;
        self.remote.seq = self.remote.seq.saturating_add(1);
        self.remote.in_flight = Some(q.to_owned());
        self.remote.error.clear();
        Some((self.remote.seq, q.to_owned()))
    }

    /// Merge remote Hugging Face results, deduplicating against local/installed rows.
    pub fn apply_remote_results(&mut self, seq: u64, res: Result<Vec<ModelRow>, String>) {
        if seq != self.remote.seq {
            return;
        }
        self.remote.in_flight = None;
        match res {
            Ok(rows) => {
                self.remote.error.clear();
                self.remote.results = rows
                    .into_iter()
                    .filter(|r| {
                        !self
                            .rows
                            .iter()
                            .any(|l| l.name.eq_ignore_ascii_case(&r.name))
                    })
                    .collect();
            }
            Err(err) => {
                self.remote.results.clear();
                self.remote.error = err;
            }
        }
    }

    pub fn apply_pull_progress(&mut self, p: &DownloadProgress) {
        if let Some(active) = &mut self.active_pull {
            active.downloaded_bytes = p.downloaded_bytes;
            active.total_bytes = p.total_bytes;
            self.busy = Some(format!(
                "Downloading {} · {}",
                active.repo_id,
                active.label()
            ));
        }
    }

    pub fn apply_pull_error(&mut self, err: String) {
        self.error = err;
        self.busy = None;
        self.active_pull = None;
        self.pull_cancel = None;
    }

    pub fn dismiss_error(&mut self) {
        self.error.clear();
        self.remote.error.clear();
    }

    pub fn arm_delete(&mut self, repo_id: &str) {
        self.confirm_delete = Some(repo_id.to_owned());
    }

    pub fn cancel_delete(&mut self) {
        self.confirm_delete = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use helix_core::model_hub::FitMode;

    fn sample_row(name: &str, action: &'static str) -> ModelRow {
        ModelRow {
            name: name.into(),
            quant: "UD-Q4_K_XL".into(),
            size: 1.2,
            fit: "GPU",
            fit_mode: FitMode::FullGpu,
            arch_badge: None,
            speed: 140.0,
            measured: false,
            code: 80.0,
            math: 80.0,
            trending: false,
            action,
            local_path: None,
        }
    }

    #[test]
    fn debounced_remote_search_dedup_progress_and_gated_error_banner() {
        let mut m = Models::default();
        m.rows.push(sample_row("unsloth/Qwen3.5-2B-GGUF", "Use"));

        // Short query (< 2 chars) does not trigger remote search
        assert!(!m.on_search_input("q", 1.0, NetworkMode::Online));
        assert!(m.take_due_search(2.0).is_none());

        // Offline mode never triggers remote search
        assert!(!m.on_search_input("qwen", 1.0, NetworkMode::Offline));
        assert!(m.take_due_search(2.0).is_none());

        // Online query >= 2 chars schedules 300ms debounce
        assert!(m.on_search_input("gemma 4", 1.0, NetworkMode::Online));
        assert!(m.take_due_search(1.20).is_none());
        let (seq, query) = m.take_due_search(1.31).unwrap_or((0, String::new()));
        assert_eq!(seq, 1);
        assert_eq!(query, "gemma 4");
        assert_eq!(m.remote.in_flight.as_deref(), Some("gemma 4"));

        // Merge deduplicates against existing local rows
        m.apply_remote_results(
            seq,
            Ok(vec![
                sample_row("unsloth/Qwen3.5-2B-GGUF", "Pull"),
                sample_row("unsloth/gemma-4-E2B-it-GGUF", "Pull"),
            ]),
        );
        assert!(m.remote.in_flight.is_none());
        assert_eq!(m.remote.results.len(), 1);
        assert_eq!(m.remote.results[0].name, "unsloth/gemma-4-E2B-it-GGUF");

        // Live pull progress formats percentage and MB cleanly
        m.active_pull = Some(PullStatus {
            repo_id: "unsloth/gemma-4-E2B-it-GGUF".into(),
            quant: "Q4_K_M".into(),
            downloaded_bytes: 0,
            total_bytes: 0,
        });
        m.apply_pull_progress(&DownloadProgress {
            repo_id: "unsloth/gemma-4-E2B-it-GGUF".into(),
            file: "gemma-4.gguf".into(),
            downloaded_bytes: 524_288_000,
            total_bytes: 1_048_576_000,
        });
        assert_eq!(
            m.active_pull.as_ref().map(PullStatus::label).as_deref(),
            Some("50% · 500 / 1000 MB")
        );

        // 403 gated repo surfaces actionable error banner and dismiss clears it
        m.apply_pull_error("401/403 Gated repo — set HF_TOKEN".into());
        assert!(m.active_pull.is_none());
        assert!(m.error.contains("HF_TOKEN"));
        m.dismiss_error();
        assert!(m.error.is_empty());

        // Two-step local model delete arm/cancel state
        m.arm_delete("unsloth/Qwen3.5-2B-GGUF");
        assert_eq!(m.confirm_delete.as_deref(), Some("unsloth/Qwen3.5-2B-GGUF"));
        m.cancel_delete();
        assert!(m.confirm_delete.is_none());
    }
}
