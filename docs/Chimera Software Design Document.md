# **Chimera Software Design Document**

This design document outlines the internal system architecture, memory layout, compilation strategies, and integration design for **Chimera**, an embeddable, cross-platform GPU-accelerated database engine built in Rust.

## **1\. System Architecture Overview**

Chimera is designed as an **in-process library** that operates directly within the caller's memory workspace. By prioritizing a library-first architecture, Chimera eliminates inter-process communication (IPC) latency, enabling zero-copy data exchanges between the host application (e.g., DuckDB, Rust applications, or WASM runtimes) and the GPU.

                      ┌───────────────────────────────────────┐  
                      │            User Interface             │  
                      │  (DuckDB / Rust App / Browser WASM)   │  
                      └──────────────────┬────────────────────┘  
                                         │  
                    Serialized Plan      │      Raw Arrow Vectors  
                    (Substrait Proto)    │      (C Data Interface)  
                                         ▼  
                      ┌───────────────────────────────────────┐  
                      │             chimera-core              │  
                      ├───────────────────────────────────────┤  
                      │   \- Plan Compiler (Substrait \-\> DAG)  │  
                      │   \- Pipeline Scheduler & Optimizer    │  
                      │   \- Device Discovery & Lifecycle      │  
                      └──────────────────┬────────────────────┘  
                                         │  
                                         ▼  
                      ┌───────────────────────────────────────┐  
                      │        chimera-backend-traits         │  
                      ├───────────────────────────────────────┤  
                      │  Abstractions: GpuDevice, GpuBuffer   │  
                      └──────────┬───────────┬───────────┬────┘  
                                 │           │           │  
            ┌────────────────────┘           │           └────────────────────┐  
            ▼                                ▼                                ▼  
┌───────────────────────┐        ┌───────────────────────┐        ┌───────────────────────┐  
│ chimera-backend-metal │        │  chimera-backend-cuda │        │  chimera-backend-wgpu │  
├───────────────────────┤        ├───────────────────────┤        ├───────────────────────┤  
│ \- Apple Silicon       │        │ \- Nvidia GPUs         │        │ \- Vulkan, DX12, WASM  │  
│ \- MSL Kernels         │        │ \- CUDA/PTX Kernels    │        │ \- WGSL Kernels        │  
│ \- Zero-Copy Mem       │        │ \- Discrete out-of-core│        │ \- Portable Fallback   │  
└───────────────────────┘        └───────────────────────┘        └───────────────────────┘

## **2\. Cargo Workspace Partitioning**

To maintain code cleanliness, isolate driver bugs, and speed up compilation, the engine is divided into a dedicated cargo workspace:

* **chimera-backend-traits:** Exposes the pure, dependency-free Rust interfaces (traits) for memory allocation and physical operations.  
* **chimera-backend-metal:** Native driver bindings for macOS/Apple Silicon. Uses MSL (Metal Shading Language) and raw objective-C interfaces.  
* **chimera-backend-cuda:** Native driver bindings for Nvidia desktop/server GPUs via the cudarc crate. Runs dynamic PTX compute assembly.  
* **chimera-backend-wgpu:** Portable fallback driver utilizing the WebGPU standard, compilable to WASM, Android (Vulkan), or Windows (DX12).  
* **chimera-core:** The operational logic. It parses Substrait plans, acts as the execution scheduler, and coordinates driver instances.

## **3\. Hardware Abstraction Layer (HAL)**

The design achieves multi-platform compliance by enforcing strict physical traits. These traits isolate lower-level driver mechanisms from the orchestration engine.

### **Structured Error Representation**

```rust
#[derive(Debug, thiserror::Error)]
pub enum ChimeraError {
    #[error("Out of memory on device: {0}")]
    OutOfMemory(String),
    
    #[error("Metal backend error: {0}")]
    MetalError(String),
    
    #[error("CUDA backend error: {0}")]
    CudaError(String),
    
    #[error("Alignment error: pointer is not page-aligned for zero-copy")]
    AlignmentError,
    
    #[error("Invalid execution plan: {0}")]
    InvalidPlan(String),
    
    #[error("Invalid argument: {0}")]
    InvalidArgument(String),
    
    #[error("IO or internal error: {0}")]
    InternalError(String),
}
```

### **Memory Allocation Abstraction**

```rust
pub enum MemoryLocation {  
    Host,    // Standard CPU Virtual Memory  
    Device,  // Isolated Device VRAM (connected via PCIe)  
    Unified, // Shared Unified System RAM (visible to CPU and GPU zero-copy)  
}

pub trait GpuBuffer: Send + Sync + 'static {  
    fn as_any(&self) -> &dyn std::any::Any;  
    fn size(&self) -> usize;  
    fn location(&self) -> MemoryLocation;  
      
    // Memory copy operations  
    fn write_host(&mut self, offset: usize, data: &[u8]) -> Result<(), ChimeraError>;  
    fn read_host(&self, offset: usize, out: &mut [u8]) -> Result<(), ChimeraError>;  
}
```

