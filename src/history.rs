use std::collections::{HashMap, VecDeque};
use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::types::{
    AnalyticsInsight, AnalyticsResponse, AppAggregate, AppAnalyticsItem, AppSettings,
    HistoryPoint, HistoryResponse, ProcessInfo,
};

const MAX_FINE_POINTS: usize = 3600; // 1 hour at 1s
const MAX_COARSE_POINTS: usize = 10080; // 7 days at 60s (1 min buckets)
const MAX_PROC_HISTORY_MIN: usize = 1440; // 24 hours of 1-minute per-app snapshots

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct MinuteProcEntry {
    cpu_sum: f64,
    cpu_peak: f32,
    mem_sum_mb: f64,
    mem_peak_mb: f64,
    disk_bytes: u64,
    samples: u32,
    last_mem_mb: f64,
    last_cpu: f32,
    exe_path: String,
    category: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct MinuteBucket {
    ts_min: u64, // unix ts / 60
    apps: HashMap<String, MinuteProcEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct PersistedHistory {
    coarse: Vec<HistoryPoint>,
    minute_procs: Vec<MinuteBucket>,
    session_apps: HashMap<String, AppAggregate>,
    settings: AppSettings,
}

pub struct HistoryEngine {
    pub fine: VecDeque<HistoryPoint>,         // ~1s resolution, last 60m
    pub coarse: VecDeque<HistoryPoint>,       // 60s resolution, last 7 days
    minute_acc: Vec<HistoryPoint>,            // accumulator for current minute
    pub session_apps: HashMap<String, AppAggregate>,
    pub proc_rolling_60s: HashMap<String, VecDeque<(f32, f64)>>, // per-process avg over last 60 samples
    minute_buckets: VecDeque<MinuteBucket>,
    current_bucket: Option<MinuteBucket>,
    data_dir: PathBuf,
    last_save_ts: u64,
    pub total_samples: u64,
    pub start_ts: u64,
    pub settings: AppSettings,
}

fn app_data_dir() -> PathBuf {
    let base = std::env::var("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir());
    base.join("RustTaskManager")
}

impl HistoryEngine {
    pub fn new(now_ts: u64) -> Self {
        let data_dir = app_data_dir();
        let _ = fs::create_dir_all(&data_dir);
        let mut engine = Self {
            fine: VecDeque::with_capacity(MAX_FINE_POINTS),
            coarse: VecDeque::with_capacity(MAX_COARSE_POINTS),
            minute_acc: Vec::with_capacity(64),
            session_apps: HashMap::new(),
            proc_rolling_60s: HashMap::new(),
            minute_buckets: VecDeque::with_capacity(MAX_PROC_HISTORY_MIN),
            current_bucket: None,
            data_dir,
            last_save_ts: now_ts,
            total_samples: 0,
            start_ts: now_ts,
            settings: AppSettings::default(),
        };
        engine.load();
        engine
    }

    fn history_path(&self) -> PathBuf {
        self.data_dir.join("history.json")
    }

    fn settings_path(&self) -> PathBuf {
        self.data_dir.join("settings.json")
    }

    pub fn load(&mut self) {
        if let Ok(text) = fs::read_to_string(self.settings_path()) {
            if let Ok(s) = serde_json::from_str::<AppSettings>(&text) {
                self.settings = s;
            }
        }
        if let Ok(text) = fs::read_to_string(self.history_path()) {
            if let Ok(data) = serde_json::from_str::<PersistedHistory>(&text) {
                for p in data.coarse {
                    self.coarse.push_back(p);
                }
                while self.coarse.len() > MAX_COARSE_POINTS {
                    self.coarse.pop_front();
                }
                for b in data.minute_procs {
                    self.minute_buckets.push_back(b);
                }
                while self.minute_buckets.len() > MAX_PROC_HISTORY_MIN {
                    self.minute_buckets.pop_front();
                }
                self.prune_old();
            }
        }
    }

    pub fn save_settings(&self) {
        let _ = fs::create_dir_all(&self.data_dir);
        if let Ok(json) = serde_json::to_string_pretty(&self.settings) {
            let _ = fs::write(self.settings_path(), json);
        }
    }

    pub fn save(&mut self, force: bool, now_ts: u64) {
        if !force && now_ts.saturating_sub(self.last_save_ts) < 60 {
            return;
        }
        self.last_save_ts = now_ts;
        let _ = fs::create_dir_all(&self.data_dir);
        let payload = PersistedHistory {
            coarse: self.coarse.iter().cloned().collect(),
            minute_procs: self.minute_buckets.iter().cloned().collect(),
            session_apps: HashMap::new(),
            settings: self.settings.clone(),
        };
        if let Ok(json) = serde_json::to_string(&payload) {
            let tmp = self.data_dir.join("history.json.tmp");
            if fs::write(&tmp, json).is_ok() {
                let _ = fs::rename(&tmp, self.history_path());
            }
        }
    }

    pub fn clear_history(&mut self) {
        self.fine.clear();
        self.coarse.clear();
        self.minute_acc.clear();
        self.minute_buckets.clear();
        self.current_bucket = None;
        self.session_apps.clear();
        self.proc_rolling_60s.clear();
        self.total_samples = 0;
        let _ = fs::remove_file(self.history_path());
    }

    fn prune_old(&mut self) {
        let max_age_sec = self.settings.history_retention_hours.max(24) * 3600;
        if let Some(last) = self.coarse.back() {
            let cutoff = last.ts.saturating_sub(max_age_sec);
            while let Some(front) = self.coarse.front() {
                if front.ts < cutoff {
                    self.coarse.pop_front();
                } else {
                    break;
                }
            }
        }
    }

    pub fn record_sample(&mut self, point: HistoryPoint, procs: &[ProcessInfo]) {
        let now_ts = point.ts;
        self.total_samples += 1;

        // 1. Fine buffer
        self.fine.push_back(point.clone());
        while self.fine.len() > MAX_FINE_POINTS {
            self.fine.pop_front();
        }

        // 2. Coarse 1-minute aggregation
        let ts_min = now_ts / 60;
        let should_flush = self
            .minute_acc
            .first()
            .map(|p| p.ts / 60 != ts_min)
            .unwrap_or(false);
        if should_flush {
            self.flush_minute_acc();
        }
        self.minute_acc.push(point.clone());

        // 3. Per-app grouping (aggregate multi-process apps like chrome.exe)
        let mut grouped: HashMap<String, (f32, f64, u64, f64, usize, String, String)> =
            HashMap::new();
        for p in procs {
            if p.pid == 0 || p.name.eq_ignore_ascii_case("System Idle Process") {
                continue;
            }
            let key = p.name.clone();
            let entry = grouped.entry(key).or_insert_with(|| {
                (0.0, 0.0, 0, 0.0, 0, p.exe_path.clone(), p.category.clone())
            });
            entry.0 += p.cpu_percent;
            entry.1 += p.mem_mb;
            entry.2 += p.disk_read_bps.saturating_add(p.disk_write_bps);
            entry.3 += p.cpu_time_sec;
            entry.4 += 1;
            if entry.5.is_empty() && !p.exe_path.is_empty() {
                entry.5 = p.exe_path.clone();
            }

            // Per-PID rolling average for Processes table
            let pid_key = format!("{}#{}", p.pid, p.name);
            let q = self
                .proc_rolling_60s
                .entry(pid_key)
                .or_insert_with(|| VecDeque::with_capacity(60));
            q.push_back((p.cpu_percent, p.mem_mb));
            if q.len() > 60 {
                q.pop_front();
            }
        }

        // Cleanup stale PIDs occasionally
        if self.total_samples % 30 == 0 {
            let live_keys: std::collections::HashSet<String> =
                procs.iter().map(|p| format!("{}#{}", p.pid, p.name)).collect();
            self.proc_rolling_60s.retain(|k, _| live_keys.contains(k));
        }

        // 4. Update session aggregates & current minute bucket
        if let Some(ref b) = self.current_bucket {
            if b.ts_min != ts_min {
                if let Some(done) = self.current_bucket.take() {
                    self.minute_buckets.push_back(done);
                    while self.minute_buckets.len() > MAX_PROC_HISTORY_MIN {
                        self.minute_buckets.pop_front();
                    }
                }
            }
        }
        let bucket = self.current_bucket.get_or_insert_with(|| MinuteBucket {
            ts_min,
            apps: HashMap::new(),
        });

        for (name, (cpu, mem_mb, disk_bps, cpu_time, count, exe_path, category)) in grouped {
            let agg = self
                .session_apps
                .entry(name.clone())
                .or_insert_with(|| AppAggregate {
                    name: name.clone(),
                    exe_path: exe_path.clone(),
                    sample_count: 0,
                    cpu_sum: 0.0,
                    cpu_peak: 0.0,
                    mem_sum_mb: 0.0,
                    mem_peak_mb: 0.0,
                    disk_bytes_delta: 0,
                    cpu_time_sec: cpu_time,
                    last_seen_ts: now_ts,
                    instance_count_last: count,
                    last_cpu: cpu,
                    last_mem_mb: mem_mb,
                    category: category.clone(),
                });
            agg.sample_count += 1;
            agg.cpu_sum += cpu as f64;
            if cpu > agg.cpu_peak {
                agg.cpu_peak = cpu;
            }
            agg.mem_sum_mb += mem_mb;
            if mem_mb > agg.mem_peak_mb {
                agg.mem_peak_mb = mem_mb;
            }
            agg.disk_bytes_delta = agg.disk_bytes_delta.saturating_add(disk_bps);
            agg.cpu_time_sec = agg.cpu_time_sec.max(cpu_time);
            agg.last_seen_ts = now_ts;
            agg.instance_count_last = count;
            agg.last_cpu = cpu;
            agg.last_mem_mb = mem_mb;
            if agg.exe_path.is_empty() && !exe_path.is_empty() {
                agg.exe_path = exe_path.clone();
            }

            // Record top active apps in minute bucket to keep file size small
            if cpu >= 0.05 || mem_mb >= 20.0 || disk_bps >= 1024 {
                let me = bucket.apps.entry(name).or_insert_with(|| MinuteProcEntry {
                    exe_path: exe_path.clone(),
                    category: category.clone(),
                    ..Default::default()
                });
                me.cpu_sum += cpu as f64;
                if cpu > me.cpu_peak {
                    me.cpu_peak = cpu;
                }
                me.mem_sum_mb += mem_mb;
                if mem_mb > me.mem_peak_mb {
                    me.mem_peak_mb = mem_mb;
                }
                me.disk_bytes = me.disk_bytes.saturating_add(disk_bps);
                me.samples += 1;
                me.last_mem_mb = mem_mb;
                me.last_cpu = cpu;
            }
        }

        self.save(false, now_ts);
    }

    fn flush_minute_acc(&mut self) {
        if self.minute_acc.is_empty() {
            return;
        }
        let n = self.minute_acc.len() as f64;
        let last = self.minute_acc.last().unwrap();
        let ts = last.ts;
        let cpu = (self.minute_acc.iter().map(|p| p.cpu as f64).sum::<f64>() / n) as f32;
        let mem_percent =
            (self.minute_acc.iter().map(|p| p.mem_percent as f64).sum::<f64>() / n) as f32;
        let mem_used_gb = self.minute_acc.iter().map(|p| p.mem_used_gb).sum::<f64>() / n;
        let disk_read_mbps = self.minute_acc.iter().map(|p| p.disk_read_mbps).sum::<f64>() / n;
        let disk_write_mbps = self.minute_acc.iter().map(|p| p.disk_write_mbps).sum::<f64>() / n;
        let disk_active =
            (self.minute_acc.iter().map(|p| p.disk_active as f64).sum::<f64>() / n) as f32;
        let net_rx_mbps = self.minute_acc.iter().map(|p| p.net_rx_mbps).sum::<f64>() / n;
        let net_tx_mbps = self.minute_acc.iter().map(|p| p.net_tx_mbps).sum::<f64>() / n;
        let gpu = (self.minute_acc.iter().map(|p| p.gpu as f64).sum::<f64>() / n) as f32;
        let gpu_mem_percent =
            (self.minute_acc.iter().map(|p| p.gpu_mem_percent as f64).sum::<f64>() / n) as f32;
        let temps: Vec<f32> = self.minute_acc.iter().filter_map(|p| p.gpu_temp).collect();
        let gpu_temp = if temps.is_empty() {
            None
        } else {
            Some(temps.iter().sum::<f32>() / temps.len() as f32)
        };
        let peak_cpu_pt = self
            .minute_acc
            .iter()
            .max_by(|a, b| a.top_cpu_val.partial_cmp(&b.top_cpu_val).unwrap_or(std::cmp::Ordering::Equal))
            .unwrap();
        let peak_mem_pt = self
            .minute_acc
            .iter()
            .max_by(|a, b| a.top_mem_mb.partial_cmp(&b.top_mem_mb).unwrap_or(std::cmp::Ordering::Equal))
            .unwrap();

        self.coarse.push_back(HistoryPoint {
            ts,
            cpu,
            mem_percent,
            mem_used_gb,
            disk_read_mbps,
            disk_write_mbps,
            disk_active,
            net_rx_mbps,
            net_tx_mbps,
            gpu,
            gpu_mem_percent,
            gpu_temp,
            top_cpu_name: peak_cpu_pt.top_cpu_name.clone(),
            top_cpu_val: peak_cpu_pt.top_cpu_val,
            top_mem_name: peak_mem_pt.top_mem_name.clone(),
            top_mem_mb: peak_mem_pt.top_mem_mb,
        });
        while self.coarse.len() > MAX_COARSE_POINTS {
            self.coarse.pop_front();
        }
        self.minute_acc.clear();
        self.prune_old();
    }

    pub fn get_proc_rolling(&self, pid: u32, name: &str) -> (f32, f32, f64, f64) {
        let key = format!("{pid}#{name}");
        if let Some(q) = self.proc_rolling_60s.get(&key) {
            if !q.is_empty() {
                let n = q.len() as f64;
                let mut cpu_sum = 0.0f64;
                let mut cpu_peak = 0.0f32;
                let mut mem_sum = 0.0f64;
                let mut mem_peak = 0.0f64;
                for &(c, m) in q {
                    cpu_sum += c as f64;
                    if c > cpu_peak {
                        cpu_peak = c;
                    }
                    mem_sum += m;
                    if m > mem_peak {
                        mem_peak = m;
                    }
                }
                return ((cpu_sum / n) as f32, cpu_peak, mem_sum / n, mem_peak);
            }
        }
        (0.0, 0.0, 0.0, 0.0)
    }

    pub fn get_history_60s(&self) -> Vec<HistoryPoint> {
        let len = self.fine.len();
        let skip = len.saturating_sub(60);
        self.fine.iter().skip(skip).cloned().collect()
    }

    pub fn query_history(&self, range: &str, now_ts: u64) -> HistoryResponse {
        let (window_sec, use_coarse, bucket_target) = match range {
            "60s" => (60u64, false, 60usize),
            "15m" => (900u64, false, 180usize),
            "1h" => (3600u64, false, 240usize),
            "6h" => (21600u64, true, 360usize),
            "24h" => (86400u64, true, 480usize),
            _ => (3600u64, false, 240usize),
        };
        let cutoff = now_ts.saturating_sub(window_sec);

        let mut raw: Vec<HistoryPoint> = if use_coarse {
            let mut v: Vec<HistoryPoint> = self
                .coarse
                .iter()
                .filter(|p| p.ts >= cutoff)
                .cloned()
                .collect();
            // Append live fine points newer than last coarse point so graph is always live
            let last_coarse_ts = v.last().map(|p| p.ts).unwrap_or(0);
            if let Some(last_fine) = self.fine.back() {
                if last_fine.ts > last_coarse_ts {
                    v.push(last_fine.clone());
                }
            }
            v
        } else {
            self.fine
                .iter()
                .filter(|p| p.ts >= cutoff)
                .cloned()
                .collect()
        };

        // Downsample smoothly if too many points
        if raw.len() > bucket_target && bucket_target > 0 {
            let chunk = (raw.len() as f64 / bucket_target as f64).ceil() as usize;
            let mut down = Vec::with_capacity(bucket_target);
            for slice in raw.chunks(chunk) {
                let n = slice.len() as f64;
                let mid = &slice[slice.len() / 2];
                let peak_cpu_pt = slice
                    .iter()
                    .max_by(|a, b| a.cpu.partial_cmp(&b.cpu).unwrap_or(std::cmp::Ordering::Equal))
                    .unwrap();
                let peak_mem_pt = slice
                    .iter()
                    .max_by(|a, b| {
                        a.mem_percent
                            .partial_cmp(&b.mem_percent)
                            .unwrap_or(std::cmp::Ordering::Equal)
                    })
                    .unwrap();
                let temps: Vec<f32> = slice.iter().filter_map(|p| p.gpu_temp).collect();
                down.push(HistoryPoint {
                    ts: mid.ts,
                    cpu: (slice.iter().map(|p| p.cpu as f64).sum::<f64>() / n) as f32,
                    mem_percent: (slice.iter().map(|p| p.mem_percent as f64).sum::<f64>() / n)
                        as f32,
                    mem_used_gb: slice.iter().map(|p| p.mem_used_gb).sum::<f64>() / n,
                    disk_read_mbps: slice.iter().map(|p| p.disk_read_mbps).sum::<f64>() / n,
                    disk_write_mbps: slice.iter().map(|p| p.disk_write_mbps).sum::<f64>() / n,
                    disk_active: (slice.iter().map(|p| p.disk_active as f64).sum::<f64>() / n)
                        as f32,
                    net_rx_mbps: slice.iter().map(|p| p.net_rx_mbps).sum::<f64>() / n,
                    net_tx_mbps: slice.iter().map(|p| p.net_tx_mbps).sum::<f64>() / n,
                    gpu: (slice.iter().map(|p| p.gpu as f64).sum::<f64>() / n) as f32,
                    gpu_mem_percent: (slice.iter().map(|p| p.gpu_mem_percent as f64).sum::<f64>()
                        / n) as f32,
                    gpu_temp: if temps.is_empty() {
                        None
                    } else {
                        Some(temps.iter().sum::<f32>() / temps.len() as f32)
                    },
                    top_cpu_name: peak_cpu_pt.top_cpu_name.clone(),
                    top_cpu_val: peak_cpu_pt.top_cpu_val,
                    top_mem_name: peak_mem_pt.top_mem_name.clone(),
                    top_mem_mb: peak_mem_pt.top_mem_mb,
                });
            }
            raw = down;
        }

        let mut cpus: Vec<f32> = raw.iter().map(|p| p.cpu).collect();
        cpus.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let n = raw.len().max(1) as f64;
        let avg_cpu = (raw.iter().map(|p| p.cpu as f64).sum::<f64>() / n) as f32;
        let min_cpu = cpus.first().copied().unwrap_or(0.0);
        let max_cpu = cpus.last().copied().unwrap_or(0.0);
        let p95_idx = ((cpus.len() as f64 * 0.95) as usize).min(cpus.len().saturating_sub(1));
        let p95_cpu = cpus.get(p95_idx).copied().unwrap_or(0.0);

        let avg_mem = (raw.iter().map(|p| p.mem_percent as f64).sum::<f64>() / n) as f32;
        let max_mem = raw.iter().map(|p| p.mem_percent).fold(0.0f32, f32::max);
        let avg_gpu = (raw.iter().map(|p| p.gpu as f64).sum::<f64>() / n) as f32;
        let max_gpu = raw.iter().map(|p| p.gpu).fold(0.0f32, f32::max);
        let avg_disk_mbps = raw
            .iter()
            .map(|p| p.disk_read_mbps + p.disk_write_mbps)
            .sum::<f64>()
            / n;
        let avg_net_mbps = raw
            .iter()
            .map(|p| p.net_rx_mbps + p.net_tx_mbps)
            .sum::<f64>()
            / n;

        let (peak_cpu_ts, peak_cpu_proc) = raw
            .iter()
            .max_by(|a, b| a.cpu.partial_cmp(&b.cpu).unwrap_or(std::cmp::Ordering::Equal))
            .map(|p| (p.ts, p.top_cpu_name.clone()))
            .unwrap_or((0, String::new()));
        let (peak_mem_ts, peak_mem_proc) = raw
            .iter()
            .max_by(|a, b| {
                a.mem_percent
                    .partial_cmp(&b.mem_percent)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|p| (p.ts, p.top_mem_name.clone()))
            .unwrap_or((0, String::new()));

        HistoryResponse {
            range: range.to_string(),
            points: raw,
            avg_cpu,
            max_cpu,
            min_cpu,
            p95_cpu,
            avg_mem,
            max_mem,
            avg_gpu,
            max_gpu,
            avg_disk_mbps,
            avg_net_mbps,
            peak_cpu_ts,
            peak_cpu_proc,
            peak_mem_ts,
            peak_mem_proc,
            total_saved_points: self.coarse.len() + self.fine.len(),
        }
    }

    pub fn query_analytics(&self, range: &str, now_ts: u64) -> AnalyticsResponse {
        let mut items: Vec<AppAnalyticsItem> = Vec::new();
        let tracked_seconds: u64;
        let mut total_samples: u64 = 0;

        if range == "session" {
            tracked_seconds = now_ts.saturating_sub(self.start_ts).max(1);
            for agg in self.session_apps.values() {
                if agg.sample_count == 0 {
                    continue;
                }
                total_samples = total_samples.max(agg.sample_count);
                let avg_cpu = (agg.cpu_sum / agg.sample_count as f64) as f32;
                let avg_mem = agg.mem_sum_mb / agg.sample_count as f64;
                let disk_mb = agg.disk_bytes_delta as f64 / (1024.0 * 1024.0);
                let score = (avg_cpu * 1.8)
                    + ((avg_mem as f32) / 256.0).min(25.0)
                    + ((disk_mb as f32) / 50.0).min(15.0);
                items.push(AppAnalyticsItem {
                    name: agg.name.clone(),
                    exe_path: agg.exe_path.clone(),
                    category: agg.category.clone(),
                    avg_cpu,
                    peak_cpu: agg.cpu_peak,
                    current_cpu: agg.last_cpu,
                    avg_mem_mb: avg_mem,
                    peak_mem_mb: agg.mem_peak_mb,
                    current_mem_mb: agg.last_mem_mb,
                    disk_total_mb: disk_mb,
                    cpu_time_sec: agg.cpu_time_sec,
                    samples: agg.sample_count,
                    active_seconds: agg.sample_count,
                    load_score: score,
                    instances: agg.instance_count_last,
                    mem_growth_mb: (agg.last_mem_mb - avg_mem).max(0.0),
                });
            }
        } else {
            let window_min = match range {
                "15m" => 15u64,
                "1h" => 60u64,
                "6h" => 360u64,
                "24h" => 1440u64,
                _ => 60u64,
            };
            let cutoff_min = (now_ts / 60).saturating_sub(window_min);
            let mut merged: HashMap<String, (MinuteProcEntry, f64, f64, u64)> = HashMap::new();
            let mut bucket_count = 0u64;

            let iter_buckets = self
                .minute_buckets
                .iter()
                .chain(self.current_bucket.iter())
                .filter(|b| b.ts_min >= cutoff_min);

            for b in iter_buckets {
                bucket_count += 1;
                for (name, e) in &b.apps {
                    let slot = merged.entry(name.clone()).or_insert_with(|| {
                        (
                            MinuteProcEntry {
                                exe_path: e.exe_path.clone(),
                                category: e.category.clone(),
                                ..Default::default()
                            },
                            e.last_mem_mb, // first mem seen
                            e.last_mem_mb, // latest mem seen
                            0,
                        )
                    });
                    slot.0.cpu_sum += e.cpu_sum;
                    if e.cpu_peak > slot.0.cpu_peak {
                        slot.0.cpu_peak = e.cpu_peak;
                    }
                    slot.0.mem_sum_mb += e.mem_sum_mb;
                    if e.mem_peak_mb > slot.0.mem_peak_mb {
                        slot.0.mem_peak_mb = e.mem_peak_mb;
                    }
                    slot.0.disk_bytes = slot.0.disk_bytes.saturating_add(e.disk_bytes);
                    slot.0.samples += e.samples;
                    slot.0.last_cpu = e.last_cpu;
                    slot.0.last_mem_mb = e.last_mem_mb;
                    slot.2 = e.last_mem_mb;
                    slot.3 += 1;
                }
            }
            tracked_seconds = (bucket_count * 60).max(now_ts.saturating_sub(self.start_ts).min(60)).max(1);

            for (name, (e, first_mem, last_mem, _)) in merged {
                if e.samples == 0 {
                    continue;
                }
                total_samples = total_samples.max(e.samples as u64);
                let live = self.session_apps.get(&name);
                let avg_cpu = (e.cpu_sum / e.samples as f64) as f32;
                let avg_mem = e.mem_sum_mb / e.samples as f64;
                let disk_mb = e.disk_bytes as f64 / (1024.0 * 1024.0);
                let score = (avg_cpu * 1.8)
                    + ((avg_mem as f32) / 256.0).min(25.0)
                    + ((disk_mb as f32) / 50.0).min(15.0);
                items.push(AppAnalyticsItem {
                    name: name.clone(),
                    exe_path: e.exe_path,
                    category: e.category,
                    avg_cpu,
                    peak_cpu: e.cpu_peak,
                    current_cpu: live.map(|l| l.last_cpu).unwrap_or(0.0),
                    avg_mem_mb: avg_mem,
                    peak_mem_mb: e.mem_peak_mb,
                    current_mem_mb: live.map(|l| l.last_mem_mb).unwrap_or(e.last_mem_mb),
                    disk_total_mb: disk_mb,
                    cpu_time_sec: live.map(|l| l.cpu_time_sec).unwrap_or(0.0),
                    samples: e.samples as u64,
                    active_seconds: e.samples as u64,
                    load_score: score,
                    instances: live.map(|l| l.instance_count_last).unwrap_or(0),
                    mem_growth_mb: (last_mem - first_mem).max(0.0),
                });
            }
        }

        items.sort_by(|a, b| {
            b.load_score
                .partial_cmp(&a.load_score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });

        let mut insights = Vec::new();
        if let Some(top_cpu) = items
            .iter()
            .max_by(|a, b| a.avg_cpu.partial_cmp(&b.avg_cpu).unwrap_or(std::cmp::Ordering::Equal))
        {
            insights.push(AnalyticsInsight {
                kind: "cpu".to_string(),
                title: "Лидер по среднему ЦП".to_string(),
                detail: format!(
                    "Пик: {:.1}% • Текущая: {:.1}% • Процессов: {}",
                    top_cpu.peak_cpu, top_cpu.current_cpu, top_cpu.instances
                ),
                value: format!("{:.1}%", top_cpu.avg_cpu),
                app_name: top_cpu.name.clone(),
            });
        }
        if let Some(top_mem) = items.iter().max_by(|a, b| {
            a.avg_mem_mb
                .partial_cmp(&b.avg_mem_mb)
                .unwrap_or(std::cmp::Ordering::Equal)
        }) {
            insights.push(AnalyticsInsight {
                kind: "mem".to_string(),
                title: "Лидер по средней ОЗУ".to_string(),
                detail: format!(
                    "Пик: {:.0} МБ • Текущая: {:.0} МБ",
                    top_mem.peak_mem_mb, top_mem.current_mem_mb
                ),
                value: format!("{:.0} МБ", top_mem.avg_mem_mb),
                app_name: top_mem.name.clone(),
            });
        }
        if let Some(top_disk) = items.iter().max_by(|a, b| {
            a.disk_total_mb
                .partial_cmp(&b.disk_total_mb)
                .unwrap_or(std::cmp::Ordering::Equal)
        }) {
            if top_disk.disk_total_mb > 0.1 {
                insights.push(AnalyticsInsight {
                    kind: "disk".to_string(),
                    title: "Самый активный на диске".to_string(),
                    detail: "Суммарное чтение и запись за выбранный период".to_string(),
                    value: format!("{:.1} МБ", top_disk.disk_total_mb),
                    app_name: top_disk.name.clone(),
                });
            }
        }
        if let Some(leak) = items
            .iter()
            .filter(|i| i.mem_growth_mb >= 64.0 && i.samples >= 15)
            .max_by(|a, b| {
                a.mem_growth_mb
                    .partial_cmp(&b.mem_growth_mb)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
        {
            insights.push(AnalyticsInsight {
                kind: "leak".to_string(),
                title: "Заметный рост памяти".to_string(),
                detail: format!(
                    "ОЗУ выросла на +{:.0} МБ за период — проверьте утечку",
                    leak.mem_growth_mb
                ),
                value: format!("+{:.0} МБ", leak.mem_growth_mb),
                app_name: leak.name.clone(),
            });
        }

        AnalyticsResponse {
            range: range.to_string(),
            items,
            insights,
            tracked_seconds,
            total_samples,
        }
    }
}
