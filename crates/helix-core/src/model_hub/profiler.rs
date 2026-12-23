//! Detects host capabilities that decide which models can actually run locally.

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
use std::process::Command;

use serde::{Deserialize, Serialize};
use sysinfo::{Disks, System};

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
fn bytes_to_gb(bytes: u64) -> f32 {
    (bytes as f64 / GIB) as f32
}

/// Probe CPU/RAM/VRAM/disk/power state without requiring elevated privileges.
pub fn detect_hardware() -> HardwareProfile {
    let mut sys = System::new_all();
    sys.refresh_all();

    let ram_gb = bytes_to_gb(sys.total_memory());

    HardwareProfile {
        cpu_cores: sys.cpus().len(),
        ram_gb,
        vram_gb: detect_gpu_vram_gb(ram_gb),
        free_disk_gb: free_data_disk_gb(),
        on_battery: detect_power_state(),
    }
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
    // No mount matched (unusual filesystem layout): fall back to the space
    // available to the whole set rather than refusing every download.
    disks
        .iter()
        .map(|disk| disk.available_space())
        .max()
        .map(bytes_to_gb)
        .unwrap_or(0.0)
}

/// Free space on the volume that stores downloaded models.
fn free_data_disk_gb() -> f32 {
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

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub fn detect_power_state() -> bool {
    false
}

#[cfg(target_os = "linux")]
fn detect_gpu_vram_gb(ram_gb: f32) -> f32 {
    if let Some(mib) = nvidia_smi_vram_mib() {
        return mib / 1024.0;
    }
    rocm_smi_vram_gib().unwrap_or(0.0).max(0.0).min(ram_gb)
}

#[cfg(target_os = "windows")]
fn detect_gpu_vram_gb(_ram_gb: f32) -> f32 {
    nvidia_smi_vram_mib().map(|mib| mib / 1024.0).unwrap_or(0.0)
}

#[cfg(target_os = "macos")]
fn detect_gpu_vram_gb(ram_gb: f32) -> f32 {
    // Apple Silicon uses unified memory; reserve a slice for the OS.
    ram_gb * 0.65
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
fn detect_gpu_vram_gb(_ram_gb: f32) -> f32 {
    0.0
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
fn nvidia_smi_vram_mib() -> Option<f32> {
    let mut cmd = Command::new("nvidia-smi");
    cmd.args(["--query-gpu=memory.total", "--format=csv,noheader,nounits"]);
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
    first_line.parse::<f32>().ok().filter(|value| *value > 0.0)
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