### **Relational Execution Abstraction**

Each backend must implement the `GpuDevice` trait, transforming raw allocations into compute targets. It consumes standard Rust `arrow` crate types at the integration boundary.

```rust
pub trait GpuDevice: Send + Sync + 'static {  
    fn name(&self) -> String;  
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
```

### **Device Discovery & Registry**

```rust
pub trait DeviceRegistry: Send + Sync {
    fn list_devices(&self) -> Vec<Box<dyn GpuDevice>>;
    fn get_device(&self, name: &str) -> Option<Box<dyn GpuDevice>>;
    fn select_best_device(&self) -> Result<Box<dyn GpuDevice>, ChimeraError>;
}
```

## **4\. Memory Management: Unified vs. Discrete Topologies**

Chimera implements two completely distinct memory access strategies based on the identified hardware architecture at runtime.

### **Unified Memory Strategy (Apple Silicon, Integrated SoCs)**

On devices where the CPU and GPU share a single physical pool of LPDDR5 memory lines, Chimera bypasses traditional serialization:

1. **Page-Alignment Verification**: Chimera checks whether the host Apache Arrow array buffer pointers are page-aligned (i.e., multiples of 4096 bytes).
2. **Zero-Copy Wrap**: If page-aligned, it wraps the pointer directly using Metal's `newBufferWithBytesNoCopy:length:options:deallocator:` with `MTLResourceStorageModeShared`.
3. **Copy Fallback**: If a buffer is not page-aligned (e.g., small arrays, custom allocations), Chimera allocates a new page-aligned unified memory buffer and copies the host data into it before GPU execution.
4. **Execution**: The GPU processes the exact same hardware memory address populated by the host CPU. **Data transmission cost: $0$ copy cycles (when aligned).**

                     UNIFIED MEMORY FLOW (Apple Silicon / APUs)  
                       
   ┌─────────────────────────────────────────────────────────────┐  
   │                       System RAM Pool                       │  
   │                                                             │  
   │  ┌───────────────────────┐        ┌──────────────────────┐  │  
   │  │   Arrow Record Batch  │ <════> │ Metal Shared Pointer │  │  
   │  │    (CPU Ingestion)    │ Zero   │    (GPU Execution)   │  │  
   │  └───────────────────────┘ Copy   └──────────────────────┘  │  
   └─────────────────────────────────────────────────────────────┘

### **Discrete Memory Strategy (Nvidia CUDA, AMD Vulkan)**

On systems with separate graphics card hardware connected via PCIe buses, Chimera shifts to a high-speed pipeline structure:

1. **Host Memory Pinning**: Chimera attempts to temporarily pin/register the existing host Arrow CPU memory buffers using `cudaHostRegister`. This locks the pages in virtual memory and enables direct, high-speed DMA (Direct Memory Access) transfers over the PCIe bus without intermediate host copies.
2. **Double-Buffered Out-of-Core Pipeline**: If memory registration is unsupported or fails, Chimera falls back to streaming memory chunks through a pre-allocated pool of pinned host buffers (`cudaHostAlloc`). This overlaps computation on GPU Stream $S_1$ with PCIe transfers on Stream $S_2$.
3. **VRAM Execution & Return**: The GPU executes kernels entirely in isolated VRAM and returns only compact, bit-packed selection arrays back over the PCIe bus.

                    DISCRETE MEMORY FLOW (Nvidia CUDA / PCIe)  
                      
  ┌──────────────┐          PCIe 4.0 / 5.0 Bus         ┌──────────────┐  
  │   Host CPU   │   ══════════════════════════════>   │  Nvidia GPU  │  
  │  DMA Locked  │     Asynchronous Stream Copy        │ Dynamic VRAM │  
  │   Buffers    │   <══════════════════════════════   │  Execution   │  
  └──────────────┘          Compact Mask Output        └──────────────┘

## **5\. Parallel Execution Engine Core**

Chimera relies on custom compute kernels to maximize parallel hardware usage. Relational operations must avoid dynamic dispatch or deep branching inside thread groups to prevent warp divergence.

### **The Operator Fusion Engine & Runtime JIT Compilation**

To achieve maximum execution performance and eliminate redundant memory writes to VRAM, Chimera uses an **Operator Fusion Engine** based on **Runtime JIT (Just-In-Time) Compilation**:

