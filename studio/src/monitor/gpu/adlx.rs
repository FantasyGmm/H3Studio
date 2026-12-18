//! ADLX C ABI (SDK/Include/ISystem.h and IPerformanceMonitoring.h).
//! Only the base, immutable interface layouts are used. Interface methods are
//! stdcall on x86, while the three DLL entry points use the C calling convention.
use super::*;
use std::ffi::{c_char, CStr};

struct Interface(Handle);
impl Drop for Interface {
    fn drop(&mut self) {
        unsafe {
            let release: unsafe extern "system" fn(Handle) -> i32 = slot(self.0, 1);
            release(self.0);
        }
    }
}
// Caller provides the function type and slot of the corresponding ADLX vtable.
unsafe fn slot<T: Copy>(obj: Handle, index: usize) -> T {
    let vtable = *(obj as *const *const Handle);
    std::mem::transmute_copy(&*vtable.add(index))
}
unsafe fn output<T: Default>(obj: Handle, index: usize) -> Option<T> {
    let f: unsafe extern "system" fn(Handle, *mut T) -> Status = slot(obj, index);
    let mut v = T::default();
    (f(obj, &mut v) == 0).then_some(v)
}
unsafe fn gpu_service(monitor: Handle, gpu: Handle, index: usize) -> Option<Interface> {
    let f: unsafe extern "system" fn(Handle, Handle, *mut Handle) -> Status = slot(monitor, index);
    let mut v = null_mut();
    (f(monitor, gpu, &mut v) == 0 && !v.is_null()).then(|| Interface(v))
}
impl Interface {
    fn from(ptr: Handle) -> Option<Self> {
        (!ptr.is_null()).then(|| Self(ptr))
    }
}
pub(super) struct Amd {
    monitor: Interface,
    gpu: Interface,
    supported: [bool; 6],
    name: String,
    total: u64,
    // Drop acquired interfaces before ADLXTerminate and FreeLibrary.
    _session: Session,
}
impl Amd {
    pub fn open() -> Option<Self> {
        let lib = library(&[if cfg!(target_pointer_width = "64") {
            "amdadlx64.dll"
        } else {
            "amdadlx32.dll"
        }])?;
        unsafe {
            let version = lib
                .get::<unsafe extern "C" fn(*mut u64) -> Status>(b"ADLXQueryFullVersion")
                .ok()?;
            let init = lib
                .get::<unsafe extern "C" fn(u64, *mut Handle) -> Status>(b"ADLXInitialize")
                .ok()?;
            let close = *lib.get(b"ADLXTerminate").ok()?;
            let mut system = null_mut();
            let mut v = 0;
            if version(&mut v) != 0 || init(v, &mut system) != 0 || system.is_null() {
                return None;
            }
            let session = Session { lib, close };
            let list = Interface::from(output(system, 1)?)?;
            let at: unsafe extern "system" fn(Handle, u32, *mut Handle) -> Status =
                slot(list.0, 11);
            let mut ptr = null_mut();
            if at(list.0, 0, &mut ptr) != 0 {
                return None;
            }
            let gpu = Interface::from(ptr)?;
            let monitor = Interface::from(output(system, 9)?)?;
            let support = gpu_service(monitor.0, gpu.0, 21)?;
            // GPUUsage, GPUClockSpeed, GPUTemperature, GPUPower, GPUTotalBoardPower, GPUVRAM.
            let supported = [3, 4, 6, 8, 9, 11].map(|i| output::<u8>(support.0, i) == Some(1));
            let name = output::<*const c_char>(gpu.0, 7)
                .filter(|p| !p.is_null())
                .map(|p| CStr::from_ptr(p).to_string_lossy().into_owned())
                .unwrap_or_else(|| "AMD".into());
            let total = output::<u32>(gpu.0, 11).unwrap_or(0) as u64 * 1048576;
            Some(Self {
                monitor,
                gpu,
                supported,
                name,
                total,
                _session: session,
            })
        }
    }
}
impl Reader for Amd {
    fn read(&mut self) -> Graphics {
        let mut g = Graphics {
            name: self.name.clone(),
            source: "ADLX",
            ..Default::default()
        };
        unsafe {
            if let Some(sample) = gpu_service(self.monitor.0, self.gpu.0, 18) {
                let [load, clock, temp, power, board, vram] = self.supported;
                if load {
                    g.busy = output(sample.0, 4)
                }
                if clock {
                    g.mhz = output::<i32>(sample.0, 5).map(f64::from)
                }
                if temp {
                    g.temp = output(sample.0, 7)
                }
                if board {
                    g.watts = output(sample.0, 10)
                }
                if power && g.watts.is_none() {
                    g.watts = output(sample.0, 9)
                }
                if vram {
                    g.memory = output::<i32>(sample.0, 12)
                        .filter(|v| *v >= 0)
                        .and_then(|used| memory(used as u64 * 1048576, self.total));
                }
            }
        }
        g
    }
}
