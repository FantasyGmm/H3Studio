//! AMD SMI for Linux. Read-only GPU initialization, no root-only controls.
use super::*;
pub(super) struct Amd {
    session: Session,
    device: Handle,
}
impl Amd {
    pub fn open() -> Option<Self> {
        let lib = library(&[
            "libamd_smi.so",
            "/opt/rocm/lib/libamd_smi.so",
            "libamd_smi.so.1",
        ])?;
        unsafe {
            let init = lib
                .get::<unsafe extern "C" fn(u64) -> Status>(b"amdsmi_init")
                .ok()?;
            let close = *lib.get(b"amdsmi_shut_down").ok()?;
            if init(2) != 0 {
                return None;
            }
            let session = Session { lib, close };
            let sockets = session
                .lib
                .get::<unsafe extern "C" fn(*mut u32, *mut Handle) -> Status>(
                    b"amdsmi_get_socket_handles",
                )
                .ok()?;
            let processors = session
                .lib
                .get::<unsafe extern "C" fn(Handle, *mut u32, *mut Handle) -> Status>(
                    b"amdsmi_get_processor_handles",
                )
                .ok()?;
            let mut count = 0;
            if sockets(&mut count, null_mut()) != 0 || !(1..=128).contains(&count) {
                return None;
            }
            let mut handles = vec![null_mut(); count as usize];
            if sockets(&mut count, handles.as_mut_ptr()) != 0 {
                return None;
            }
            for socket in handles.into_iter().filter(|h| !h.is_null()) {
                let mut n = 0;
                if processors(socket, &mut n, null_mut()) != 0 || !(1..=128).contains(&n) {
                    continue;
                }
                let mut devices = vec![null_mut(); n as usize];
                if processors(socket, &mut n, devices.as_mut_ptr()) == 0 && !devices[0].is_null() {
                    return Some(Self {
                        session,
                        device: devices[0],
                    });
                }
            }
            None
        }
    }
}
#[repr(C)]
struct Power {
    socket: u64,
    current: u32,
    average: u32,
    _tail: [u64; 32],
}
impl Reader for Amd {
    fn read(&mut self) -> Graphics {
        let lib = &self.session.lib;
        let d = self.device;
        let mut g = Graphics {
            source: "AMD SMI",
            name: "AMD GPU".into(),
            ..Default::default()
        };
        unsafe {
            let vram = |key: &[u8]| {
                let get = lib
                    .get::<unsafe extern "C" fn(Handle, u32, *mut u64) -> Status>(key)
                    .ok()?;
                let mut v = 0;
                (get(d, 0, &mut v) == 0 && v != u64::MAX).then_some(v)
            };
            g.memory = vram(b"amdsmi_get_gpu_memory_usage")
                .zip(vram(b"amdsmi_get_gpu_memory_total"))
                .and_then(|(used, total)| memory(used, total));
            if let Ok(f) = lib
                .get::<unsafe extern "C" fn(Handle, *mut u32) -> Status>(b"amdsmi_get_gpu_activity")
            {
                let mut activity = [u32::MAX; 16];
                if f(d, activity.as_mut_ptr()) == 0 {
                    g.busy = Some(activity[0] as f64)
                }
            }
            if let Ok(f) = lib.get::<unsafe extern "C" fn(Handle, u32, u32, *mut i64) -> Status>(
                b"amdsmi_get_temp_metric",
            ) {
                let mut v = 0;
                if f(d, 0, 0, &mut v) == 0 {
                    g.temp = Some(v as f64)
                }
            }
            if let Ok(f) = lib.get::<unsafe extern "C" fn(Handle, u32, *mut u32) -> Status>(
                b"amdsmi_get_clock_info",
            ) {
                let mut clock = [u32::MAX; 16];
                if f(d, 0, clock.as_mut_ptr()) == 0 {
                    g.mhz = Some(clock[0] as f64)
                }
            }
            if let Ok(f) = lib
                .get::<unsafe extern "C" fn(Handle, *mut Power) -> Status>(b"amdsmi_get_power_info")
            {
                let mut p = Power {
                    socket: u64::MAX,
                    current: u32::MAX,
                    average: u32::MAX,
                    _tail: [0; 32],
                };
                if f(d, &mut p) == 0 {
                    g.watts = [p.socket, p.current as u64, p.average as u64]
                        .into_iter()
                        .find(|v| (1..5000).contains(v))
                        .map(|v| v as f64)
                }
            }
        }
        g
    }
}
