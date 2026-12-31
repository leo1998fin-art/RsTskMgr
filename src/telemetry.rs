use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use sysinfo::{Disks, Networks, System, Users};

use crate::history::HistoryEngine;
use crate::types::{
    DiskMetric, GpuMetric, HistoryPoint, LiveSnapshot, NetworkMetric, ProcessInfo, SystemSummary,
};
use crate::win32;

pub fn now_unix_sec() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub struct SharedState {
    pub history: Mutex<HistoryEngine>,
    pub latest_snapshot: RwLock<Option<LiveSnapshot>>,
    pub suspended_pids: Mutex<HashSet<u32>>,
    pub eco_pids: Mutex<HashSet<u32>>,
    pub is_admin: bool,
    pub self_pid: u32,
}

impl SharedState {
    pub fn new() -> Arc<Self> {
        let now = now_unix_sec();
        Arc::new(Self {
            history: Mutex::new(HistoryEngine::new(now)),
            latest_snapshot: RwLock::new(None),
            suspended_pids: Mutex::new(HashSet::new()),
            eco_pids: Mutex::new(HashSet::new()),
            is_admin: win32::is_elevated(),
            self_pid: std::process::id(),
        })
    }
}

fn classify_process(name: &str, user: &str, has_taskbar_window: bool) -> String {
    if has_taskbar_window {
        return "app".to_string();
    }
    let n = name.to_lowercase();
    let u = user.to_lowercase();
    if n == "system"
        || n == "system idle process"
        || n == "registry"
        || n == "smss.exe"
        || n == "csrss.exe"
        || n == "wininit.exe"
        || n == "services.exe"
        || n == "lsass.exe"
        || n == "svchost.exe"
        || n == "dwm.exe"
        || n == "winlogon.exe"
        || n == "fontdrvhost.exe"
        || n == "sihost.exe"
        || n == "ctfmon.exe"
        || n == "taskhostw.exe"
        || n == "searchindexer.exe"
        || n == "msmpeng.exe"
        || n == "audiodg.exe"
        || n == "spoolsv.exe"
        || u == "system"
        || u == "local service"
        || u == "network service"
    {
        return "windows".to_string();
    }
    "background".to_string()
}

