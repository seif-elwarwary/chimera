use std::sync::Arc;
use chimera_backend_traits::{GpuDevice, ChimeraError};

pub mod duckdb_vtab;
pub mod coordinator;

pub use duckdb_vtab::register_chimera_vtab;
pub use coordinator::QueryCoordinator;

use std::sync::OnceLock;

static GLOBAL_REGISTRY: OnceLock<Registry> = OnceLock::new();

pub struct Registry {
    devices: Vec<Arc<dyn GpuDevice>>,
}

impl Registry {
    pub async fn new() -> Self {
        let mut devices = Vec::new();
        if let Ok(wgpu_dev) = chimera_backend_wgpu::WgpuDevice::new().await {
            devices.push(Arc::new(wgpu_dev) as Arc<dyn GpuDevice>);
        }
        Registry { devices }
    }

    pub fn get_global() -> &'static Self {
        GLOBAL_REGISTRY.get_or_init(|| {
            pollster::block_on(Self::new())
        })
    }

    pub fn list_devices(&self) -> Vec<Arc<dyn GpuDevice>> {
        self.devices.clone()
    }

    pub fn select_best_device(&self) -> Result<Arc<dyn GpuDevice>, ChimeraError> {
        self.devices.first()
            .cloned()
            .ok_or_else(|| ChimeraError::InternalError("No GPU devices discovered".to_string()))
    }
}
