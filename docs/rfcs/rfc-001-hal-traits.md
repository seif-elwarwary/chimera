# RFC-001: Hardware Abstraction Layer & Memory Layout

## Status
Approved

## Context & Motivation
Chimera targets multiple hardware architectures, ranging from unified memory systems (such as Apple Silicon and integrated APUs) where the CPU and GPU share the same system memory lines, to discrete graphics setups (such as Nvidia GPUs connected via PCIe) with isolated VRAM. 

To hide this physical divergence from the execution engine while maintaining zero-copy data paths, we need a unified Hardware Abstraction Layer (HAL). This RFC specifies the interfaces, memory layout, page-alignment checks, and pinning mechanics of the Chimera HAL.

---

## Technical Specification

### 1. Unified vs. Discrete Memory Models

```mermaid
graph TD
    subgraph Unified Memory (Apple Silicon)
        A[Host RAM / Arrow Buffer] <-->|Zero-Copy / 4096-Byte Aligned| B[Metal Buffer MTLShared]
        B --> C[Metal GPU Cores]
    end

    subgraph Discrete Memory (Nvidia CUDA)
        D[Host RAM / Arrow Buffer] -->|cudaHostRegister / Pinned DMA| E((PCIe Bus))
        E -->|Async Stream Copy| F[Device VRAM / CUDA Buffer]
        F --> G[CUDA Tensor/Compute Cores]
    end
    
    style A fill:#d4edda,stroke:#28a745,stroke-width:2px
    style B fill:#d4edda,stroke:#28a745,stroke-width:2px
    style D fill:#f8d7da,stroke:#dc3545,stroke-width:2px
    style F fill:#f8d7da,stroke:#dc3545,stroke-width:2px
```

#### Unified Memory Zero-Copy & Alignment (Apple Silicon)
- **Zero-Copy**: Metal allows wrapping system RAM pointers directly via `newBufferWithBytesNoCopy:length:options:deallocator:`.
- **Alignment Check**: macOS enforces a strict page boundary alignment constraint (typically `4096` bytes).
- **Fallback Rule**: If the host virtual memory address of the Arrow vector is not aligned (e.g., offset slice):
  1. Allocate a page-aligned buffer using unified memory (`MTLStorageModeShared`).
  2. Copy the elements from the host buffer into the newly allocated aligned buffer.
  3. Log an alignment warning for telemetry/optimization tracking.

#### Discrete Memory DMA & Pinning (Nvidia CUDA)
- **Virtual Memory Locking**: GPU Direct Memory Access (DMA) requires pages to be pinned in host RAM to prevent virtual memory swapping during PCIe transfers.
- **Dynamic Pinning**: Chimera maps standard host buffers using `cudaHostRegister`. This locks the memory address range dynamically, allowing direct PCIe transfer speeds without extra CPU copies.
- **Double-Buffered Fallback**: If registration fails (e.g. system resource exhaustion), we fallback to copying data into a pre-allocated pool of pinned host buffers (`cudaHostAlloc`), streaming chunks asynchronously across two CUDA streams (`Stream 1` for transfer, `Stream 2` for compute execution).

---

### 2. Rust Trait Definitions

```rust
use std::any::Any;
use arrow::array::ArrayRef;
use arrow::buffer::Buffer;

/// Represents the physical memory placement of a buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemoryLocation {
    /// Resides in standard host CPU RAM.
    Host,
    /// Resides in isolated device memory (e.g., PCIe-connected VRAM).
    Device,
    /// Resides in a unified system RAM pool shared by CPU and GPU.
    Unified,
}

/// A handle to a GPU-accessible allocation.
pub trait GpuBuffer: Send + Sync + 'static {
    /// Upcast to enable downcasting to backend-specific buffer types.
    fn as_any(&self) -> &dyn Any;

    /// Size of the buffer in bytes.
    fn size(&self) -> usize;

    /// The physical memory location of the buffer.
    fn location(&self) -> MemoryLocation;

    /// Writes data from a host slice into the buffer at the specified offset.
    fn write_host(&mut self, offset: usize, data: &[u8]) -> Result<(), ChimeraError>;

    /// Reads data from the buffer at the specified offset into a host slice.
    fn read_host(&self, offset: usize, out: &mut [u8]) -> Result<(), ChimeraError>;
}

/// Abstracts the physical GPU computing device.
pub trait GpuDevice: Send + Sync + 'static {
    /// Return the name of the graphics adapter.
    fn name(&self) -> String;

    /// Allocate a raw buffer on this device.
    fn allocate_buffer(&self, size: usize, location: MemoryLocation) -> Result<Box<dyn GpuBuffer>, ChimeraError>;

    /// Imports an Arrow Array into the GPU space. 
    /// Performs zero-copy wrapping if alignment conditions match, otherwise falls back to copying.
    fn import_array(&self, array: &ArrayRef) -> Result<Box<dyn GpuBuffer>, ChimeraError>;

    /// Exports a GPU buffer back to an Arrow-compatible Host buffer.
    fn export_buffer(&self, buffer: &dyn GpuBuffer) -> Result<Buffer, ChimeraError>;

    /// Baseline Selection primitive (equality filter)
    fn execute_filter_eq_i32(
        &self,
        column_data: &dyn GpuBuffer,
        target_val: i32,
        length: usize,
    ) -> Result<Box<dyn GpuBuffer>, ChimeraError>;

    /// Fused operation: Filters column matching `target_val` AND projects value * `multiplier` in a single pass.
    fn execute_fused_filter_project_i32(
        &self,
        column_data: &dyn GpuBuffer,
        target_val: i32,
        multiplier: i32,
        length: usize,
    ) -> Result<(Box<dyn GpuBuffer>, Box<dyn GpuBuffer>), ChimeraError>;
}

/// Registry interface for device discovery and selection.
pub trait DeviceRegistry: Send + Sync {
    /// Enumerate all discovered GPU devices.
    fn list_devices(&self) -> Vec<Box<dyn GpuDevice>>;

    /// Search for a device matching a specific name pattern.
    fn get_device(&self, name: &str) -> Option<Box<dyn GpuDevice>>;

    /// Select the highest performance device available on the system.
    fn select_best_device(&self) -> Result<Box<dyn GpuDevice>, ChimeraError>;
}
```

---

### 3. Error Handling Model

All HAL operations return a `Result<T, ChimeraError>`. The error type is structured using `thiserror`:

```rust
#[derive(Debug, thiserror::Error)]
pub enum ChimeraError {
    #[error("Out of memory on device: {0}")]
    OutOfMemory(String),

    #[error("Metal backend driver error: {0}")]
    MetalError(String),

    #[error("CUDA backend driver error: {0}")]
    CudaError(String),

    #[error("Memory alignment violation: pointer is not page-aligned (4096-byte multiple)")]
    AlignmentError,

    #[error("Dynamic compiler error (JIT): {0}")]
    JitCompileError(String),

    #[error("Invalid argument passed to operator: {0}")]
    InvalidArgument(String),

    #[error("Internal or I/O failure: {0}")]
    InternalError(String),
}
```
