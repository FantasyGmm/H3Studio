//! Windows fallback. Match counters by DXGI LUID and combine processes using the same engine.
use super::{memory, Graphics};
use std::collections::HashMap;
use windows::{
    core::PCWSTR,
    Win32::{
        Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1},
        System::Performance::*,
    },
};

#[derive(Default)]
pub(super) struct CpuTime(Option<(u64, u64)>);
impl CpuTime {
    pub fn sample(&mut self) -> Option<f64> {
        use windows::Win32::{Foundation::FILETIME, System::Threading::GetSystemTimes};
        let time = |v: FILETIME| (u64::from(v.dwHighDateTime) << 32) | u64::from(v.dwLowDateTime);
        let [mut idle, mut kernel, mut user] = [FILETIME::default(); 3];
        unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.ok()?;
        // Kernel time includes idle time.
        let total = time(kernel) + time(user);
        let (old, old_idle) = self.0.replace((total, time(idle)))?;
        let delta = total.checked_sub(old)?;
        let idle = time(idle).checked_sub(old_idle)?;
        super::percent(100. * delta.checked_sub(idle)? as f64 / delta as f64)
    }
}
struct Adapter {
    index: u32,
    device: u32,
    vendor: u32,
    name: String,
    luid: String,
    capacity: u64,
}
pub(crate) fn adapter_vendors() -> Vec<u32> {
    adapters(None).into_iter().map(|a| a.vendor).collect()
}
pub(crate) fn gpu_devices() -> Vec<(u32, u32, String, String)> {
    let mut all = adapters(None);
    all.sort_by_key(|a| a.index);
    all.into_iter()
        .map(|a| {
            (
                a.index,
                a.vendor,
                format!("{:04x}-{:04x}-{}", a.vendor, a.device, a.luid),
                a.name,
            )
        })
        .collect()
}
fn adapters(vendor: Option<u32>) -> Vec<Adapter> {
    unsafe {
        let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else {
            return Vec::new();
        };
        let mut devices = vec![];
        for index in 0..32 {
            let Ok(dev) = factory.EnumAdapters1(index) else {
                break;
            };
            let Ok(desc) = dev.GetDesc1() else { continue };
            if desc.Flags & 2 != 0 || vendor.is_some_and(|id| id != desc.VendorId) {
                continue;
            }
            let id = desc.AdapterLuid;
            devices.push(Adapter {
                index,
                device: desc.DeviceId,
                vendor: desc.VendorId,
                name: String::from_utf16_lossy(&desc.Description)
                    .trim_end_matches('\0')
                    .into(),
                luid: format!("luid_0x{:08x}_0x{:08x}_", id.HighPart as u32, id.LowPart),
                capacity: desc.DedicatedVideoMemory as u64,
            });
        }
        devices.sort_by_key(|v| std::cmp::Reverse(v.capacity));
        devices
    }
}
type Values = Vec<(String, f64)>;

// DXGI can expose several LUIDs for the same board, but only one may
// have WDDM counters. Select a reporting adapter before filtering its engines.
fn reporting<'a>(
    devices: &'a [Adapter],
    vendor: Option<u32>,
    gpu: &Values,
    vram: &Values,
) -> Option<&'a Adapter> {
    let mut matches = devices.iter().filter(|device| {
        vram.iter()
            .chain(gpu)
            .any(|(s, _)| s.contains(&device.luid))
    });
    let selected = matches.next()?;
    // Never combine vendor metrics with a different GPU's media engine.
    if vendor.is_some() && matches.next().is_some() {
        return None;
    }
    Some(selected)
}

fn add(query: PDH_HQUERY, name: &str) -> Option<PDH_HCOUNTER> {
    let text: Vec<u16> = name.encode_utf16().chain([0]).collect();
    let mut handle = PDH_HCOUNTER::default();
    unsafe {
        (PdhAddEnglishCounterW(query, PCWSTR(text.as_ptr()), 0, &mut handle) == 0).then_some(handle)
    }
}
fn valid(v: PDH_FMT_COUNTERVALUE) -> Option<f64> {
    if v.CStatus > 1 {
        return None;
    }
    let x = unsafe { v.Anonymous.doubleValue };
    (x.is_finite() && x >= 0.).then_some(x)
}
fn scalar(counter: Option<PDH_HCOUNTER>) -> Option<f64> {
    let mut v = PDH_FMT_COUNTERVALUE::default();
    if unsafe { PdhGetFormattedCounterValue(counter?, PDH_FMT_DOUBLE, None, &mut v) } != 0 {
        return None;
    }
    valid(v)
}
fn values(counter: Option<PDH_HCOUNTER>) -> Values {
    let Some(h) = counter else { return vec![] };
    let (mut bytes, mut count) = (0, 0);
    unsafe {
        if PdhGetFormattedCounterArrayW(h, PDH_FMT_DOUBLE, &mut bytes, &mut count, None)
            != PDH_MORE_DATA
            || bytes == 0
            || bytes > 16 * 1024 * 1024
        {
            return vec![];
        }
        // The array and its trailing UTF-16 strings must outlive copying the names.
        let mut buffer = vec![0u64; (bytes as usize).div_ceil(8)];
        let ptr = buffer.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>();
        if PdhGetFormattedCounterArrayW(h, PDH_FMT_DOUBLE, &mut bytes, &mut count, Some(ptr)) != 0
            || count as usize > buffer.len() * 8 / size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>()
        {
            return vec![];
        }
        std::slice::from_raw_parts(ptr, count as usize)
            .iter()
            .filter_map(|item| {
                let v = valid(item.FmtValue)?;
                if item.szName.is_null() {
                    return None;
                }
                let key = item.szName.to_string().ok()?.to_ascii_lowercase();
                Some((key, v))
            })
            .collect()
    }
}
fn engines(data: impl IntoIterator<Item = (String, f64)>) -> [Option<f64>; 3] {
    let mut totals = HashMap::new();
    for (name, value) in data {
        if let Some((_, engine)) = name.split_once("_phys_") {
            *totals.entry(engine.to_string()).or_insert(0.) += value;
        }
    }
    let peak = |key: &str| {
        totals
            .iter()
            .filter(|(k, _)| k.contains(key))
            .map(|(_, v)| v.min(100.))
            .reduce(f64::max)
    };
    [
        peak("_engtype_"),
        peak("_engtype_videoencode"),
        peak("_engtype_videodecode"),
    ]
}