pub fn start_sampler(state: Arc<SharedState>) {
    // Dedicated GPU poller thread (nvidia-smi takes ~30-80ms, keep main loop ultra snappy)
    let gpu_cache: Arc<RwLock<GpuMetric>> = Arc::new(RwLock::new(GpuMetric {
        name: "GPU".to_string(),
        available: false,
        utilization_percent: 0.0,
        mem_used_mb: 0.0,
        mem_total_mb: 0.0,
        temperature_c: None,
        clock_mhz: None,
        power_w: None,
        source: "Не обнаружен".to_string(),
    }));
    let gpu_cache_bg = Arc::clone(&gpu_cache);
    std::thread::spawn(move || {
        let mut misses: u32 = 0;
        let mut ever_found = false;
        loop {
            if let Some(m) = win32::query_nvidia_gpu() {
                ever_found = true;
                misses = 0;
                if let Ok(mut w) = gpu_cache_bg.write() {
                    *w = m;
                }
            } else if !ever_found {
                misses += 1;
                if misses >= 3 {
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(2000));
        }
    });

    // Main telemetry sampler thread
    std::thread::spawn(move || {
        let mut sys = System::new_all().expect("Failed to initialize sysinfo::System");
        let mut disks =
            Disks::new_with_refreshed_list().expect("Failed to initialize sysinfo::Disks");
        let mut networks =
            Networks::new_with_refreshed_list().expect("Failed to initialize sysinfo::Networks");
        let users =
            Users::new_with_refreshed_list().expect("Failed to initialize sysinfo::Users");

        let os_name = format!(
            "{} {}",
            System::name().unwrap_or_else(|_| "Windows".to_string()),
            System::os_version().unwrap_or_default()
        )
        .trim()
        .to_string();
        let host_name = System::host_name().unwrap_or_else(|_| "PC".to_string());
        let cpu_brand = sys
            .cpus()
            .first()
            .map(|c| c.brand().trim().to_string())
            .unwrap_or_else(|| "CPU".to_string());
        let physical_cores = System::physical_core_count().unwrap_or(1);
        let logical_cores = sys.cpus().len().max(1);

        let mut user_map: HashMap<String, String> = HashMap::new();
        for u in users.iter() {
            user_map.insert(format!("{:?}", u.id()), u.name().to_string());
        }

        // Priority & friendly name caches
        let mut priority_cache: HashMap<u32, String> = HashMap::new();
        let mut friendly_name_cache: HashMap<String, String> = HashMap::new();
        let mut tick: u64 = 0;

        // First warm-up refresh so CPU deltas are immediately accurate
        std::thread::sleep(Duration::from_millis(350));

        let mut last_tick_instant = std::time::Instant::now();

        loop {
            let (interval_ms, paused) = {
                let h = state.history.lock().unwrap();
                (h.settings.interval_ms.clamp(250, 10000), h.settings.paused)
            };

            if paused {
                std::thread::sleep(Duration::from_millis(250));
                last_tick_instant = std::time::Instant::now();
                continue;
            }

            let elapsed_sec = last_tick_instant.elapsed().as_secs_f64().max(0.2);
            last_tick_instant = std::time::Instant::now();

            sys.refresh_cpu_all();
            sys.refresh_memory();
            sys.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
            disks.refresh(true);
            networks.refresh(true);

            let (thread_map, _) = win32::get_process_snapshot_meta();
            let taskbar_pids = win32::get_taskbar_pids();
            let now_ts = now_unix_sec();
            let suspended_set = state.suspended_pids.lock().unwrap().clone();
            let eco_set = state.eco_pids.lock().unwrap().clone();

            let mut total_disk_read_bps: u64 = 0;
            let mut total_disk_write_bps: u64 = 0;
            let mut total_threads: usize = 0;
            let mut self_cpu: f32 = 0.0;
            let mut self_mem_mb: f64 = 0.0;

            let mut processes: Vec<ProcessInfo> = Vec::with_capacity(sys.processes().len());

            // Refresh priority cache every 5 ticks
            let refresh_prio = tick % 5 == 0;
            tick += 1;

            let mut app_cpu_totals: HashMap<String, f32> = HashMap::new();
            let mut app_mem_totals: HashMap<String, f64> = HashMap::new();

            for (pid_obj, p) in sys.processes() {
                let pid = pid_obj.as_u32();
                let raw_name = p.name().to_string_lossy().to_string();
                let exe_path = p
                    .exe()
                    .map(|path| path.to_string_lossy().to_string())
                    .unwrap_or_default();
                let name = if !exe_path.is_empty() {
                    if let Some(cached) = friendly_name_cache.get(&exe_path) {
                        cached.clone()
                    } else {
                        let friendly = win32::get_exe_friendly_name(&exe_path).unwrap_or_else(|| {
                            std::path::Path::new(&raw_name)
                                .file_stem()
                                .and_then(|s| s.to_str())
                                .unwrap_or(&raw_name)
                                .to_string()
                        });
                        friendly_name_cache.insert(exe_path.clone(), friendly.clone());
                        friendly
                    }
                } else {
                    std::path::Path::new(&raw_name)
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or(&raw_name)
                        .to_string()
                };
                let cmd = p
                    .cmd()
                    .iter()
                    .map(|s| s.to_string_lossy().to_string())
                    .collect::<Vec<_>>()
                    .join(" ");
                let user = p
                    .user_id()
                    .and_then(|uid| user_map.get(&format!("{uid:?}")).cloned())
                    .unwrap_or_else(|| "Система".to_string());

                let raw_cpu = p.cpu_usage();
                let norm_cpu = (raw_cpu / logical_cores as f32).clamp(0.0, 100.0);
                let mem_mb = p.memory() as f64 / (1024.0 * 1024.0);
                let virtual_mem_mb = p.virtual_memory() as f64 / (1024.0 * 1024.0);

                let du = p.disk_usage();
                let read_bps = (du.read_bytes as f64 / elapsed_sec) as u64;
                let write_bps = (du.written_bytes as f64 / elapsed_sec) as u64;
                let disk_total = du.total_read_bytes.saturating_add(du.total_written_bytes);
                total_disk_read_bps = total_disk_read_bps.saturating_add(read_bps);
                total_disk_write_bps = total_disk_write_bps.saturating_add(write_bps);

                let threads = *thread_map.get(&pid).unwrap_or(&0);
                total_threads = total_threads.saturating_add(threads);

                if refresh_prio || !priority_cache.contains_key(&pid) {
                    priority_cache.insert(pid, win32::get_process_priority_label(pid));
                }
                let priority = priority_cache
                    .get(&pid)
                    .cloned()
                    .unwrap_or_else(|| "—".to_string());

                let is_self = pid == state.self_pid;
                if is_self {
                    self_cpu = norm_cpu;
                    self_mem_mb = mem_mb;
                }

                let is_suspended = suspended_set.contains(&pid);
                let is_eco = eco_set.contains(&pid);

                let status = if is_suspended {
                    "Приостановлен"
                } else if is_eco {
                    "Эффективность"
                } else {
                    match p.status() {
                        sysinfo::ProcessStatus::Run => "Выполняется",
                        sysinfo::ProcessStatus::Sleep => "Ожидание",
                        sysinfo::ProcessStatus::Zombie => "Зомби",
                        _ => "Выполняется",
                    }
                }
                .to_string();

                let category = classify_process(&raw_name, &user, taskbar_pids.contains(&pid));
                if pid != 0 && !name.eq_ignore_ascii_case("System Idle Process") {
                    *app_cpu_totals.entry(name.clone()).or_insert(0.0) += norm_cpu;
                    *app_mem_totals.entry(name.clone()).or_insert(0.0) += mem_mb;
                }

                let cpu_time_sec = p.accumulated_cpu_time() as f64 / 1000.0;

                processes.push(ProcessInfo {
                    pid,
                    parent_pid: p.parent().map(|x| x.as_u32()),
                    name,
                    exe_path,
                    cmd,
                    user,
                    status,
                    cpu_percent: norm_cpu,
                    avg_cpu_percent: norm_cpu,
                    peak_cpu_percent: norm_cpu,
                    mem_mb,
                    avg_mem_mb: mem_mb,
                    peak_mem_mb: mem_mb,
                    virtual_mem_mb,
                    disk_read_bps: read_bps,
                    disk_write_bps: write_bps,
                    disk_total_bytes: disk_total,
                    run_time_sec: p.run_time(),
                    cpu_time_sec,
                    threads,
                    priority,
                    category,
                    is_suspended,
                    is_eco,
                    is_self,
                });
            }

            if tick % 20 == 0 {
                let alive: HashSet<u32> = processes.iter().map(|p| p.pid).collect();
                priority_cache.retain(|k, _| alive.contains(k));
            }

            // Disk metrics
            let disk_metrics: Vec<DiskMetric> = disks
                .iter()
                .map(|d| {
                    let total_gb = d.total_space() as f64 / (1024.0 * 1024.0 * 1024.0);
                    let free_gb = d.available_space() as f64 / (1024.0 * 1024.0 * 1024.0);
                    let used_gb = (total_gb - free_gb).max(0.0);
                    let kind = match d.kind() {
                        sysinfo::DiskKind::SSD => "SSD",
                        sysinfo::DiskKind::HDD => "HDD",
                        _ => "Диск",
                    }
                    .to_string();
                    let du = d.usage();
                    let rb = (du.read_bytes as f64 / elapsed_sec) as u64;
                    let wb = (du.written_bytes as f64 / elapsed_sec) as u64;
                    let total_mbps = (rb + wb) as f64 / (1024.0 * 1024.0);
                    let active = ((total_mbps / 250.0) * 100.0).clamp(0.0, 100.0) as f32;
                    DiskMetric {
                        name: d.name().to_string_lossy().to_string(),
                        mount: d.mount_point().to_string_lossy().to_string(),
                        kind,
                        total_gb,
                        used_gb,
                        free_gb,
                        read_bps: rb,
                        write_bps: wb,
                        active_percent: active,
                    }
                })
                .collect();

            // Network metrics
            let mut total_rx_bps: u64 = 0;
            let mut total_tx_bps: u64 = 0;
            let network_metrics: Vec<NetworkMetric> = networks
                .iter()
                .map(|(if_name, data)| {
                    let rx = (data.received() as f64 / elapsed_sec) as u64;
                    let tx = (data.transmitted() as f64 / elapsed_sec) as u64;
                    total_rx_bps = total_rx_bps.saturating_add(rx);
                    total_tx_bps = total_tx_bps.saturating_add(tx);
                    NetworkMetric {
                        name: if_name.to_string_lossy().to_string(),
                        rx_bps: rx,
                        tx_bps: tx,
                        total_rx_bytes: data.total_received(),
                        total_tx_bytes: data.total_transmitted(),
                    }
                })
                .filter(|n| n.total_rx_bytes > 0 || n.total_tx_bytes > 0 || n.rx_bps > 0 || n.tx_bps > 0)
                .collect();

            let cpu_usage = sys.global_cpu_usage().clamp(0.0, 100.0);
            let cpu_per_core: Vec<f32> = sys
                .cpus()
                .iter()
                .map(|c| c.usage().clamp(0.0, 100.0))
                .collect();
            let cpu_freq_mhz = sys.cpus().first().map(|c| c.frequency()).unwrap_or(0);

            let mem_total_gb = sys.total_memory() as f64 / (1024.0 * 1024.0 * 1024.0);
            let mem_used_gb = sys.used_memory() as f64 / (1024.0 * 1024.0 * 1024.0);
            let mem_avail_gb = sys.available_memory() as f64 / (1024.0 * 1024.0 * 1024.0);
            let mem_percent = if mem_total_gb > 0.0 {
                ((mem_used_gb / mem_total_gb) * 100.0).clamp(0.0, 100.0) as f32
            } else {
                0.0
            };
            let swap_total_gb = sys.total_swap() as f64 / (1024.0 * 1024.0 * 1024.0);
            let swap_used_gb = sys.used_swap() as f64 / (1024.0 * 1024.0 * 1024.0);

            let gpu = gpu_cache.read().unwrap().clone();
            let gpu_mem_percent = if gpu.mem_total_mb > 0.0 {
                ((gpu.mem_used_mb / gpu.mem_total_mb) * 100.0).clamp(0.0, 100.0) as f32
            } else {
                0.0
            };

            let (top_cpu_name, top_cpu_val) = app_cpu_totals
                .into_iter()
                .max_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
                .unwrap_or_else(|| ("—".to_string(), 0.0));
            let (top_mem_name, top_mem_mb) = app_mem_totals
                .into_iter()
                .max_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
                .unwrap_or_else(|| ("—".to_string(), 0.0));

            let disk_read_mbps = total_disk_read_bps as f64 / (1024.0 * 1024.0);
            let disk_write_mbps = total_disk_write_bps as f64 / (1024.0 * 1024.0);
            let disk_active = (((disk_read_mbps + disk_write_mbps) / 250.0) * 100.0)
                .clamp(0.0, 100.0) as f32;
            let net_rx_mbps = (total_rx_bps as f64 * 8.0) / 1_000_000.0;
            let net_tx_mbps = (total_tx_bps as f64 * 8.0) / 1_000_000.0;

            let point = HistoryPoint {
                ts: now_ts,
                cpu: cpu_usage,
                mem_percent,
                mem_used_gb,
                disk_read_mbps,
                disk_write_mbps,
                disk_active,
                net_rx_mbps,
                net_tx_mbps,
                gpu: gpu.utilization_percent,
                gpu_mem_percent,
                gpu_temp: gpu.temperature_c,
                top_cpu_name: top_cpu_name.clone(),
                top_cpu_val,
                top_mem_name: top_mem_name.clone(),
                top_mem_mb,
            };

            let (history_60s, history_points_count) = {
                let mut h = state.history.lock().unwrap();
                h.record_sample(point, &processes);
                for proc_item in &mut processes {
                    let (ac, pc, am, pm) = h.get_proc_rolling(proc_item.pid, &proc_item.name);
                    if ac > 0.0 || am > 0.0 {
                        proc_item.avg_cpu_percent = ac;
                        proc_item.peak_cpu_percent = pc;
                        proc_item.avg_mem_mb = am;
                        proc_item.peak_mem_mb = pm;
                    }
                }
                (h.get_history_60s(), h.coarse.len() + h.fine.len())
            };

            // Default sort by CPU desc then memory desc
            processes.sort_by(|a, b| {
                b.cpu_percent
                    .partial_cmp(&a.cpu_percent)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| {
                        b.mem_mb
                            .partial_cmp(&a.mem_mb)
                            .unwrap_or(std::cmp::Ordering::Equal)
                    })
            });

            let summary = SystemSummary {
                ts: now_ts,
                os_name: os_name.clone(),
                host_name: host_name.clone(),
                cpu_brand: cpu_brand.clone(),
                cpu_physical_cores: physical_cores,
                cpu_logical_cores: logical_cores,
                cpu_freq_mhz,
                cpu_usage,
                cpu_per_core,
                mem_total_gb,
                mem_used_gb,
                mem_avail_gb,
                mem_percent,
                swap_total_gb,
                swap_used_gb,
                uptime_sec: System::uptime().unwrap_or(0),
                process_count: processes.len(),
                total_threads,
                disks: disk_metrics,
                total_disk_read_bps,
                total_disk_write_bps,
                networks: network_metrics,
                total_rx_bps,
                total_tx_bps,
                gpu,
                top_cpu_name,
                top_cpu_val,
                top_mem_name,
                top_mem_mb,
                self_cpu,
                self_mem_mb,
                is_admin: state.is_admin,
                history_points_count,
            };

            let snap = LiveSnapshot {
                summary,
                processes,
                history_60s,
            };

            if let Ok(mut w) = state.latest_snapshot.write() {
                *w = Some(snap);
            }

            std::thread::sleep(Duration::from_millis(interval_ms));
        }
    });
}
