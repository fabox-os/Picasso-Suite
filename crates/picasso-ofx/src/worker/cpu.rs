//! Native ABI and C variadic suites. Only used by --ofx-cpu-worker.
use crate::cpu::{EffectDescription, FrameRequest, Parameter, RenderedFrame};
use std::{
    ffi::{c_char, c_int, c_void, CString},
    path::Path,
};

#[repr(C)]
struct Override {
    name: *const c_char,
    value: f64,
}
unsafe extern "C" {
    fn picasso_ofx_host_create(
        width: c_int,
        height: c_int,
        time: f64,
        fps: f64,
        input: *const u8,
        output: *mut u8,
    ) -> *mut c_void;
    fn picasso_ofx_host_api(host: *mut c_void) -> *const super::Host;
    fn picasso_ofx_host_destroy(host: *mut c_void);
    fn picasso_ofx_host_run(
        host: *mut c_void,
        plugin: *mut super::Descriptor,
        bundle: *const c_char,
        values: *const Override,
        count: c_int,
        metadata: *mut c_char,
        capacity: usize,
        error: *mut c_char,
        error_capacity: usize,
    ) -> c_int;
}
struct NativeHost(*mut c_void);
impl Drop for NativeHost {
    fn drop(&mut self) {
        unsafe { picasso_ofx_host_destroy(self.0) };
    }
}
#[derive(serde::Deserialize)]
struct Metadata {
    label: String,
    parameters: Vec<Parameter>,
}

pub(crate) fn run(
    binary: &Path,
    request: &FrameRequest,
    input: Option<&[u8]>,
) -> Result<RenderedFrame, String> {
    let expected = request.byte_len()?;
    let mut rgba = if input.is_some() {
        vec![0; expected]
    } else {
        Vec::new()
    };
    let bundle = binary
        .ancestors()
        .find(|p| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().ends_with(".ofx.bundle"))
        })
        .unwrap_or(binary);
    let bundle = CString::new(
        bundle
            .to_str()
            .ok_or("OpenFX bundle path must be valid UTF-8")?
            .as_bytes(),
    )
    .map_err(|e| e.to_string())?;
    let names: Vec<_> = request
        .parameters
        .keys()
        .map(|name| CString::new(name.as_bytes()).map_err(|e| e.to_string()))
        .collect::<Result<_, _>>()?;
    let values: Vec<_> = names
        .iter()
        .zip(request.parameters.values())
        .map(|(name, value)| Override {
            name: name.as_ptr(),
            value: *value,
        })
        .collect();
    unsafe {
        let host = NativeHost(picasso_ofx_host_create(
            request.width as c_int,
            request.height as c_int,
            request.time,
            request.frame_rate,
            input.map_or(std::ptr::null(), |p| p.as_ptr()),
            if input.is_some() {
                rgba.as_mut_ptr()
            } else {
                std::ptr::null_mut()
            },
        ));
        if host.0.is_null() {
            return Err("Could not allocate native OFX host".into());
        }
        // Drop the library before host storage, including on early errors: global
        // OfxSetHost may retain its pointer until library finalizers have run.
        let library = libloading::Library::new(binary).map_err(|e| e.to_string())?;
        if let Ok(set_host) =
            library.get::<unsafe extern "C" fn(*const super::Host) -> c_int>(b"OfxSetHost\0")
        {
            let status = set_host(picasso_ofx_host_api(host.0));
            if status != 0 && status != 14 {
                return Err(format!("OfxSetHost returned status {status}"));
            }
        }
        let count = library
            .get::<unsafe extern "C" fn() -> c_int>(b"OfxGetNumberOfPlugins\0")
            .map_err(|e| e.to_string())?;
        let get = library
            .get::<unsafe extern "C" fn(c_int) -> *mut super::Descriptor>(b"OfxGetPlugin\0")
            .map_err(|e| e.to_string())?;
        let count = count();
        if !(0..=1024).contains(&count) || request.plugin_index >= count as usize {
            return Err("Invalid plugin count or index".into());
        }
        let descriptor = get(request.plugin_index as c_int);
        if descriptor.is_null() {
            return Err("Null plugin descriptor".into());
        }
        let d = &*descriptor;
        let api = super::text(d.api)?;
        if api != "OfxImageEffectPluginAPI"
            || d.api_version != 1
            || d.set_host.is_none()
            || d.entry.is_none()
        {
            return Err("Unsupported OFX API or missing callbacks".into());
        }
        let plugin = crate::Plugin {
            identifier: super::text(d.identifier)?,
            api,
            api_version: d.api_version,
            version_major: d.major,
            version_minor: d.minor,
        };
        if request
            .expected_identifier
            .as_ref()
            .is_some_and(|id| id != &plugin.identifier)
            || request
                .expected_version
                .is_some_and(|version| version != [plugin.version_major, plugin.version_minor])
        {
            return Err("The installed OpenFX plugin identity or version differs from the saved effect; inspect and add it again".into());
        }
        let mut metadata = vec![0u8; 256 * 1024];
        let mut error = vec![0u8; 1024];
        let status = picasso_ofx_host_run(
            host.0,
            descriptor,
            bundle.as_ptr(),
            values.as_ptr(),
            values.len() as c_int,
            metadata.as_mut_ptr().cast(),
            metadata.len(),
            error.as_mut_ptr().cast(),
            error.len(),
        );
        if status == 0 {
            let end = error.iter().position(|v| *v == 0).unwrap_or(error.len());
            return Err(String::from_utf8_lossy(&error[..end]).into_owned());
        }
        let end = metadata
            .iter()
            .position(|v| *v == 0)
            .ok_or("Unterminated host metadata")?;
        let metadata: Metadata = serde_json::from_slice(&metadata[..end])
            .map_err(|e| format!("Invalid effect metadata: {e}"))?;
        Ok(RenderedFrame {
            effect: EffectDescription {
                plugin,
                label: metadata.label,
                parameters: metadata.parameters,
            },
            rgba,
        })
    }
}
