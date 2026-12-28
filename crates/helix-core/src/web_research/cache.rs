//! Conditional HTTP disk cache (`ETag` / `If-Modified-Since`) under `web_cache/`.

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::model_hub::catalog::data_dir;

/// One cached HTTP response with conditional revalidation headers.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CachedResponse {
    pub url: String,
    pub final_url: String,
    pub status_code: u16,
    pub content_type: Option<String>,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub body: String,
    pub fetched_at_epoch_secs: u64,
}

/// File-backed conditional HTTP cache stored in `~/.local/share/helix/web_cache/`.
#[derive(Debug, Clone)]
pub struct WebCache {
    dir: PathBuf,
}

impl WebCache {
    /// Open the default Helix web cache directory.
    pub fn open_default() -> Self {
        Self {
            dir: data_dir().join("web_cache"),
        }
    }

    /// Open a cache rooted at an explicit directory (primarily for tests).
    pub fn at_dir(dir: PathBuf) -> Self {
        Self { dir }
    }

    fn key_path(&self, url: &str) -> PathBuf {
        let hash = hex::encode(Sha256::digest(url.as_bytes()));
        self.dir.join(format!("{hash}.json"))
    }

    /// Load a previously cached response for `url`, if present and valid JSON.
    pub fn get(&self, url: &str) -> Option<CachedResponse> {
        let path = self.key_path(url);
        let raw = fs::read_to_string(path).ok()?;
        serde_json::from_str(&raw).ok()
    }

    /// Persist a fetched response for conditional revalidation on future requests.
    pub fn put(&self, entry: &CachedResponse) -> anyhow::Result<()> {
        fs::create_dir_all(&self.dir)?;
        let path = self.key_path(&entry.url);
        let tmp = path.with_extension("json.tmp");
        let payload = serde_json::to_string(entry)?;
        fs::write(&tmp, payload)?;
        fs::rename(&tmp, &path)?;
        Ok(())
    }

    /// Current Unix timestamp in seconds.
    pub fn now_epoch_secs() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn web_cache_round_trips_conditional_headers() {
        let dir = tempdir().unwrap();
        let cache = WebCache::at_dir(dir.path().to_path_buf());
        let entry = CachedResponse {
            url: "https://example.org/docs".to_string(),
            final_url: "https://example.org/docs".to_string(),
            status_code: 200,
            content_type: Some("text/html".to_string()),
            etag: Some("\"abc123\"".to_string()),
            last_modified: Some("Wed, 21 Oct 2026 07:28:00 GMT".to_string()),
            body: "<main><p>Cached content</p></main>".to_string(),
            fetched_at_epoch_secs: WebCache::now_epoch_secs(),
        };
        cache.put(&entry).unwrap();

        let loaded = cache.get("https://example.org/docs").unwrap();
        assert_eq!(loaded.etag.as_deref(), Some("\"abc123\""));
        assert_eq!(loaded.body, entry.body);
    }
}
