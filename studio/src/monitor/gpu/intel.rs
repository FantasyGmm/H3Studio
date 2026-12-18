//! Level Zero standalone Sysman. Activity and energy are per-domain counters,
//! measured against their own hardware timestamps, never against wall time.
use super::*;

#[derive(Default)]
#[repr(C)]
struct Header {
    stype: u32,
    next: Handle,
}
#[derive(Default)]
#[repr(C)]
struct Properties {
    header: Header,
    kind: u32,
    on_subdevice: u8,
    subdevice_id: u32,
    // For memory properties the first extension field is zes_mem_loc_t.
    location: u32,
    // Space for unused tails of zes_{engine,mem,temp,freq}_properties_t.
    _extra: [u64; 8],
}
#[derive(Default)]
#[repr(C)]
struct Frequency {
    header: Header,
    voltage: f64,
    request: f64,
    tdp: f64,
    efficient: f64,
    actual: f64,
    throttle: u32,
}
#[derive(Default)]
#[repr(C)]
struct Memory {
    header: Header,
    health: u32,
    free: u64,
    size: u64,
}

type Enumerate = unsafe extern "system" fn(Handle, *mut u32, *mut Handle) -> Status;
fn list(lib: &Library, parent: Handle, key: &[u8]) -> Vec<Handle> {
    unsafe {
        let Ok(get) = lib.get::<Enumerate>(key) else {
            return vec![];
        };
        let mut count = 0;
        if get(parent, &mut count, null_mut()) != 0 || !(1..=512).contains(&count) {
            return vec![];
        }
        let mut out = vec![null_mut(); count as usize];
        if get(parent, &mut count, out.as_mut_ptr()) != 0 {
            return vec![];
        }
        out.truncate(count as usize);
        out.retain(|p| !p.is_null());
        out
    }
}
// SAFETY: callers pair a Sysman handle and export with its exact output structure.
unsafe fn get<T>(lib: &Library, key: &[u8], obj: Handle, mut out: T) -> Option<T> {
    let f = lib
        .get::<unsafe extern "system" fn(Handle, *mut T) -> Status>(key)
        .ok()?;
    (f(obj, &mut out) == 0).then_some(out)
}
#[derive(Default)]
struct Counter {
    handle: Handle,
    last: Option<[u64; 2]>,
}
impl Counter {
    fn step(&mut self, lib: &Library, api: &[u8]) -> Option<f64> {
        if self.handle.is_null() {
            return None;
        }
        let current = unsafe { get(lib, api, self.handle, [0u64; 2]) }?;
        let [value, time] = self.last.replace(current)?;
        let dt = current[1].checked_sub(time)?;
        if dt == 0 {
            return None;
        }
        Some(current[0].checked_sub(value)? as f64 / dt as f64)
    }
}

pub(super) struct Intel {
    lib: Library,
    engines: Vec<(u32, Counter)>,
    memory: Vec<Handle>,
    temp: Option<Handle>,
    freq: Option<Handle>,
    power: Counter,
}
impl Intel {
    pub fn open() -> Option<Self> {
        #[cfg(windows)]
        let lib = library(&["ze_loader.dll"])?;
        #[cfg(target_os = "linux")]
        let lib = library(&["libze_loader.so.1"])?;
        unsafe {
            let init = lib
                .get::<unsafe extern "system" fn(u32) -> Status>(b"zesInit")
                .ok()?;
            let drivers = lib
                .get::<unsafe extern "system" fn(*mut u32, *mut Handle) -> Status>(b"zesDriverGet")
                .ok()?;
            if init(0) != 0 {
                return None;
            }
            let mut count = 1;
            let mut driver = null_mut();
            if drivers(&mut count, &mut driver) != 0 || count == 0 || driver.is_null() {
                return None;
            }
            let dev = *list(&lib, driver, b"zesDeviceGet").first()?;
            let domains = |enumerate: &[u8], properties: &[u8], stype: u32| {
                list(&lib, dev, enumerate)
                    .into_iter()
                    .filter_map(|h| {
                        let mut prop = Properties::default();
                        prop.header.stype = stype;
                        get(&lib, properties, h, prop).map(|p| (h, p))
                    })
                    .collect::<Vec<_>>()
            };
            let engines = domains(b"zesDeviceEnumEngineGroups", b"zesEngineGetProperties", 5)
                .into_iter()
                .filter(|(_, p)| matches!(p.kind, 0 | 6 | 7))
                .map(|(handle, p)| (p.kind, Counter { handle, last: None }))
                .collect();
            let memory = domains(
                b"zesDeviceEnumMemoryModules",
                b"zesMemoryGetProperties",
                0xb,
            )
            .into_iter()
            .filter(|(_, p)| p.location == 1)
            .map(|(h, _)| h)
            .collect();
            let temp = domains(
                b"zesDeviceEnumTemperatureSensors",
                b"zesTemperatureGetProperties",
                0x14,
            )
            .into_iter()
            .filter(|(_, p)| p.kind <= 1)
            .max_by_key(|(_, p)| p.kind)
            .map(|(h, _)| h);
            let freq = domains(
                b"zesDeviceEnumFrequencyDomains",
                b"zesFrequencyGetProperties",
                9,
            )
            .into_iter()
            .find(|(_, p)| p.kind == 0)
            .map(|(h, _)| h);
            let power = Counter {
                handle: get(
                    &lib,
                    b"zesDeviceGetCardPowerDomain",
                    dev,
                    null_mut::<c_void>(),
                )
                .unwrap_or_default(),
                last: None,
            };
            Some(Self {
                lib,
                engines,
                memory,
                temp,
                freq,
                power,
            })
        }
    }
    fn vram(&self) -> Option<[u64; 2]> {
        let (mut used, mut total) = (0, 0);
        for &handle in &self.memory {
            let mut state = Memory::default();
            state.header.stype = 0x1e;
            let m = unsafe { get(&self.lib, b"zesMemoryGetState", handle, state) }?;
            used += m.size.checked_sub(m.free)?;
            total += m.size;
        }
        memory(used, total)
    }
}
impl Reader for Intel {
    fn read(&mut self) -> Graphics {
        let mut g = Graphics {
            name: "Intel GPU".into(),
            source: "Sysman",
            memory: self.vram(),
            ..Default::default()
        };
        for (kind, counter) in &mut self.engines {
            let Some(value) = counter.step(&self.lib, b"zesEngineGetActivity") else {
                continue;
            };
            let field = match kind {
                0 => &mut g.busy,
                6 => &mut g.decode,
                7 => &mut g.encode,
                _ => continue,
            };
            *field = Some(field.unwrap_or(0.).max(100. * value));
        }
        g.watts = self.power.step(&self.lib, b"zesPowerGetEnergyCounter");
        unsafe {
            g.temp = self
                .temp
                .and_then(|h| get(&self.lib, b"zesTemperatureGetState", h, 0f64));
            g.mhz = self.freq.and_then(|h| {
                let mut state = Frequency::default();
                state.header.stype = 0x1b;
                get(&self.lib, b"zesFrequencyGetState", h, state).map(|v| v.actual)
            });
        }
        g
    }
}
