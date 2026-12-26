//! Local storage tier detection and sequential read micro-benchmark.

#[cfg(windows)]
use std::process::Command;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

/// Detected local storage bandwidth tier for honest SSD offload planning.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StorageClass {
    NvmePcie4Plus,
    NvmePcie3,
    SataOrSlow,
    #[default]
    Unknown,
}

impl StorageClass {
    /// Human-readable storage class badge for CLI and Rune UI.
    pub fn label(self) -> &'static str {
        match self {
            Self::NvmePcie4Plus => "NVMe PCIe 4.0+",
            Self::NvmePcie3 => "NVMe PCIe 3.0",
            Self::SataOrSlow => "SATA / Slow",
            Self::Unknown => "Storage (Unknown)",
        }
    }

    /// Conservative sequential read estimate in MB/s.
    pub fn est_read_mb_s(self) -> u32 {
        match self {
            Self::NvmePcie4Plus => 5000,
            Self::NvmePcie3 => 2800,
            Self::SataOrSlow => 500,
            Self::Unknown => 1200,
        }
    }
}

static STORAGE_CLASS_CACHE: OnceLock<StorageClass> = OnceLock::new();

/// Detect the local storage tier once per boot using read-only OS queries.
pub fn detect_storage_class() -> StorageClass {
    *STORAGE_CLASS_CACHE.get_or_init(probe_storage_class_once)
}

/// Optional micro-benchmark in `dir` (cleans up temp file immediately) returning MB/s.
pub fn benchmark_storage_mb_s(dir: &std::path::Path) -> Option<u32> {
    std::fs::create_dir_all(dir).ok()?;
    let tmp = dir.join(format!(".helix_io_probe_{}.tmp", std::process::id()));
    std::fs::write(&tmp, vec![0x5Au8; 4 * 1024 * 1024]).ok()?;
    let start = std::time::Instant::now();
    let read_res = std::fs::read(&tmp);
    let elapsed = start.elapsed().as_secs_f64();
    if let Err(err) = std::fs::remove_file(&tmp) {
        eprintln!("[Profiler] Failed to remove temp IO probe file: {err}");
    }
    let bytes = read_res.ok()?.len();
    if elapsed <= 0.0 {
        return None;
    }
    #[expect(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "MB/s benchmark throughput fits cleanly in u32"
    )]
    let mb_s = ((bytes as f64 / (1024.0 * 1024.0)) / elapsed).clamp(1.0, 20_000.0) as u32;
    Some(mb_s)
}

/// Classify a measured sequential read speed (MB/s) into `StorageClass`.
pub fn classify_storage_speed(mb_s: u32) -> StorageClass {
    match mb_s {
        4000.. => StorageClass::NvmePcie4Plus,
        1000..=3999 => StorageClass::NvmePcie3,
        _ => StorageClass::SataOrSlow,
    }
}

fn probe_storage_class_once() -> StorageClass {
    #[cfg(target_os = "linux")]
    {
        let has_nvme = std::fs::read_dir("/sys/block")
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .any(|e| e.file_name().to_string_lossy().starts_with("nvme"));
        return if has_nvme {
            StorageClass::NvmePcie3
        } else {
            StorageClass::SataOrSlow
        };
    }
    #[cfg(target_os = "macos")]
    {
        return StorageClass::NvmePcie4Plus;
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let out = Command::new("powershell.exe")
            .creation_flags(0x0800_0000)
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "(Get-PhysicalDisk | Select-Object -First 1 -ExpandProperty BusType)",
            ])
            .output();
        if let Ok(o) = out {
            let bus = String::from_utf8_lossy(&o.stdout)
                .trim()
                .to_ascii_lowercase();
            if bus.contains("nvme") {
                return StorageClass::NvmePcie4Plus;
            }
            if bus.contains("sata") || bus.contains("usb") || bus.contains("ata") {
                return StorageClass::SataOrSlow;
            }
        }
        StorageClass::Unknown
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        StorageClass::Unknown
    }
}
