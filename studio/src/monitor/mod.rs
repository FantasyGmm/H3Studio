//! One sampler per app. No per-process scans, child processes or access to the generation queue.
#[cfg(target_os = "macos")]
mod apple;
#[cfg(any(windows, target_os = "linux"))]
mod gpu;
#[cfg(windows)]
mod pdh;
#[cfg(windows)]
pub(crate) use pdh::{adapter_vendors, gpu_devices};

use serde::Serialize;
use std::{
    collections::HashMap,
    sync::{
        mpsc::{self, RecvTimeoutError, Sender},
        Mutex,
    },
    time::{Duration, Instant},
};
use sysinfo::{Networks, System};
use tauri::{AppHandle, Emitter};

#[derive(Default)]
pub struct Control(Mutex<Option<Sender<u64>>>);

#[tauri::command]
pub fn set_monitor(
    app: AppHandle,
    state: tauri::State<'_, Control>,
    interval: u64,
) -> Result<(), String> {
    if !matches!(interval, 0 | 1000 | 2000 | 5000 | 10000) {
        return Err("不支持的监控刷新间隔".into());
    }
    let mut sender = state.0.lock().map_err(|_| "监控不可用")?;
    if let Some(tx) = &*sender {
        if tx.send(interval).is_ok() {
            return Ok(());
        }
    }
    if interval == 0 {
        return Ok(());
    }
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("hardware-monitor".into())
        .spawn(move || {
            let mut delay = interval;
            loop {
                if delay == 0 {
                    let Ok(next) = rx.recv() else { break };
                    delay = next;
                    continue;
                }
                let mut sampler = Sampler::new();
                'sampling: loop {
                    let start = Instant::now();
                    let frame = sampler.sample();
                    if app.emit_to("main", "hardware-sample", frame).is_err() {
                        return;
                    }
                    loop {
                        let wait = Duration::from_millis(delay)
                            .saturating_sub(start.elapsed())
                            .max(Duration::from_millis(100));
                        match rx.recv_timeout(wait) {
                            Ok(0) => {
                                delay = 0;
                                break 'sampling;
                            }
                            Ok(next) => delay = next,
                            Err(RecvTimeoutError::Disconnected) => return,
                            Err(RecvTimeoutError::Timeout) => break,
                        }
                    }
                }
                // Drop libraries and counters while disabled.
            }
        })
        .map_err(|e| e.to_string())?;
    *sender = Some(tx);
    Ok(())
}

#[derive(Clone, Default, Serialize, Debug)]
struct Graphics {
    name: String,
    source: &'static str,
    busy: Option<f64>,
    memory: Option<[u64; 2]>,
    temp: Option<f64>,
    watts: Option<f64>,
    mhz: Option<f64>,
    encode: Option<f64>,
    decode: Option<f64>,
}
fn memory(used: u64, total: u64) -> Option<[u64; 2]> {
    (total > 0 && used <= total).then_some([used, total])
}
fn percent(x: f64) -> Option<f64> {
    (0.0..=100.0).contains(&x).then_some(x)
}
impl Graphics {
    fn validate(&mut self) {
        self.busy = self.busy.and_then(percent);
        self.encode = self.encode.and_then(percent);
        self.decode = self.decode.and_then(percent);
        self.temp = self.temp.filter(|x| *x > 0. && *x < 150.);
        self.watts = self.watts.filter(|x| *x > 0. && *x < 5000.);
        self.mhz = self.mhz.filter(|x| *x > 0. && *x < 20000.);
    }
}

#[derive(Clone, Serialize)]
struct Frame {
    processor: String,
    cpu: Option<f64>,
    mhz: Option<u64>,
    ram: Option<[u64; 2]>,
    unified: bool,
    gpu: Graphics,
    disk: Option<[f64; 2]>,
    network: Option<[f64; 2]>,
}

// Byte counters are cumulative. Pair by interface so hot-plug and resets cannot create spikes.
#[derive(Default)]
struct Rates {
    last: Option<Instant>,
    totals: HashMap<String, [u64; 2]>,
}
impl Rates {
    fn update(&mut self, now: Instant, totals: HashMap<String, [u64; 2]>) -> Option<[f64; 2]> {
        let old = std::mem::replace(&mut self.totals, totals);
        let dt = now.duration_since(self.last.replace(now)?).as_secs_f64();
        if dt < 0.05 {
            return None;
        }
        let mut rate = None;
        for (key, [a, b]) in &self.totals {
            let Some([x, y]) = old.get(key) else { continue };
            if a < x || b < y {
                continue;
            }
            let v = rate.get_or_insert([0.0; 2]);
            v[0] += (a - x) as f64 / dt;
            v[1] += (b - y) as f64 / dt;
        }
        rate
    }
}