1. **Kernel Fusion**: Instead of running separate kernels for each physical operator (e.g., executing a Filter, writing the result, then executing a Projection), Chimera consolidates adjacent relational operators into a single fused MSL/CUDA compute kernel. This allows intermediate values to be kept in registers, maximizing VRAM bandwidth utilization.
2. **Dynamic JIT Code Generation**: The orchestration layer in `chimera-core` translates physical plan sequences (e.g., Substrait DAGs) directly into a combined compute shader source string.
3. **Runtime Driver Compilation**:
   - **Metal**: Shaders are compiled from source strings at runtime using `device.newLibraryWithSource:options:error:`. This is a native driver capability on macOS, removing any compilation toolchain dependencies (like Xcode or `xcrun`) at cargo build-time.
   - **CUDA**: Shaders are compiled from source strings at runtime using NVRTC (Nvidia Runtime Compilation) via `cudarc`, removing the build-time dependency on the `nvcc` compiler.
4. **Kernel Cache**: To eliminate runtime compilation latency on hot paths, compiled pipelines are stored in an in-memory thread-safe `HashMap` keyed by the query plan hash. Subsequent executions of the same plan bypass compilation entirely and execute in sub-millisecond bounds.

### **MSL Kernel Fusion Example**

For a query evaluating a filter `x == 5` and a projection `x * 2`, the generated fused kernel combines them into a single pass:

```metal
#include <metal_stdlib>
using namespace metal;

// Fused Filter + Projection Kernel generated dynamically at runtime
kernel void fused_filter_project_i32(
    device const int32_t* input_x     [[buffer(0)]],
    device int32_t*       output_proj [[buffer(1)]],
    device uint8_t*       temp_mask   [[buffer(2)]], // Temporary byte-mask for bit-packing
    device const int32_t& target_val  [[buffer(3)]],
    uint                  id          [[thread_position_in_grid]]
) {
    int32_t x = input_x[id];
    
    // 1. Filter evaluation (in-register)
    bool is_match = (x == target_val);
    temp_mask[id] = is_match ? 1 : 0;
    
    // 2. Project evaluation (in-register, avoiding intermediate VRAM writes)
    output_proj[id] = is_match ? (x * 2) : 0;
}

// Stage 2: Pack 8 byte-mask values into a single bit-packed byte (standard utility)
kernel void pack_bytes_to_bits(
    device const uint8_t* temp_mask   [[buffer(0)]],
    device uint8_t*       output_bits [[buffer(1)]],
    uint                  byte_id     [[thread_position_in_grid]],
    uint                  length      [[custom(0)]]
) {
    uint base_idx = byte_id * 8;
    if (base_idx >= length) return;

    uint8_t packed_val = 0;
    for (uint i = 0; i < 8; ++i) {
        if (base_idx + i < length) {
            packed_val |= (temp_mask[base_idx + i] & 1) << i;
        }
    }
    output_bits[byte_id] = packed_val;
}
```

## **6\. Upstream Integration Architectures**

### **DuckDB Integration Model (Substrait \+ Arrow C Data Interface)**

Chimera integrates with DuckDB by acting as an asynchronous execution extension.

┌──────────────┐    1\. SQL Statement     ┌─────────────────┐  
│  DuckDB Core │ ──────────────────────\> │ Parser/Optimizer│  
└──────┬───────┘                         └────────┬────────┘  
       ▲                                          │  
       │ 4\. Arrow Stream                          │ 2\. Serialized Substrait  
       │    Pointer                               ▼    Physical Plan  
 ┌─────┴───────┐                         ┌─────────────────┐  
 │ Chimera FFI │ \<────────────────────── │ Chimera Engine  │  
 │   Bridge    │    3\. Shared Memory     └─────────────────┘  
 └─────────────┘       (Arrow C Data)

1. **Intercepting Plans:** DuckDB handles SQL parsing and logical optimization, producing an optimized physical query plan. The DuckDB Substrait module translates this plan into a serialized protobuf blob.  
2. **Handing over Data:** DuckDB exposes its operational query vector data block using the zero-copy **Apache Arrow C Data Interface** C-struct pointer layout:  
   struct ArrowArray {  
     int64\_t length;  
     int64\_t null\_count;  
     const void\*\* buffers;  
     // ...  
   };  
         
3. **Bypassing Execution:** The Chimera library consumes the Substrait plan, takes the raw pointers inside ArrowArray::buffers, runs the execution on the GPU via its native trait layer, and wraps the outputs in a fresh Arrow structure to return directly to DuckDB.

## **7\. Strategic Testing Matrix (CI/CD)**

Because Chimera targets highly specialized hardware, testing requires a multi-tier continuous integration pipeline:

1. **Software Emulation Target:** The chimera-backend-wgpu driver uses standard software adapters (like SwiftShader) inside headless Docker containers for normal GitHub Pull Request checks.  
2. **Native macOS Testing:** A dedicated Apple Silicon runner compiles and executes tests using the native chimera-backend-metal driver.  
3. **Nvidia Server Testing:** Dedicated bare-metal runners containing active Nvidia GPU units execute raw CUDA and out-of-core pipeline validation suites.