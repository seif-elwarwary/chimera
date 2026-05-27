# Interface Contracts: WebGPU Crate and API Design

This document details the public API signatures and interface contracts for the `chimera-backend-wgpu` crate and its integration with `chimera-core`.

## 1. Rust API Contract (Wgpu Crate)

The `chimera-backend-wgpu` crate exposes a structure `WgpuDevice` which implements the workspace traits:

```rust
pub struct WgpuDevice {
    device: wgpu::Device,
    queue: wgpu::Queue,
}

impl WgpuDevice {
    /// Discovers and initializes the best WebGPU adapter/device available on the system.
    pub async fn new() -> Result<Self, ChimeraError>;
}

impl GpuDevice for WgpuDevice {
    fn name(&self) -> String;
    
    fn allocate_buffer(&self, size: usize, location: MemoryLocation) -> Result<Box<dyn GpuBuffer>, ChimeraError>;
    
    fn import_array(&self, array: &arrow::array::ArrayRef) -> Result<Box<dyn GpuBuffer>, ChimeraError>;
    
    fn export_buffer(&self, buffer: &dyn GpuBuffer) -> Result<arrow::buffer::Buffer, ChimeraError>;
    
    fn execute_filter_eq_i32(  
        &self,  
        column_data: &dyn GpuBuffer,  
        target_val: i32,  
        length: usize,  
    ) -> Result<Box<dyn GpuBuffer>, ChimeraError>;
}
```

And the custom buffer implementation:

```rust
pub struct WgpuBuffer {
    buffer: wgpu::Buffer,
    size: usize,
    location: MemoryLocation,
}

impl GpuBuffer for WgpuBuffer {
    fn as_any(&self) -> &dyn std::any::Any;
    fn size(&self) -> usize;
    fn location(&self) -> MemoryLocation;
    fn write_host(&mut self, offset: usize, data: &[u8]) -> Result<(), ChimeraError>;
    fn read_host(&self, offset: usize, out: &mut [u8]) -> Result<(), ChimeraError>;
}
```

## 2. WGSL Shading Pipeline Contract

All dynamically compiled kernels must conform to the following binding layout:

### Equal-Filter Selection (`filter_eq.wgsl`)
- **Binding 0**: Input array of `i32` values.
- **Binding 1**: Output array of `u8` byte-masks (1 for match, 0 for mismatch).
- **Binding 2**: Uniform comparison value (the target `i32`).

```wgsl
@group(0) @binding(0) var<storage, read> input_data: array<i32>;
@group(0) @binding(1) var<storage, read_write> output_mask: array<u32>; // packed/unpacked
@group(0) @binding(2) var<uniform> target_value: i32;

@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) global_id: vec3<u32>) {
    let idx = global_id.x;
    if (idx >= arrayLength(&input_data)) {
        return;
    }
    if (input_data[idx] == target_value) {
        output_mask[idx] = 1u;
    } else {
        output_mask[idx] = 0u;
    }
}
```
