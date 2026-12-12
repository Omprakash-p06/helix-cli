//! Prebuilt inference-runtime sidecars.
//!
//! Users never compile `llama.cpp` from source to run Helix. Resolution order
//! for a runtime binary is: explicit environment override, the managed sidecar
//! directory (`<data_dir>/bin`, e.g. `~/.local/share/helix/bin`), then `PATH`.
//! When nothing is installed and no compatible endpoint is already listening
//! (Magnitude, Ollama, LM Studio, a hand-started `llama-server`), helix can
//! download the official prebuilt `llama-server` release, verify its SHA-256
//! checksum against the release digest, and install it as a sidecar.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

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
/// Magnitude, Ollama, then LM Studio / a hand-started `llama-server`.
pub const KNOWN_ENDPOINTS: &[&str] = &[
    "http://127.0.0.1:10100",
    "http://127.0.0.1:11434",
    "http://127.0.0.1:8080",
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
    let var = match name {
        LLAMA_SERVER_BIN => LLAMA_SERVER_BIN_ENV,
        MAGNITUDE_BIN => MAGNITUDE_BIN_ENV,
        _ => return None,
    };
    std::env::var(var)
        .ok()
        .filter(|value| !value.trim().is_empty())
        .map(PathBuf::from)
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

/// First `.gguf` in the models directory, if one has been downloaded.
pub fn discover_sidecar_model() -> Option<PathBuf> {
    let entries = std::fs::read_dir(sidecar_models_dir()).ok()?;
    let mut models: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_file()
                && path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("gguf"))
        })
        .collect();
    models.sort();
    models.into_iter().next()
}

async fn endpoint_healthy(client: &reqwest::Client, base: &str) -> bool {
    let url = format!("{}/v1/models", base.trim_end_matches('/'));
    match tokio::time::timeout(Duration::from_secs(1), client.get(url).send()).await {
        Ok(Ok(response)) => response.status().is_success(),
        _ => false,
    }
}

/// Probe `HELIX_RUNTIME_URL` and the well-known local endpoints (Magnitude,
/// Ollama, LM Studio / `llama-server`) and return the first that answers.
pub async fn detect_existing_endpoint() -> Option<String> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(1))
        .build()
        .ok()?;
    if let Ok(url) = std::env::var("HELIX_RUNTIME_URL")
        && !url.trim().is_empty()
        && endpoint_healthy(&client, &url).await
    {
        return Some(url.trim_end_matches('/').to_string());
    }
    for endpoint in KNOWN_ENDPOINTS {
        if endpoint_healthy(&client, endpoint).await {
            return Some((*endpoint).to_string());
        }
    }
    None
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
        .send()
        .await?
        .error_for_status()
        .context("runtime release download failed")?;
    let mut file = std::fs::File::create(destination)?;
    let mut hasher = Sha256::new();
    while let Some(chunk) = response.chunk().await? {
        hasher.update(&chunk);
        file.write_all(&chunk)?;
    }
    file.flush()?;
    let actual = hex::encode(hasher.finalize());
    if !actual.eq_ignore_ascii_case(expected_sha256) {
        if let Err(err) = std::fs::remove_file(destination) {
            eprintln!("[Runtime] Could not remove rejected download: {err}");
        }
        bail!("runtime checksum mismatch: expected {expected_sha256}, got {actual}");
    }
    Ok(())
}

fn extract_archive(archive: &Path, destination: &Path) -> Result<()> {
    std::fs::create_dir_all(destination)?;
    let archive_arg = archive.to_string_lossy().into_owned();
    let dest_arg = destination.to_string_lossy().into_owned();

    let tar_status = Command::new("tar")
        .args(["-xf", &archive_arg, "-C", &dest_arg])
        .status();
    if matches!(tar_status, Ok(status) if status.success()) {
        return Ok(());
    }
    let unzip_status = Command::new("unzip")
        .args(["-o", "-q", &archive_arg, "-d", &dest_arg])
        .status();
    if matches!(unzip_status, Ok(status) if status.success()) {
        return Ok(());
    }
    bail!("no working archive extractor found (tried `tar` and `unzip`) for {archive_arg}")
}

/// Copy every extracted file flat into `destination`.
///
/// Release binaries such as `llama-server` are small launchers linked
/// against sibling shared libraries (`libllama-server-impl.so`, `.dll`s),
/// so the whole tree must be installed together, not just the executable.
fn copy_tree_flat(source_dir: &Path, destination: &Path) -> Result<()> {
    for entry in std::fs::read_dir(source_dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() {
            copy_tree_flat(&path, destination)?;
        } else if path.is_file()
            && let Some(name) = path.file_name()
        {
            std::fs::copy(&path, destination.join(name))?;
        }
    }
    Ok(())
}

/// Download the official prebuilt `llama-server` release for this host,
/// verify its SHA-256 digest, and install it into the sidecar directory.
///
/// Returns the installed binary path without ever compiling `llama.cpp`.
/// Idempotent: an already-installed sidecar binary is returned as-is.
pub async fn install_llama_server() -> Result<PathBuf> {
    let sidecar_bin = sidecar_bin_dir().join(executable_name(LLAMA_SERVER_BIN));
    if sidecar_bin.is_file() {
        return Ok(sidecar_bin);
    }
    let client = reqwest::Client::builder()
        .user_agent(concat!("helix/", env!("CARGO_PKG_VERSION")))
        .build()?;
    let releases: Vec<LatestRelease> = client
        .get(LLAMA_CPP_RELEASES)
        .send()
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
    std::fs::create_dir_all(&downloads)?;
    let archive = downloads.join(&asset.name);
    let extracted = downloads.join(format!("extracted-{}", asset.name));

    download_and_verify(&client, &asset.browser_download_url, &archive, &expected).await?;
    let install = (|| -> Result<PathBuf> {
        extract_archive(&archive, &extracted)?;
        std::fs::create_dir_all(sidecar_bin_dir())?;
        copy_tree_flat(&extracted, &sidecar_bin_dir())?;
        if !sidecar_bin.is_file() {
            bail!("extracted release contains no llama-server binary");
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&sidecar_bin, std::fs::Permissions::from_mode(0o755))?;
        }
        Ok(sidecar_bin.clone())
    })();
    if let Err(err) = std::fs::remove_file(&archive) {
        eprintln!("[Runtime] Could not remove runtime archive: {err}");
    }
    if let Err(err) = std::fs::remove_dir_all(&extracted) {
        eprintln!("[Runtime] Could not remove extracted runtime: {err}");
    }
    install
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
