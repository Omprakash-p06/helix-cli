//! Detects host capabilities that decide which models can actually run locally.

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
use std::process::Command;

use serde::{Deserialize, Serialize};
use sysinfo::Disks;

pub use super::storage_probe::{
    StorageClass, benchmark_storage_mb_s, classify_storage_speed, detect_storage_class,
};

const GIB: f64 = 1024.0 * 1024.0 * 1024.0;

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

/// Select the highest-VRAM GPU from adapter totals (in GiB), preferring discrete GPUs
/// over small iGPU carveouts (e.g. 512 MB AMD iGPU alongside a 4 GB discrete GPU).
pub fn select_best_vram_gb(adapter_vram_gb: &[f32]) -> f32 {
    adapter_vram_gb
        .iter()
        .copied()
        .filter(|v| v.is_finite() && *v > 0.0)
        .fold(0.0_f32, f32::max)
}

pub(super) fn gpu(_ram: f32) -> Gpu {
    #[cfg(any(target_os = "linux", windows))]
    if let Some(gpu) = nvidia() {
        return gpu;
    }
    #[cfg(target_os = "windows")]
    let total = windows_adapter_vram_gib().unwrap_or(0.0);
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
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
    let mut best: Option<Gpu> = None;
    for line in text.lines() {
        let mut fields = line.trim().split(',').map(|s| s.trim().parse::<f32>().ok());
        let Some(Some(total_mib)) = fields.next() else {
            continue;
        };
        let candidate = Gpu {
            total: total_mib / 1024.,
            free: fields.next().flatten().map(|m| m / 1024.),
            temperature: fields.next().flatten(),
            load: fields.next().flatten(),
        };
        if best.as_ref().is_none_or(|b| candidate.total > b.total) {
            best = Some(candidate);
        }
    }
    best
}

#[cfg(target_os = "windows")]
fn windows_adapter_vram_gib() -> Option<f32> {
    use std::os::windows::process::CommandExt as _;
    let output = Command::new("powershell.exe")
        .creation_flags(0x0800_0000)
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "(Get-CimInstance Win32_VideoController | ForEach-Object { $_.AdapterRAM })",
        ])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let adapters: Vec<f32> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|l| l.trim().parse::<u64>().ok())
        .map(bytes_to_gb)
        .collect();
    let best = select_best_vram_gb(&adapters);
    (best > 0.0).then_some(best)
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
