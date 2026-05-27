use std::sync::Arc;
use chimera_backend_traits::{GpuDevice, ChimeraError};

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

    pub fn list_devices(&self) -> Vec<Arc<dyn GpuDevice>> {
        self.devices.clone()
    }

    pub fn select_best_device(&self) -> Result<Arc<dyn GpuDevice>, ChimeraError> {
        self.devices.first()
            .cloned()
            .ok_or_else(|| ChimeraError::InternalError("No GPU devices discovered".to_string()))
    }
}
