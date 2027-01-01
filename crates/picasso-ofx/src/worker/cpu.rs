//! Native ABI and C variadic suites, used only inside disposable OpenFX workers.
use crate::cpu::{
    AuxiliaryInput, EffectContext, EffectDescription, FrameRequest, Parameter, PixelDepth,
    RenderedFrame,
};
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
    fn picasso_ofx_host_temporal(
        host: *mut c_void,
        first: f64,
        last: f64,
        prev: *const u8,
        next: *const u8,
    );
    fn picasso_ofx_host_auxiliary(host: *mut c_void, name: *const c_char, pixels: *const u8);
    fn picasso_ofx_host_api(host: *mut c_void) -> *const super::Host;
    fn picasso_ofx_host_destroy(host: *mut c_void);
    fn picasso_ofx_host_run(
        host: *mut c_void,
        plugin: *mut super::Descriptor,
        bundle: *const c_char,
        values: *const Override,
        count: c_int,
        requested_context: c_int,
        requested_depth: c_int,
        metadata: *mut c_char,
        capacity: usize,
        error: *mut c_char,
        error_capacity: usize,
    ) -> c_int;
}
pub(super) struct NativeHost(*mut c_void);
impl NativeHost {
    /// A valid descriptor host for inventory. Some real plugins call the Property suite
    /// during the optional global OfxSetHost, before answering the inventory's count query.
    /// Reuse the same suites as rendering without allocating any image buffers.
    pub(super) fn for_inventory() -> Result<Self, String> {
        let host = unsafe {
            picasso_ofx_host_create(1, 1, 0.0, 24.0, std::ptr::null(), std::ptr::null_mut())
        };
        if host.is_null() {
            return Err("Could not allocate native OFX inventory host".into());
        }
        Ok(Self(host))
    }

    pub(super) fn api(&self) -> *const super::Host {
        unsafe { picasso_ofx_host_api(self.0) }
    }
}
impl Drop for NativeHost {
    fn drop(&mut self) {
        unsafe { picasso_ofx_host_destroy(self.0) };
    }
}
#[derive(serde::Deserialize)]
struct Metadata {
    context: EffectContext,
    pixel_depth: PixelDepth,
    temporal_access: bool,
    auxiliary_input: Option<AuxiliaryInput>,
    label: String,
    parameters: Vec<Parameter>,
}

pub(crate) fn run(
    binary: &Path,
    request: &FrameRequest,
    input: Option<&[u8]>,
    previous: Option<&[u8]>,
    next: Option<&[u8]>,
    auxiliary: Option<&[u8]>,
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
        if let Some([first, last]) = request.source_range {
            picasso_ofx_host_temporal(
                host.0,
                first,
                last,
                previous.map_or(std::ptr::null(), |p| p.as_ptr()),
                next.map_or(std::ptr::null(), |p| p.as_ptr()),
            );
        }
        let auxiliary_name = request
            .auxiliary_name
            .as_ref()
            .map(|name| CString::new(name.as_bytes()))
            .transpose()
            .map_err(|e| e.to_string())?;
        if let (Some(name), Some(pixels)) = (&auxiliary_name, auxiliary) {
            picasso_ofx_host_auxiliary(host.0, name.as_ptr(), pixels.as_ptr());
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
        let mut metadata = vec![0u8; 256 * 1024];
        let mut error = vec![0u8; 1024];
        let status = picasso_ofx_host_run(
            host.0,
            descriptor,
            bundle.as_ptr(),
            values.as_ptr(),
            values.len() as c_int,
            request.context.map_or(0, EffectContext::native_code),
            request.pixel_depth.map_or(0, PixelDepth::native_code),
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
                context: metadata.context,
                pixel_depth: metadata.pixel_depth,
                temporal_access: metadata.temporal_access,
                auxiliary_input: metadata.auxiliary_input,
                label: metadata.label,
                parameters: metadata.parameters,
            },
            rgba,
        })
    }
}
