//! Prebuilt inference-runtime sidecars.
//!
//! Users never compile `llama.cpp` from source to run Helix. Resolution order
//! for a runtime binary is: explicit environment override, the managed sidecar
//! directory (`<data_dir>/bin`, e.g. `~/.local/share/helix/bin`), then `PATH`.
//! When nothing is installed and no compatible endpoint is already listening
//! (Magnitude, Ollama, LM Studio, a hand-started `llama-server`), helix can
//! download the official prebuilt `llama-server` release, verify its SHA-256
//! checksum against the release digest, and install it as a sidecar.

mod archive;
use crate::network::CheckedRequest;
pub use archive::discover_sidecar_model;
use archive::install_archive;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::io::AsyncWriteExt as _;

use anyhow::{Context, Result, bail};
use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::model_hub::catalog::data_dir;

/// File name of the fallback inference server binary.
pub const LLAMA_SERVER_BIN: &str = "llama-server";
/// File name of the primary inference runtime binary.
pub const MAGNITUDE_BIN: &str = "magnitude";

/// Environment override for the `llama-server` binary path.
pub const LLAMA_SERVER_BIN_ENV: &str = "HELIX_LLAMA_SERVER_BIN";
/// Environment override for the `magnitude` binary path.
pub const MAGNITUDE_BIN_ENV: &str = "HELIX_MAGNITUDE_BIN";

/// Recent llama.cpp releases. The `bXXXX` build releases carry the prebuilt
/// binaries; `/releases/latest` may point at a tag-only release, so callers
/// scan this list for the first release with a matching asset.
const LLAMA_CPP_RELEASES: &str =
    "https://api.github.com/repos/ggml-org/llama.cpp/releases?per_page=5";

/// OpenAI-compatible endpoints helix reuses when they are already serving:
/// Magnitude, llama-server, Ollama, then LM Studio.
pub const KNOWN_ENDPOINTS: &[&str] = &[
    "http://127.0.0.1:10100",
    "http://127.0.0.1:8080",
    "http://127.0.0.1:11434",
    "http://127.0.0.1:1234",
];

/// Directory holding managed sidecar binaries: `<data_dir>/bin`.
pub fn sidecar_bin_dir() -> PathBuf {
    data_dir().join("bin")
}

/// Directory holding downloaded GGUF models: `<data_dir>/models`.
pub fn sidecar_models_dir() -> PathBuf {
    data_dir().join("models")
}

fn executable_name(name: &str) -> String {
    if cfg!(windows) && !name.ends_with(".exe") {
        format!("{name}.exe")
    } else {
        name.to_string()
    }
}

fn env_override(name: &str) -> Option<PathBuf> {
    let vars: &[&str] = match name {
        LLAMA_SERVER_BIN => &[LLAMA_SERVER_BIN_ENV, "HELIX_LLAMA_SERVER"],
        MAGNITUDE_BIN => &[MAGNITUDE_BIN_ENV],
        "oktin" => &["HELIX_OKTIN_BIN"],
        "oktin-edge" => &["HELIX_OKTIN_EDGE_BIN"],
        _ => return None,
    };
    vars.iter().find_map(|var| {
        std::env::var(var)
            .ok()
            .filter(|value| !value.trim().is_empty())
            .map(PathBuf::from)
    })
}

/// Locate a runtime binary: env override, sidecar directory, then `PATH`.
pub fn find_runtime_binary(name: &str) -> Option<PathBuf> {
    if let Some(override_path) = env_override(name) {
        return Some(override_path);
    }
    let exe = executable_name(name);
    let sidecar = sidecar_bin_dir().join(&exe);
    if sidecar.is_file() {
        return Some(sidecar);
    }
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        for candidate in [dir.join(&exe), dir.join(name)] {
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

/// [`find_runtime_binary`] or the bare program name for `Command::new`.
pub fn resolve_runtime_binary(name: &str) -> PathBuf {
    find_runtime_binary(name).unwrap_or_else(|| PathBuf::from(name))
}

/// Ordered discovery. Reject HTTP error pages, redirects and empty model lists.
pub async fn first_ready(endpoints: &[&str]) -> Option<String> {
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(1))
        .build()
        .ok()?;
    for base in endpoints {
        let base = base.trim_end_matches('/');
        let Ok(response) = client.get(format!("{base}/v1/models")).send_checked().await else {
            continue;
        };
        if response.status().is_success()
            && let Ok(body) = response.json::<serde_json::Value>().await
            && body["data"].as_array().is_some_and(|models| {
                models
                    .iter()
                    .any(|m| m["id"].as_str().is_some_and(|id| !id.trim().is_empty()))
            })
        {
            return Some(base.to_owned());
        }
    }
    None
}

/// Probe local servers concurrently, preserving preference order.
pub async fn live_endpoints() -> Vec<String> {
    let (oktin, magnitude, llama, ollama, lmstudio) = tokio::join!(
        super::oktin::existing(),
        first_ready(&KNOWN_ENDPOINTS[..1]),
        first_ready(&KNOWN_ENDPOINTS[1..2]),
        first_ready(&KNOWN_ENDPOINTS[2..3]),
        first_ready(&KNOWN_ENDPOINTS[3..])
    );
    [oktin, magnitude, llama, ollama, lmstudio]
        .into_iter()
        .flatten()
        .collect()
}
pub async fn detect_existing_endpoint() -> Option<String> {
    if let Some(url) = super::oktin::existing().await {
        return Some(url);
    }
    let custom = std::env::var("HELIX_RUNTIME_URL").ok();
    let endpoints = custom
        .as_deref()
        .into_iter()
        .filter(|url| !url.trim().is_empty())
        .chain(KNOWN_ENDPOINTS.iter().copied())
        .collect::<Vec<_>>();
    first_ready(&endpoints).await
}

/// Operating system of the current host, for release-asset selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeOs {
    Linux,
    MacOs,
    Windows,
}

