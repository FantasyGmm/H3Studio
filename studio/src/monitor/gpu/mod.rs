//! Driver APIs are optional. All handles are created, queried and destroyed on the sampler thread.
use super::{memory, Graphics};
use libloading::Library;
use std::{ffi::c_void, ptr::null_mut};

type Handle = *mut c_void;
type Status = i32;

#[cfg(windows)]
mod adlx;
mod intel;
mod nvml;
#[cfg(target_os = "linux")]
mod smi;

fn library(names: &[&str]) -> Option<Library> {
    names.iter().find_map(|name| unsafe {
        #[cfg(windows)]
        {
            use libloading::os::windows::{Library as WinLib, LOAD_LIBRARY_SEARCH_SYSTEM32};
            WinLib::load_with_flags(name, LOAD_LIBRARY_SEARCH_SYSTEM32)
                .ok()
                .map(Into::into)
        }
        #[cfg(target_os = "linux")]
        {
            Library::new(*name).ok()
        }
    })
}
struct Session {
    lib: Library,
    close: unsafe extern "C" fn() -> Status,
}
impl Drop for Session {
    fn drop(&mut self) {
        unsafe {
            (self.close)();
        }
    }
}
trait Reader {
    fn read(&mut self) -> Graphics;
}
pub(super) struct Device {
    #[cfg(windows)]
    vendor: Option<u32>,
    reader: Option<Box<dyn Reader>>,
}
impl Device {
    pub fn open() -> Self {
        fn attach(vendor: u32, reader: impl Reader + 'static) -> Device {
            #[cfg(not(windows))]
            let _ = vendor;
            Device {
                #[cfg(windows)]
                vendor: Some(vendor),
                reader: Some(Box::new(reader)),
            }
        }
        if let Some(dev) = nvml::Nvidia::open() {
            return attach(0x10de, dev);
        }
        #[cfg(windows)]
        if let Some(dev) = adlx::Amd::open() {
            return attach(0x1002, dev);
        }
        #[cfg(target_os = "linux")]
        if let Some(dev) = smi::Amd::open() {
            return attach(0x1002, dev);
        }
        if let Some(dev) = intel::Intel::open() {
            return attach(0x8086, dev);
        }
        Self {
            #[cfg(windows)]
            vendor: None,
            reader: None,
        }
    }
    #[cfg(windows)]
    pub fn vendor(&self) -> Option<u32> {
        self.vendor
    }
    pub fn read(&mut self) -> Graphics {
        self.reader
            .as_mut()
            .map(|reader| reader.read())
            .unwrap_or_default()
    }
}
