//! OpenFX discovery, binary inventory and isolated single-frame CPU Filter hosting.
pub mod cpu;
mod discovery;
mod process;
#[cfg(not(target_arch = "wasm32"))]
#[allow(unsafe_code)] // The OpenFX C ABI is used only inside the disposable worker process.
mod worker;

pub use discovery::{discover, standard_roots, Discovery};
pub use process::{inspect, worker_entry};

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct Plugin {
    pub identifier: String,
    pub api: String,
    pub api_version: i32,
    pub version_major: u32,
    pub version_minor: u32,
}

#[cfg(feature = "editor")]
pub mod editor;