/// CPU architecture of the current host, for release-asset selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeArch {
    X86_64,
    Arm64,
}

/// Host platform helix is running on.
pub fn current_platform() -> (RuntimeOs, RuntimeArch) {
    let os = if cfg!(target_os = "macos") {
        RuntimeOs::MacOs
    } else if cfg!(windows) {
        RuntimeOs::Windows
    } else {
        RuntimeOs::Linux
    };
    let arch = if cfg!(target_arch = "aarch64") {
        RuntimeArch::Arm64
    } else {
        RuntimeArch::X86_64
    };
    (os, arch)
}

/// One downloadable asset of an upstream inference-runtime release.
#[derive(Debug, Clone, Deserialize)]
pub struct ReleaseAsset {
    pub name: String,
    pub browser_download_url: String,
    #[serde(default)]
    pub digest: Option<String>,
    #[serde(default)]
    pub size: u64,
}

#[derive(Debug, Clone, Deserialize)]
struct LatestRelease {
    assets: Vec<ReleaseAsset>,
}

/// Score a `llama.cpp` release asset for a host platform.
///
/// Assets for another OS or architecture score `None`; among the rest,
/// Vulkan builds are preferred, CUDA builds deprioritised (they need a
/// matching driver stack), and `.tar.gz` archives win ties because every
/// platform ships a `tar` extractor.
fn asset_score(name: &str, os: RuntimeOs, arch: RuntimeArch) -> Option<i32> {
    let lower = name.to_ascii_lowercase();
    if !lower.contains("llama") || !(lower.ends_with(".zip") || lower.ends_with(".tar.gz")) {
        return None;
    }
    let os_matches = match os {
        RuntimeOs::Linux => {
            (lower.contains("ubuntu") || lower.contains("linux")) && !lower.contains("android")
        }
        RuntimeOs::MacOs => lower.contains("macos"),
        RuntimeOs::Windows => lower.contains("win"),
    };
    let arch_matches = match arch {
        RuntimeArch::X86_64 => lower.contains("x64") || lower.contains("x86_64"),
        RuntimeArch::Arm64 => lower.contains("arm64") || lower.contains("aarch64"),
    };
    if !os_matches || !arch_matches {
        return None;
    }
    let mut score: i32 = 100;
    if lower.contains("vulkan") {
        score += 50;
    }
    if lower.contains("cuda") || lower.contains("sycl") || lower.contains("snapdragon") {
        score -= 100;
    }
    if lower.ends_with(".tar.gz") {
        score += 10;
    }
    Some(score)
}

/// Best-matching `llama.cpp` release asset for a host platform.
pub fn select_llama_asset(
    assets: &[ReleaseAsset],
    os: RuntimeOs,
    arch: RuntimeArch,
) -> Option<&ReleaseAsset> {
    assets
        .iter()
        .max_by_key(|asset| asset_score(&asset.name, os, arch).unwrap_or(i32::MIN))
        .filter(|asset| asset_score(&asset.name, os, arch).is_some())
}

