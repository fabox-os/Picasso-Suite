//! This ABI boundary must only run in a disposable worker process.
pub(crate) mod cpu;
use crate::Plugin;
use std::{
    ffi::{c_char, c_int, c_void},
    path::Path,
};

#[repr(C)]
struct Host {
    properties: *mut c_void,
    fetch_suite: unsafe extern "C" fn(*mut c_void, *const c_char, c_int) -> *const c_void,
}
#[repr(C)]
struct Descriptor {
    api: *const c_char,
    api_version: c_int,
    identifier: *const c_char,
    major: u32,
    minor: u32,
    set_host: Option<unsafe extern "C" fn(*mut Host)>,
    entry: Option<
        unsafe extern "C" fn(*const c_char, *const c_void, *mut c_void, *mut c_void) -> c_int,
    >,
}
unsafe extern "C" fn no_suites(_: *mut c_void, _: *const c_char, _: c_int) -> *const c_void {
    std::ptr::null()
}
unsafe fn text(pointer: *const c_char) -> Result<String, String> {
    if pointer.is_null() {
        return Err("Plugin returned a null string".into());
    }
    // OFX supplies native pointers, so even a bounded read cannot prove memory is
    // readable. Invalid pointers can crash this disposable worker. Read at most
    // 4097 bytes rather than scanning an unbounded C string before checking length.
    let mut bytes = Vec::new();
    for index in 0..=4096 {
        let byte = unsafe { pointer.add(index).read() } as u8;
        if byte == 0 {
            return String::from_utf8(bytes).map_err(|error| error.to_string());
        }
        if index == 4096 {
            return Err("Plugin string exceeds limit".into());
        }
        bytes.push(byte);
    }
    Err("Plugin string exceeds limit".into())
}

pub(crate) fn inventory(path: &Path) -> Result<Vec<Plugin>, String> {
    // Loading a native library may execute arbitrary initializers. Never call in the GUI.
    unsafe {
        let library = libloading::Library::new(path).map_err(|e| e.to_string())?;
        let host = Host {
            properties: std::ptr::null_mut(),
            fetch_suite: no_suites,
        };
        // OFX requires the optional global host setter before other OFX exports.
        if let Ok(set_host) =
            library.get::<unsafe extern "C" fn(*const Host) -> c_int>(b"OfxSetHost\0")
        {
            let status = set_host(&host);
            if status != 0 && status != 14 {
                return Err(format!("OfxSetHost returned status {status}"));
            }
        }
        let count = library
            .get::<unsafe extern "C" fn() -> c_int>(b"OfxGetNumberOfPlugins\0")
            .map_err(|e| e.to_string())?;
        let get = library
            .get::<unsafe extern "C" fn(c_int) -> *const Descriptor>(b"OfxGetPlugin\0")
            .map_err(|e| e.to_string())?;
        let count = count();
        if !(0..=1024).contains(&count) {
            return Err(format!("Invalid plugin count {count}"));
        }
        let mut plugins = Vec::new();
        for index in 0..count {
            let descriptor = get(index);
            if descriptor.is_null() {
                return Err(format!("Null descriptor at index {index}"));
            }
            let descriptor = &*descriptor;
            let api = text(descriptor.api)?;
            if api != "OfxImageEffectPluginAPI" || descriptor.api_version != 1 {
                return Err(format!(
                    "Unsupported plugin API {api} version {}",
                    descriptor.api_version
                ));
            }
            if descriptor.set_host.is_none() || descriptor.entry.is_none() {
                return Err(format!("Missing required entry point at index {index}"));
            }
            plugins.push(Plugin {
                identifier: text(descriptor.identifier)?,
                api,
                api_version: descriptor.api_version,
                version_major: descriptor.major,
                version_minor: descriptor.minor,
            });
        }
        // The global setter may retain this pointer until library unload.
        drop(library);
        Ok(plugins)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounds_plugin_strings() -> Result<(), Box<dyn std::error::Error>> {
        let allowed = std::ffi::CString::new(vec![b'a'; 4096])?;
        let excessive = std::ffi::CString::new(vec![b'a'; 4097])?;
        assert_eq!(unsafe { text(allowed.as_ptr()) }?.len(), 4096);
        assert!(unsafe { text(excessive.as_ptr()) }.is_err());
        Ok(())
    }
    #[test]
    fn rejects_null_and_invalid_utf8_strings() -> Result<(), Box<dyn std::error::Error>> {
        let invalid = std::ffi::CString::new(vec![0xff])?;
        assert!(unsafe { text(std::ptr::null()) }.is_err());
        assert!(unsafe { text(invalid.as_ptr()) }.is_err());
        Ok(())
    }
}