struct Sampler {
    system: System,
    networks: Networks,
    traffic: Rates,
    #[cfg(not(windows))]
    disks: sysinfo::Disks,
    #[cfg(not(windows))]
    io: Rates,
    #[cfg(any(windows, target_os = "linux"))]
    gpu: gpu::Device,
    #[cfg(windows)]
    counters: Option<pdh::Query>,
    #[cfg(windows)]
    times: pdh::CpuTime,
}
impl Sampler {
    fn new() -> Self {
        #[cfg(any(windows, target_os = "linux"))]
        let gpu = gpu::Device::open();
        Self {
            system: System::new(),
            networks: Networks::new(),
            traffic: Rates::default(),
            #[cfg(not(windows))]
            disks: sysinfo::Disks::new_with_refreshed_list_specifics(
                sysinfo::DiskRefreshKind::nothing().with_io_usage(),
            ),
            #[cfg(not(windows))]
            io: Rates::default(),
            #[cfg(windows)]
            counters: pdh::Query::new(gpu.vendor()),
            #[cfg(windows)]
            times: pdh::CpuTime::default(),
            #[cfg(any(windows, target_os = "linux"))]
            gpu,
        }
    }
    #[cfg(not(windows))]
    fn disk(&mut self, now: Instant) -> Option<[f64; 2]> {
        let mut totals = HashMap::new();
        for d in self.disks.list_mut() {
            if !d.refresh_specifics(sysinfo::DiskRefreshKind::nothing().with_io_usage()) {
                continue;
            }
            let counters = d.usage();
            let v = [counters.total_read_bytes, counters.total_written_bytes];
            if v != [0, 0] {
                totals.insert(d.name().to_string_lossy().into_owned(), v);
            }
        }
        self.io.update(now, totals)
    }
    fn sample(&mut self) -> Frame {
        let warm = self.traffic.last.is_some();
        self.system
            .refresh_memory_specifics(sysinfo::MemoryRefreshKind::nothing().with_ram());
        self.system.refresh_cpu_all();
        let cpus = self.system.cpus();
        let processor = cpus
            .first()
            .map(|c| c.brand().trim().to_owned())
            .unwrap_or_default();
        let mhz = cpus.iter().map(|c| c.frequency()).filter(|v| *v != 0).max();
        let cpu = if warm && !cpus.is_empty() {
            percent(self.system.global_cpu_usage() as f64)
        } else {
            None
        };
        // GetSystemTimes covers one processor group and also works without PDH privileges.
        #[cfg(windows)]
        let cpu = if cpus.len() <= 64 {
            self.times.sample()
        } else {
            cpu
        };
        let ram = memory(self.system.used_memory(), self.system.total_memory());
        self.networks.refresh(true);
        let now = Instant::now();
        let network = self.traffic.update(
            now,
            self.networks
                .iter()
                .filter(|(k, _)| !matches!(k.as_str(), "lo" | "lo0") && !k.starts_with("Loopback"))
                .map(|(k, v)| (k.clone(), [v.total_received(), v.total_transmitted()]))
                .collect(),
        );
        #[cfg(any(windows, target_os = "linux"))]
        let mut gpu = self.gpu.read();
        #[cfg(target_os = "macos")]
        let mut gpu = apple::read();
        #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
        let mut gpu = Graphics::default();
        #[cfg(windows)]
        let disk = self.counters.as_mut().and_then(|q| q.sample(&mut gpu));
        #[cfg(not(windows))]
        let disk = self.disk(now);
        gpu.validate();
        Frame {
            processor,
            cpu,
            mhz,
            ram,
            unified: cfg!(all(target_os = "macos", target_arch = "aarch64")),
            gpu,
            disk,
            network,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn counter_deltas_ignore_new_devices_and_resets() {
        let mut rates = Rates::default();
        let start = Instant::now();
        let totals = |x| HashMap::from([("device".into(), [x, 2 * x])]);
        assert!(rates.update(start, totals(100)).is_none());
        let mut devices = totals(300);
        devices.insert("new".into(), [99999, 50000]);
        assert_eq!(
            rates.update(start + Duration::from_secs(2), devices),
            Some([100., 200.])
        );
        assert!(rates
            .update(start + Duration::from_secs(3), totals(1))
            .is_none());
    }
    #[test]
    fn absent_and_invalid_sensors_are_not_zeroes() {
        let mut g = Graphics {
            busy: Some(0.),
            decode: Some(101.),
            temp: Some(f64::NAN),
            mhz: Some(-1.),
            watts: Some(u32::MAX as f64),
            ..Default::default()
        };
        g.validate();
        assert_eq!(g.busy, Some(0.));
        assert_eq!([g.decode, g.temp, g.mhz, g.watts], [None; 4]);
        assert!(memory(0, 0).is_none());
        assert!(memory(11, 10).is_none());
    }
    #[test]
    #[ignore = "requires a hardware session"]
    fn hardware_monitor_live() {
        let mut s = Sampler::new();
        let _ = s.sample();
        for _ in 0..3 {
            std::thread::sleep(Duration::from_secs(1));
            let now = Instant::now();
            let f = s.sample();
            println!("{:?} {}", now.elapsed(), serde_json::to_string(&f).unwrap());
            assert!(f.ram.is_some());
        }
    }
}
