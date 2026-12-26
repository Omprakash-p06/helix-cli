//! Detects host capabilities that decide which models can actually run locally.

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
use std::process::Command;

use serde::{Deserialize, Serialize};
use std::sync::OnceLock;
use sysinfo::Disks;

const GIB: f64 = 1024.0 * 1024.0 * 1024.0;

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
    use std::time::Instant;
    std::fs::create_dir_all(dir).ok()?;
    let tmp = dir.join(format!(".helix_io_probe_{}.tmp", std::process::id()));
    let payload = vec![0x5Au8; 4 * 1024 * 1024]; // 4 MiB
    std::fs::write(&tmp, &payload).ok()?;
    let start = Instant::now();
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
    if mb_s >= 4000 {
        StorageClass::NvmePcie4Plus
    } else if mb_s >= 1000 {
        StorageClass::NvmePcie3
    } else {
        StorageClass::SataOrSlow
    }
}

fn probe_storage_class_once() -> StorageClass {
    #[cfg(target_os = "linux")]
    {
        if std::fs::read_dir("/sys/block")
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .any(|e| e.file_name().to_string_lossy().starts_with("nvme"))
        {
            return StorageClass::NvmePcie3;
        }
        return StorageClass::SataOrSlow;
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

/// A snapshot of the hardware and power state used for model ranking.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HardwareProfile {
    pub cpu_cores: usize,
    pub ram_gb: f32,
    pub vram_gb: f32,
    pub free_disk_gb: f32,
    pub on_battery: bool,
}

#[expect(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    reason = "Laptop-scale byte counts are exactly representable in f32"
)]
pub(super) fn bytes_to_gb(bytes: u64) -> f32 {
    (bytes as f64 / GIB) as f32
}

/// Probe CPU/RAM/VRAM/disk/power state without requiring elevated privileges.
pub fn detect_hardware() -> HardwareProfile {
    super::governor::HardwareGovernor::probe().hardware
}

/// Free space in GB on the filesystem holding `path`.
///
/// Downloads land on the data volume, so its free space is what the disk
/// safety gate must check. Reporting the roomiest mount instead lets a nearly
/// full volume accept a download it cannot hold.
pub fn free_disk_gb_for(path: &std::path::Path) -> f32 {
    let canonical = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let normalized = canonical
        .to_str()
        .and_then(|s| s.strip_prefix(r"\\?\"))
        .map(std::path::PathBuf::from)
        .unwrap_or(canonical);
    let disks = Disks::new_with_refreshed_list();
    let mut best: Option<(&std::path::Path, usize, u64)> = None;
    for disk in disks.iter() {
        let mount = disk.mount_point();
        if !normalized.starts_with(mount) {
            continue;
        }
        let depth = mount.components().count();
        if best.is_none_or(|(_, best_depth, _)| depth > best_depth) {
            best = Some((mount, depth, disk.available_space()));
        }
    }
    if let Some((_, _, bytes)) = best {
        return bytes_to_gb(bytes);
    }
    0.0
}

/// Free space on the volume that stores downloaded models.
pub(super) fn free_data_disk_gb() -> f32 {
    let data_dir = crate::model_hub::catalog::default_catalog_path();
    free_disk_gb_for(data_dir.parent().unwrap_or(std::path::Path::new(".")))
}

#[cfg(target_os = "linux")]
pub fn detect_power_state() -> bool {
    let Ok(entries) = std::fs::read_dir("/sys/class/power_supply") else {
        return false;
    };
    let mut discharging = false;
    for entry in entries.flatten() {
        let path = entry.path();
        let kind = std::fs::read_to_string(path.join("type")).unwrap_or_default();
        match kind.trim() {
            // Some laptops report a discharging battery while still on mains;
            // an online adapter wins, otherwise telemetry contradicts `doctor`.
            "Mains" | "USB" | "USB_C" | "AC" => {
                let online = std::fs::read_to_string(path.join("online")).unwrap_or_default();
                if online.trim() == "1" {
                    return false;
                }
            }
            "Battery" => {
                let status = std::fs::read_to_string(path.join("status")).unwrap_or_default();
                if status.trim() == "Discharging" {
                    discharging = true;
                }
            }
            _ => {}
        }
    }
    discharging
}

#[cfg(target_os = "macos")]
pub fn detect_power_state() -> bool {
    Command::new("pmset")
        .args(["-g", "batt"])
        .output()
        .map(|output| String::from_utf8_lossy(&output.stdout).contains("Battery Power"))
        .unwrap_or(false)
}

#[cfg(windows)]
pub fn detect_power_state() -> bool {
    use std::os::windows::process::CommandExt;
    Command::new("powershell.exe")
        .creation_flags(0x0800_0000)
        .args(["-NoProfile","-NonInteractive","-Command","Add-Type -AssemblyName System.Windows.Forms; [System.Windows.Forms.SystemInformation]::PowerStatus.PowerLineStatus"])
        .output().is_ok_and(|out| String::from_utf8_lossy(&out.stdout).trim()=="Offline")
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
pub fn detect_power_state() -> bool {
    false
}

#[derive(Default)]
pub(super) struct Gpu {
    pub total: f32,
    pub free: Option<f32>,
    pub temperature: Option<f32>,
    pub load: Option<f32>,
}

pub(super) fn gpu(_ram: f32) -> Gpu {
    #[cfg(any(target_os = "linux", windows))]
    if let Some(gpu) = nvidia() {
        return gpu;
    }
    #[cfg(not(target_os = "macos"))]
    let total = 0.0;
    #[cfg(target_os = "linux")]
    let total = rocm_smi_vram_gib().unwrap_or(total).min(_ram);
    #[cfg(target_os = "macos")]
    let total = _ram * 0.65;
    Gpu {
        total,
        ..Gpu::default()
    }
}

#[cfg(any(target_os = "linux", windows))]
fn nvidia() -> Option<Gpu> {
    let mut cmd = Command::new("nvidia-smi");
    cmd.args([
        "--query-gpu=memory.total,memory.free,temperature.gpu,utilization.gpu",
        "--format=csv,noheader,nounits",
    ]);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let output = cmd.output().ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let first_line = text.lines().next()?.trim();
    let mut fields = first_line.split(',').map(|s| s.trim().parse::<f32>().ok());
    Some(Gpu {
        total: fields.next()?? / 1024.,
        free: fields.next()?.map(|m| m / 1024.),
        temperature: fields.next()?,
        load: fields.next()?,
    })
}

#[cfg(target_os = "linux")]
fn rocm_smi_vram_gib() -> Option<f32> {
    let output = Command::new("rocm-smi")
        .args(["--showmeminfo", "vram"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    for line in text.lines() {
        if let Some((_, value)) = line.split_once("Total Memory (B):")
            && let Ok(bytes) = value.trim().parse::<f64>()
        {
            #[expect(
                clippy::cast_possible_truncation,
                reason = "VRAM totals in GiB are well inside f32's exponent range"
            )]
            return Some((bytes / GIB) as f32);
        }
    }
    None
}
