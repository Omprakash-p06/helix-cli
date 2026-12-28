//! One snapshot for diagnosis, ranking and local execution.
use super::{
    profiler::{self, HardwareProfile},
    ranker::DISK_SAFETY_BUFFER_GB,
};
use sysinfo::{Components, System};

#[derive(Debug, Clone)]
pub struct HardwareGovernor {
    pub hardware: HardwareProfile,
    pub available_ram_gb: f32,
    pub available_vram_gb: Option<f32>,
    pub temperature_c: Option<f32>,
    pub load_percent: f32,
}

#[derive(Debug, Clone, Copy)]
pub struct ExecutionPlan {
    pub threads: usize,
    pub throttled: bool,
    pub gpu: bool,
}

impl HardwareGovernor {
    pub fn probe() -> Self {
        let mut sys = System::new();
        sys.refresh_cpu_usage();
        sys.refresh_memory();
        let ram_gb = profiler::bytes_to_gb(sys.total_memory());
        let gpu = profiler::gpu(ram_gb);
        let on_battery = profiler::detect_power_state();
        let free_disk_gb = profiler::free_data_disk_gb();
        let temperature_c = Components::new_with_refreshed_list()
            .iter()
            .filter_map(|sensor| sensor.temperature())
            .chain(gpu.temperature)
            .filter(|temp| (0.0..=130.0).contains(temp))
            .reduce(f32::max);
        sys.refresh_cpu_usage();
        Self {
            hardware: HardwareProfile {
                cpu_cores: sys.cpus().len(),
                ram_gb,
                vram_gb: gpu.total,
                free_disk_gb,
                on_battery,
            },
            available_ram_gb: profiler::bytes_to_gb(sys.available_memory()),
            available_vram_gb: gpu.free,
            temperature_c,
            load_percent: sys.global_cpu_usage().max(gpu.load.unwrap_or_default()),
        }
    }

    pub fn plan(&self) -> ExecutionPlan {
        let throttled = self.hardware.on_battery
            || self.temperature_c.is_some_and(|t| t >= 85.)
            || self.load_percent >= 90.
            || self.available_ram_gb < 2.;
        let threads = (self.hardware.cpu_cores / if throttled { 4 } else { 2 }).max(1);
        ExecutionPlan {
            threads,
            throttled,
            gpu: self.available_vram_gb.unwrap_or(self.hardware.vram_gb) >= 0.5,
        }
    }

    pub fn fits_disk(size: f32, free: f32) -> bool {
        size.is_finite() && size >= 0. && size + DISK_SAFETY_BUFFER_GB <= free
    }

    pub fn battery_warning(hw: &HardwareProfile, model: &super::ranker::ModelCandidate) -> bool {
        hw.on_battery && model.requires_ssd_offload
    }

    pub fn headroom(&self) -> HardwareProfile {
        HardwareProfile {
            ram_gb: self.available_ram_gb,
            vram_gb: self.available_vram_gb.unwrap_or(self.hardware.vram_gb),
            ..self.hardware.clone()
        }
    }

    /// Profile for model fit ranking: preserves physical RAM (since `classify_fit_mode`
    /// reserves OS headroom itself) and full discrete GPU VRAM (never double-subtracting
    /// `vram_margin` or collapsing capacity when another local model is loaded).
    pub fn ranking_profile(&self) -> HardwareProfile {
        let vram_gb = self
            .available_vram_gb
            .map_or(self.hardware.vram_gb, |free| {
                self.hardware.vram_gb.max(free)
            });
        HardwareProfile {
            ram_gb: self.hardware.ram_gb.max(self.available_ram_gb),
            vram_gb,
            ..self.hardware.clone()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn headroom_and_thermal_limits() {
        let mut g = HardwareGovernor {
            hardware: HardwareProfile {
                cpu_cores: 12,
                ram_gb: 32.,
                vram_gb: 8.,
                free_disk_gb: 9.,
                on_battery: false,
            },
            available_ram_gb: 7.,
            available_vram_gb: Some(3.),
            temperature_c: None,
            load_percent: 10.,
        };
        assert_eq!(g.headroom().vram_gb, 3.);
        assert_eq!(g.plan().threads, 6);
        g.temperature_c = Some(88.);
        assert_eq!(g.plan().threads, 3);
        g.temperature_c = None;
        g.hardware.on_battery = true;
        assert!(g.plan().throttled);
        assert!(HardwareGovernor::fits_disk(4., 9.));
        assert!(!HardwareGovernor::fits_disk(4., 8.99));
    }
}
