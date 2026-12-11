//! Detects host capabilities that decide which models can actually run locally.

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
    let disks = Disks::new_with_refreshed_list();
    let free_bytes = disks
        .iter()
        .map(|disk| disk.available_space())
        .max()
        .unwrap_or(0);

    HardwareProfile {
        cpu_cores: sys.cpus().len(),
        ram_gb,
        vram_gb: detect_gpu_vram_gb(ram_gb),
        free_disk_gb: bytes_to_gb(free_bytes),
        on_battery: detect_on_battery(),
    }
}

#[cfg(target_os = "linux")]
fn detect_on_battery() -> bool {
    let Ok(entries) = std::fs::read_dir("/sys/class/power_supply") else {
        return false;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let kind = std::fs::read_to_string(path.join("type")).unwrap_or_default();
        if kind.trim() != "Battery" {
            continue;
        }
        let status = std::fs::read_to_string(path.join("status")).unwrap_or_default();
        if status.trim() == "Discharging" {
            return true;
        }
    }
    false
}

#[cfg(target_os = "macos")]
fn detect_on_battery() -> bool {
    Command::new("pmset")
        .args(["-g", "batt"])
        .output()
        .map(|output| String::from_utf8_lossy(&output.stdout).contains("Battery Power"))
        .unwrap_or(false)
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn detect_on_battery() -> bool {
    false
}

#[cfg(target_os = "linux")]
fn detect_gpu_vram_gb(ram_gb: f32) -> f32 {
    if let Some(mib) = nvidia_smi_vram_mib() {
        return mib / 1024.0;
    }
    rocm_smi_vram_gib().unwrap_or(0.0).max(0.0).min(ram_gb)
}

#[cfg(target_os = "macos")]
fn detect_gpu_vram_gb(ram_gb: f32) -> f32 {
    // Apple Silicon uses unified memory; reserve a slice for the OS.
    ram_gb * 0.65
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn detect_gpu_vram_gb(_ram_gb: f32) -> f32 {
    0.0
}

#[cfg(target_os = "linux")]
fn nvidia_smi_vram_mib() -> Option<f32> {
    let output = Command::new("nvidia-smi")
        .args(["--query-gpu=memory.total", "--format=csv,noheader,nounits"])
        .output()
        .ok()?;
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
