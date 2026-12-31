use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcessInfo {
    pub pid: u32,
    pub parent_pid: Option<u32>,
    pub name: String,
    pub exe_path: String,
    pub cmd: String,
    pub user: String,
    pub status: String,
    pub cpu_percent: f32,
    pub avg_cpu_percent: f32,
    pub peak_cpu_percent: f32,
    pub mem_mb: f64,
    pub avg_mem_mb: f64,
    pub peak_mem_mb: f64,
    pub virtual_mem_mb: f64,
    pub disk_read_bps: u64,
    pub disk_write_bps: u64,
    pub disk_total_bytes: u64,
    pub run_time_sec: u64,
    pub cpu_time_sec: f64,
    pub threads: usize,
    pub priority: String,
    pub category: String, // "app" | "background" | "windows"
    pub is_suspended: bool,
    pub is_eco: bool,
    pub is_self: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiskMetric {
    pub name: String,
    pub mount: String,
    pub kind: String,
    pub total_gb: f64,
    pub used_gb: f64,
    pub free_gb: f64,
    pub read_bps: u64,
    pub write_bps: u64,
    pub active_percent: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NetworkMetric {
    pub name: String,
    pub rx_bps: u64,
    pub tx_bps: u64,
    pub total_rx_bytes: u64,
    pub total_tx_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GpuMetric {
    pub name: String,
    pub available: bool,
    pub utilization_percent: f32,
    pub mem_used_mb: f64,
    pub mem_total_mb: f64,
    pub temperature_c: Option<f32>,
    pub clock_mhz: Option<u32>,
    pub power_w: Option<f32>,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryPoint {
    pub ts: u64, // unix epoch seconds
    pub cpu: f32,
    pub mem_percent: f32,
    pub mem_used_gb: f64,
    pub disk_read_mbps: f64,
    pub disk_write_mbps: f64,
    pub disk_active: f32,
    pub net_rx_mbps: f64,
    pub net_tx_mbps: f64,
    pub gpu: f32,
    pub gpu_mem_percent: f32,
    pub gpu_temp: Option<f32>,
    pub top_cpu_name: String,
    pub top_cpu_val: f32,
    pub top_mem_name: String,
    pub top_mem_mb: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppAggregate {
    pub name: String,
    pub exe_path: String,
    pub sample_count: u64,
    pub cpu_sum: f64,
    pub cpu_peak: f32,
    pub mem_sum_mb: f64,
    pub mem_peak_mb: f64,
    pub disk_bytes_delta: u64,
    pub cpu_time_sec: f64,
    pub last_seen_ts: u64,
    pub instance_count_last: usize,
    pub last_cpu: f32,
    pub last_mem_mb: f64,
    pub category: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppAnalyticsItem {
    pub name: String,
    pub exe_path: String,
    pub category: String,
    pub avg_cpu: f32,
    pub peak_cpu: f32,
    pub current_cpu: f32,
    pub avg_mem_mb: f64,
    pub peak_mem_mb: f64,
    pub current_mem_mb: f64,
    pub disk_total_mb: f64,
    pub cpu_time_sec: f64,
    pub samples: u64,
    pub active_seconds: u64,
    pub load_score: f32,
    pub instances: usize,
    pub mem_growth_mb: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryResponse {
    pub range: String,
    pub points: Vec<HistoryPoint>,
    pub avg_cpu: f32,
    pub max_cpu: f32,
    pub min_cpu: f32,
    pub p95_cpu: f32,
    pub avg_mem: f32,
    pub max_mem: f32,
    pub avg_gpu: f32,
    pub max_gpu: f32,
    pub avg_disk_mbps: f64,
    pub avg_net_mbps: f64,
    pub peak_cpu_ts: u64,
    pub peak_cpu_proc: String,
    pub peak_mem_ts: u64,
    pub peak_mem_proc: String,
    pub total_saved_points: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnalyticsInsight {
    pub kind: String, // "cpu" | "mem" | "disk" | "leak" | "info"
    pub title: String,
    pub detail: String,
    pub value: String,
    pub app_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnalyticsResponse {
    pub range: String,
    pub items: Vec<AppAnalyticsItem>,
    pub insights: Vec<AnalyticsInsight>,
    pub tracked_seconds: u64,
    pub total_samples: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemSummary {
    pub ts: u64,
    pub os_name: String,
    pub host_name: String,
    pub cpu_brand: String,
    pub cpu_physical_cores: usize,
    pub cpu_logical_cores: usize,
    pub cpu_freq_mhz: u64,
    pub cpu_usage: f32,
    pub cpu_per_core: Vec<f32>,
    pub mem_total_gb: f64,
    pub mem_used_gb: f64,
    pub mem_avail_gb: f64,
    pub mem_percent: f32,
    pub swap_total_gb: f64,
    pub swap_used_gb: f64,
    pub uptime_sec: u64,
    pub process_count: usize,
    pub total_threads: usize,
    pub disks: Vec<DiskMetric>,
    pub total_disk_read_bps: u64,
    pub total_disk_write_bps: u64,
    pub networks: Vec<NetworkMetric>,
    pub total_rx_bps: u64,
    pub total_tx_bps: u64,
    pub gpu: GpuMetric,
    pub top_cpu_name: String,
    pub top_cpu_val: f32,
    pub top_mem_name: String,
    pub top_mem_mb: f64,
    pub self_cpu: f32,
    pub self_mem_mb: f64,
    pub is_admin: bool,
    pub history_points_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LiveSnapshot {
    pub summary: SystemSummary,
    pub processes: Vec<ProcessInfo>,
    pub history_60s: Vec<HistoryPoint>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StartupEntry {
    pub id: String,
    pub name: String,
    pub command: String,
    pub location: String,
    pub scope: String, // "HKCU" | "HKLM" | "Folder"
    pub enabled: bool,
    pub exe_path: String,
    pub impact: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServiceEntry {
    pub name: String,
    pub display_name: String,
    pub status: String,
    pub start_type: String,
    pub pid: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    pub interval_ms: u64,
    pub theme: String, // "dark" | "light"
    pub always_on_top: bool,
    pub accent_color: String,
    pub paused: bool,
    pub history_retention_hours: u64,
    pub compact_mode: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            interval_ms: 1000,
            theme: "dark".to_string(),
            always_on_top: false,
            accent_color: "#60cdff".to_string(),
            paused: false,
            history_retention_hours: 168, // 7 days
            compact_mode: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActionResult {
    pub ok: bool,
    pub message: String,
}
