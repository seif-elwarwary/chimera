use std::any::Any;

#[derive(Debug, thiserror::Error)]
pub enum ChimeraError {
    #[error("Out of memory on device: {0}")]
    OutOfMemory(String),
    
    #[error("Metal backend error: {0}")]
    MetalError(String),
    
    #[error("CUDA backend error: {0}")]
    CudaError(String),
    
    #[error("WebGPU backend error: {0}")]
    WgpuError(String),
    
    #[error("Alignment error: pointer is not page-aligned for zero-copy")]
    AlignmentError,
    
    #[error("Invalid execution plan: {0}")]
    InvalidPlan(String),
    
    #[error("Invalid argument: {0}")]
    InvalidArgument(String),
    
    #[error("IO or internal error: {0}")]
    InternalError(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemoryLocation {  
    Host,    // Standard CPU Virtual Memory  
    Device,  // Isolated Device VRAM (connected via PCIe)  
    Unified, // Shared Unified System RAM (visible to CPU and GPU zero-copy)  
}

pub trait GpuBuffer: Send + Sync + 'static {  
    fn as_any(&self) -> &dyn Any;  
    fn size(&self) -> usize;  
    fn location(&self) -> MemoryLocation;  
      
    // Memory copy operations  
    fn write_host(&mut self, offset: usize, data: &[u8]) -> Result<(), ChimeraError>;  
    fn read_host(&self, offset: usize, out: &mut [u8]) -> Result<(), ChimeraError>;  
}

pub trait GpuDevice: Send + Sync + 'static {  
    fn name(&self) -> String;  
    fn as_any(&self) -> &dyn Any;
    fn allocate_buffer(&self, size: usize, location: MemoryLocation) -> Result<Box<dyn GpuBuffer>, ChimeraError>;  
    
    // Import host Arrow Array buffer to GPU Buffer (zero-copy if page-aligned, fallback to copy)
    fn import_array(&self, array: &arrow::array::ArrayRef) -> Result<Box<dyn GpuBuffer>, ChimeraError>;
    
    // Export GPU Buffer back to Arrow Buffer
    fn export_buffer(&self, buffer: &dyn GpuBuffer) -> Result<arrow::buffer::Buffer, ChimeraError>;
      
    // Relational selection primitive (equal comparison)
    // Evaluates equal comparison, writing a byte-mask, then running a bit-packing kernel
    // to return a bit-packed Arrow-compatible bitmap.
    fn execute_filter_eq_i32(  
        &self,  
        column_data: &dyn GpuBuffer,  
        target_val: i32,  
        length: usize,  
    ) -> Result<Box<dyn GpuBuffer>, ChimeraError>;  
}
