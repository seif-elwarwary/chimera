# Data Model: TPC-H Smallest Dataset Benchmark on WebGPU (wgpu)

This document describes the key internal structs, schemas, and abstractions for the WebGPU (`wgpu`) backend implementation.

## 1. Relational Entities (TPC-H Lineitem Schema)

To execute the TPC-H Q6 query, the backend will consume and process a subset of the standard TPC-H `lineitem` table. The data is represented as an Apache Arrow `RecordBatch` containing the following columns:

| Column Name | Arrow Data Type | GPU Buffer Representation | Validation Rules |
| :--- | :--- | :--- | :--- |
| `l_shipdate` | `Date32` (Int32 days) | `wgpu::Buffer` (uniform 4-byte int array) | Epoch days representing calendar dates. |
| `l_quantity` | `Float64` or `Float32` | `wgpu::Buffer` (uniform float array) | Must be non-negative. |
| `l_extendedprice`| `Float64` or `Float32` | `wgpu::Buffer` (uniform float array) | Must be non-negative. |
| `l_discount` | `Float64` or `Float32` | `wgpu::Buffer` (uniform float array) | Range: `0.00` to `1.00`. |

## 2. Abstraction Models & Memory State Transitions

### `WgpuDevice` Struct
Manages the hardware instance connection.
- **Fields**:
  - `adapter: wgpu::Adapter`
  - `device: wgpu::Device`
  - `queue: wgpu::Queue`
  - `shader_cache: Arc<Mutex<HashMap<u64, wgpu::ShaderModule>>>` (keyed by query plan hash)

### `WgpuBuffer` Struct
Wraps a GPU memory allocation.
- **Fields**:
  - `buffer: wgpu::Buffer`
  - `size: usize`
  - `location: MemoryLocation` (Host, Device, or Unified)

### Memory State Transitions
A standard input column buffer traverses these states:

```mermaid
stateDiagram-v2
    [*] --> HostArrowBuffer : CPU Memory Allocated
    HostArrowBuffer --> WgpuBufferAllocation : GpuDevice::import_array()
    WgpuBufferAllocation --> QueueWrite : wgpu::Queue::write_buffer()
    QueueWrite --> GPU_VRAM : Buffer Uploaded (Device state)
    GPU_VRAM --> KernelExecution : GPU Compute Shaders run
    KernelExecution --> OutputBuffer : Result written
    OutputBuffer --> HostMapRequest : map_async() + device.poll()
    HostMapRequest --> HostArrowResult : GpuDevice::export_buffer()
```