pub(super) struct Query {
    query: PDH_HQUERY,
    read: Option<PDH_HCOUNTER>,
    write: Option<PDH_HCOUNTER>,
    engine: Option<PDH_HCOUNTER>,
    vram: Option<PDH_HCOUNTER>,
    adapters: Vec<Adapter>,
    vendor: Option<u32>,
    attempted: bool,
}
impl Drop for Query {
    fn drop(&mut self) {
        unsafe {
            PdhCloseQuery(self.query);
        }
    }
}
impl Query {
    pub fn new(vendor: Option<u32>) -> Option<Self> {
        let mut query = PDH_HQUERY::default();
        if unsafe { PdhOpenQueryW(PCWSTR::null(), 0, &mut query) } != 0 {
            return None;
        }
        Some(Self {
            query,
            read: add(query, r"\PhysicalDisk(_Total)\Disk Read Bytes/sec"),
            write: add(query, r"\PhysicalDisk(_Total)\Disk Write Bytes/sec"),
            engine: None,
            vram: None,
            adapters: Vec::new(),
            vendor,
            attempted: false,
        })
    }
    pub fn sample(&mut self, g: &mut Graphics) -> Option<[f64; 2]> {
        let media = g.encode.is_none() || g.decode.is_none() || g.busy.is_none();
        if !self.attempted && (media || g.memory.is_none()) {
            self.attempted = true;
            self.adapters = adapters(self.vendor);
            if !self.adapters.is_empty() {
                if media {
                    self.engine = add(self.query, r"\GPU Engine(*)\Utilization Percentage")
                }
                if g.memory.is_none() {
                    self.vram = add(self.query, r"\GPU Adapter Memory(*)\Dedicated Usage")
                }
            }
        }
        if unsafe { PdhCollectQueryData(self.query) } != 0 {
            return None;
        }
        let gpu = values(self.engine);
        let usage = values(self.vram);
        if let Some(a) = reporting(&self.adapters, self.vendor, &gpu, &usage) {
            let [busy, encode, decode] =
                engines(gpu.into_iter().filter(|(name, _)| name.contains(&a.luid)));
            let used = usage
                .into_iter()
                .filter(|(name, _)| name.contains(&a.luid))
                .map(|(_, v)| v as u64)
                .max();
            let vram = used.and_then(|v| memory(v, a.capacity));
            if (g.busy.is_none() && busy.is_some())
                || (g.encode.is_none() && encode.is_some())
                || (g.decode.is_none() && decode.is_some())
                || (g.memory.is_none() && vram.is_some())
            {
                if g.name.is_empty() {
                    g.name = a.name.clone()
                }
                g.source = match g.source {
                    "NVML" => "NVML + PDH",
                    "ADLX" => "ADLX + PDH",
                    "Sysman" => "Sysman + PDH",
                    _ => "Windows PDH",
                };
            }
            g.busy = g.busy.or(busy);
            g.encode = g.encode.or(encode);
            g.decode = g.decode.or(decode);
            g.memory = g.memory.or(vram);
        }
        Some([scalar(self.read)?, scalar(self.write)?])
    }
}
#[cfg(test)]
mod tests {
    #[test]
    fn only_use_adapters_that_have_matching_counters() {
        let devices = ["luid_1_", "luid_2_"].map(|id| super::Adapter {
            name: "GPU".into(),
            index: 0,
            device: 0,
            vendor: 0x10de,
            luid: id.into(),
            capacity: 32,
        });
        let data = vec![("luid_2_phys_0".into(), 500.)];
        let none = Vec::new();
        assert_eq!(
            super::reporting(&devices, None, &none, &data).unwrap().luid,
            "luid_2_"
        );
        let other = vec![("pid_0_luid_1_phys_0".into(), 42.)];
        assert!(super::reporting(&devices, Some(0x10de), &other, &data).is_none());
        assert!(super::reporting(&devices, None, &none, &none).is_none());
    }
    #[test]
    fn busiest_engine_is_not_a_sum_of_unrelated_engines() {
        let data = [
            ("pid_1_phys_0_eng_0_engtype_3d", 35.),
            ("pid_2_phys_0_eng_0_engtype_3d", 31.),
            ("pid_2_phys_0_eng_1_engtype_videoencode", 15.),
        ];
        assert_eq!(
            super::engines(data.into_iter().map(|(k, v)| (k.into(), v))),
            [Some(66.), Some(15.), None]
        );
    }
}