async fn download_and_verify(
    client: &reqwest::Client,
    url: &str,
    destination: &Path,
    expected_sha256: &str,
) -> Result<()> {
    let mut response = client
        .get(url)
        .send_checked()
        .await?
        .error_for_status()
        .context("runtime release download failed")?;
    let mut file = tokio::fs::File::create(destination).await?;
    let mut hasher = Sha256::new();
    while let Some(chunk) = response.chunk().await? {
        hasher.update(&chunk);
        file.write_all(&chunk).await?;
    }
    file.flush().await?;
    drop(file);
    let actual = hex::encode(hasher.finalize());
    if !actual.eq_ignore_ascii_case(expected_sha256) {
        if let Err(err) = tokio::fs::remove_file(destination).await {
            eprintln!("[Runtime] Could not remove rejected download: {err}");
        }
        bail!("runtime checksum mismatch: expected {expected_sha256}, got {actual}");
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum InstallMode {
    ReuseExisting,
    ForceOverwrite,
}

/// Download the official prebuilt `llama-server` release for this host,
/// verify its SHA-256 digest, and install it into the sidecar directory.
///
/// Returns the installed binary path without ever compiling `llama.cpp`.
/// Idempotent: an already-installed sidecar binary is returned as-is.
pub async fn install_llama_server() -> Result<PathBuf> {
    install_llama_server_inner(InstallMode::ReuseExisting).await
}

/// Download and overwrite the sidecar `llama-server` with the latest upstream
/// `ggml-org/llama.cpp` prebuilt release.
pub async fn update_llama_server() -> Result<PathBuf> {
    install_llama_server_inner(InstallMode::ForceOverwrite).await
}

async fn install_llama_server_inner(mode: InstallMode) -> Result<PathBuf> {
    let sidecar_bin = sidecar_bin_dir().join(executable_name(LLAMA_SERVER_BIN));
    if mode == InstallMode::ReuseExisting && sidecar_bin.is_file() {
        return Ok(sidecar_bin);
    }
    let client = reqwest::Client::builder()
        .user_agent(concat!("helix/", env!("CARGO_PKG_VERSION")))
        .build()?;
    let releases: Vec<LatestRelease> = client
        .get(LLAMA_CPP_RELEASES)
        .send_checked()
        .await?
        .error_for_status()
        .context("failed to query llama.cpp releases")?
        .json()
        .await
        .context("failed to parse the llama.cpp release metadata")?;

    let (os, arch) = current_platform();
    let asset = releases
        .iter()
        .find_map(|release| select_llama_asset(&release.assets, os, arch))
        .context("no prebuilt llama-server release asset matches this platform")?;
    let expected = asset
        .digest
        .as_deref()
        .and_then(|digest| digest.strip_prefix("sha256:"))
        .filter(|hex_digest| !hex_digest.is_empty())
        .with_context(|| {
            format!(
                "release asset {} carries no SHA-256 digest; refusing an unverified download",
                asset.name
            )
        })?
        .to_string();

    let downloads = sidecar_bin_dir().join("downloads");
    tokio::fs::create_dir_all(&downloads).await?;
    let archive = downloads.join(&asset.name);
    let extracted = downloads.join(format!("extracted-{}", asset.name));

    download_and_verify(&client, &asset.browser_download_url, &archive, &expected).await?;
    tokio::task::spawn_blocking(move || install_archive(archive, extracted, sidecar_bin)).await?
}
#[cfg(test)]
mod tests {
    use super::*;

    fn asset(name: &str) -> ReleaseAsset {
        ReleaseAsset {
            name: name.to_string(),
            browser_download_url: format!("https://example.invalid/{name}"),
            digest: Some("sha256:deadbeef".to_string()),
            size: 1,
        }
    }

    fn names() -> Vec<ReleaseAsset> {
        [
            "llama-b13171-bin-ubuntu-x64.tar.gz",
            "llama-b13171-bin-ubuntu-vulkan-x64.tar.gz",
            "llama-b13171-bin-ubuntu-cuda-13.5-x64.tar.gz",
            "llama-b13171-bin-macos-arm64.tar.gz",
            "llama-b13171-bin-win-vulkan-x64.zip",
            "llama-b13171-bin-win-cpu-x64.zip",
            "llama-b13171-bin-linux-arm64-snapdragon.tar.gz",
            "llama-b13171-bin-android-arm64.tar.gz",
            "llama-b13171-bin-ubuntu-arm64.tar.gz",
            "llama-b13171-ui.tar.gz",
        ]
        .iter()
        .map(|name| asset(name))
        .collect()
    }

    #[test]
    fn linux_x64_prefers_vulkan_over_plain_and_cuda() {
        let assets = names();
        let picked = select_llama_asset(&assets, RuntimeOs::Linux, RuntimeArch::X86_64)
            .expect("linux x64 asset");
        assert_eq!(picked.name, "llama-b13171-bin-ubuntu-vulkan-x64.tar.gz");
    }

    #[test]
    fn macos_arm64_picks_the_tarball() {
        let assets = names();
        let picked = select_llama_asset(&assets, RuntimeOs::MacOs, RuntimeArch::Arm64)
            .expect("macos arm64 asset");
        assert_eq!(picked.name, "llama-b13171-bin-macos-arm64.tar.gz");
    }

    #[test]
    fn windows_x64_prefers_vulkan() {
        let assets = names();
        let picked = select_llama_asset(&assets, RuntimeOs::Windows, RuntimeArch::X86_64)
            .expect("windows x64 asset");
        assert_eq!(picked.name, "llama-b13171-bin-win-vulkan-x64.zip");
    }

    #[test]
    fn linux_arm64_avoids_android_and_snapdragon_builds() {
        let assets = names();
        let picked = select_llama_asset(&assets, RuntimeOs::Linux, RuntimeArch::Arm64)
            .expect("linux arm64 asset");
        assert_eq!(picked.name, "llama-b13171-bin-ubuntu-arm64.tar.gz");
    }

    #[test]
    fn an_unmatched_platform_gets_no_asset() {
        let assets = names();
        let picked = select_llama_asset(&assets, RuntimeOs::Windows, RuntimeArch::Arm64);
        assert!(picked.is_none());
    }
}
