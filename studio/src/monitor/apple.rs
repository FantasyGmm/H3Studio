//! Read the accelerator driver's published IOKit statistics without invoking
//! powermetrics, requesting privileges, or assuming a fixed VRAM budget.
use super::Graphics;
use std::{
    ffi::{c_char, c_void},
    ptr::null,
};
type CF = *const c_void;
#[link(name = "IOKit", kind = "framework")]
extern "C" {
    fn IOServiceMatching(name: *const c_char) -> CF;
    fn IOServiceGetMatchingServices(port: u32, matching: CF, iterator: *mut u32) -> i32;
    fn IOIteratorNext(iterator: u32) -> u32;
    fn IORegistryEntryCreateCFProperty(entry: u32, key: CF, allocator: CF, options: u32) -> CF;
    fn IOObjectRelease(object: u32) -> i32;
}
#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFStringCreateWithCString(allocator: CF, text: *const c_char, encoding: u32) -> CF;
    fn CFRelease(value: CF);
    fn CFGetTypeID(value: CF) -> usize;
    fn CFDictionaryGetTypeID() -> usize;
    fn CFDictionaryGetValue(dictionary: CF, key: CF) -> CF;
    fn CFNumberGetTypeID() -> usize;
    fn CFNumberGetValue(number: CF, kind: isize, out: *mut f64) -> u8;
}

struct Owned(CF);
impl Drop for Owned {
    fn drop(&mut self) {
        unsafe { CFRelease(self.0) }
    }
}
struct Object(u32);
impl Drop for Object {
    fn drop(&mut self) {
        unsafe {
            IOObjectRelease(self.0);
        }
    }
}

fn usage() -> Option<f64> {
    unsafe {
        let matching = IOServiceMatching(c"IOAccelerator".as_ptr());
        let mut it = 0;
        if matching.is_null() || IOServiceGetMatchingServices(0, matching, &mut it) != 0 || it == 0
        {
            return None;
        }
        let it = Object(it);
        let key = |s: &std::ffi::CStr| {
            let value = CFStringCreateWithCString(null(), s.as_ptr(), 0x08000100);
            (!value.is_null()).then(|| Owned(value))
        };
        let stats = key(c"PerformanceStatistics")?;
        let load = key(c"Device Utilization %")?;
        loop {
            let h = IOIteratorNext(it.0);
            if h == 0 {
                return None;
            }
            let h = Object(h);
            let props = IORegistryEntryCreateCFProperty(h.0, stats.0, null(), 0);
            if props.is_null() {
                continue;
            }
            let props = Owned(props);
            if CFGetTypeID(props.0) != CFDictionaryGetTypeID() {
                continue;
            }
            let number = CFDictionaryGetValue(props.0, load.0);
            if number.is_null() || CFGetTypeID(number) != CFNumberGetTypeID() {
                continue;
            }
            let mut v = 0.;
            if CFNumberGetValue(number, 6, &mut v) != 0 {
                return super::percent(v);
            }
        }
    }
}
pub(super) fn read() -> Graphics {
    Graphics {
        name: if cfg!(target_arch = "aarch64") {
            "Apple GPU"
        } else {
            "GPU"
        }
        .into(),
        source: "IOKit",
        busy: usage(),
        ..Default::default()
    }
}
