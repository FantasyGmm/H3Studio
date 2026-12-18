use super::*;

// nvml.h, nvmlMemory_v2_t. All quantities are bytes, including reserved memory.
#[repr(C)]
#[derive(Default)]
struct MemoryV2 {
    version: u32,
    total: u64,
    reserved: u64,
    free: u64,
    used: u64,
}

pub(super) struct Nvidia {
    session: Session,
    device: Handle,
    name: String,
}
impl Nvidia {
    pub fn open() -> Option<Self> {
        #[cfg(windows)]
        let lib = library(&["nvml.dll"])?;
        #[cfg(target_os = "linux")]
        let lib = library(&["libnvidia-ml.so.1"])?;
        unsafe {
            let init = lib
                .get::<unsafe extern "C" fn() -> Status>(b"nvmlInit_v2")
                .ok()?;
            let close = *lib.get(b"nvmlShutdown").ok()?;
            if init() != 0 {
                return None;
            }
            let session = Session { lib, close };
            let get = session
                .lib
                .get::<unsafe extern "C" fn(u32, *mut Handle) -> Status>(
                    b"nvmlDeviceGetHandleByIndex_v2",
                )
                .ok()?;
            let mut device = null_mut();
            if get(0, &mut device) != 0 || device.is_null() {
                return None;
            }
            let mut buf = [0u8; 128];
            let name = if session
                .lib
                .get::<unsafe extern "C" fn(Handle, *mut u8, u32) -> Status>(b"nvmlDeviceGetName")
                .is_ok_and(|f| f(device, buf.as_mut_ptr(), 128) == 0)
            {
                String::from_utf8_lossy(&buf)
                    .trim_end_matches('\0')
                    .to_string()
            } else {
                "NVIDIA".into()
            };
            Some(Self {
                session,
                device,
                name,
            })
        }
    }

    fn vram(&self) -> Option<[u64; 2]> {
        unsafe {
            let lib = &self.session.lib;
            if let Ok(get) = lib.get::<unsafe extern "C" fn(Handle, *mut MemoryV2) -> Status>(
                b"nvmlDeviceGetMemoryInfo_v2",
            ) {
                let mut info = MemoryV2 {
                    version: (2 << 24) | size_of::<MemoryV2>() as u32,
                    ..Default::default()
                };
                if get(self.device, &mut info) == 0 {
                    return memory(info.used, info.total);
                }
            }
            let get = lib
                .get::<unsafe extern "C" fn(Handle, *mut [u64; 3]) -> Status>(
                    b"nvmlDeviceGetMemoryInfo",
                )
                .ok()?;
            let mut info = [0; 3];
            if get(self.device, &mut info) == 0 {
                memory(info[2], info[0])
            } else {
                None
            }
        }
    }
}
impl Reader for Nvidia {
    fn read(&mut self) -> Graphics {
        let lib = &self.session.lib;
        let d = self.device;
        unsafe {
            let video = |key: &[u8]| {
                let f = lib
                    .get::<unsafe extern "C" fn(Handle, *mut u32, *mut u32) -> Status>(key)
                    .ok()?;
                let (mut value, mut period) = (0, 0);
                (f(d, &mut value, &mut period) == 0).then_some(value as f64)
            };
            let sensor = |key: &[u8]| {
                let f = lib
                    .get::<unsafe extern "C" fn(Handle, u32, *mut u32) -> Status>(key)
                    .ok()?;
                let mut value = 0;
                (f(d, 0, &mut value) == 0).then_some(value as f64)
            };
            let mut usage = [0u32; 2];
            let busy = lib
                .get::<unsafe extern "C" fn(Handle, *mut [u32; 2]) -> Status>(
                    b"nvmlDeviceGetUtilizationRates",
                )
                .ok()
                .and_then(|f| (f(d, &mut usage) == 0).then_some(usage[0] as f64));
            let mut mw = 0;
            let watts = lib
                .get::<unsafe extern "C" fn(Handle, *mut u32) -> Status>(b"nvmlDeviceGetPowerUsage")
                .ok()
                .and_then(|f| (f(d, &mut mw) == 0).then_some(mw as f64 / 1000.0));
            Graphics {
                name: self.name.clone(),
                source: "NVML",
                busy,
                memory: self.vram(),
                watts,
                temp: sensor(b"nvmlDeviceGetTemperature"),
                mhz: sensor(b"nvmlDeviceGetClockInfo"),
                encode: video(b"nvmlDeviceGetEncoderUtilization"),
                decode: video(b"nvmlDeviceGetDecoderUtilization"),
            }
        }
    }
}
