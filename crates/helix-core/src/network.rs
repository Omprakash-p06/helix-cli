//! Offline sessions perform local deterministic work without HTTP, even through proxies.
use reqwest::{RequestBuilder, Response};

pub fn offline() -> bool {
    ["HELIX_OFFLINE", "HELIX_ZDR"]
        .iter()
        .any(|key| matches!(std::env::var(key).as_deref(), Ok("1" | "true" | "strict")))
}

pub trait CheckedRequest {
    fn send_checked(self) -> impl Future<Output = anyhow::Result<Response>> + Send;
}

impl CheckedRequest for RequestBuilder {
    async fn send_checked(self) -> anyhow::Result<Response> {
        anyhow::ensure!(!offline(), "HTTP disabled by Helix offline policy");
        Ok(self.send().await?)
    }
}
