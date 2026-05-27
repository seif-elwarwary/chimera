# Research: TPC-H Smallest Dataset Benchmark on WebGPU (wgpu)

This document consolidates findings and design choices for implementing a portable GPU database execution backend using the `wgpu` crate in Rust.

## Unknowns & Research Findings

### 1. WebGPU / `wgpu` Memory Allocation and Zero-Copy vs. Copy Fallbacks

- **Decision**: Use `wgpu::Buffer` with mapped memory for Host-to-Device transfers. Since WebGPU is designed to be cross-platform (Vulkan, DX12, Metal, WASM), it generally does not expose direct pointer sharing (unified zero-copy memory pointer casts) in the same way Apple Metal or CUDA Host Register does, because of API safety boundaries. Instead, we must allocate a staging buffer on the host (`MAP_READ` or `MAP_WRITE`) and copy it to the device VRAM buffer via `wgpu::Queue::write_buffer` or staging buffer copy commands (`copy_buffer_to_buffer`).
- **Rationale**: WebGPU enforces strict security and portable sandboxing. Even if unified memory is physically present (e.g. on Apple Silicon or integrated GPUs), `wgpu` abstracts this using explicit command encoder copies. However, `write_buffer` is highly optimized in `wgpu` and uses direct DMA transfers where available, minimizing overhead.
- **Alternatives Considered**: Direct mapping of host pointers. Rejected because `wgpu` does not support importing arbitrary virtual memory pointers directly into `wgpu::Buffer` without an allocation/copy boundary, except through backend-specific native extensions which break WASM/portability goals.

### 2. WGSL Shader Creation & JIT Shaders

- **Decision**: Generate WGSL (WebGPU Shading Language) shader source code dynamically at runtime in `chimera-core` and compile it on-the-fly using `device.create_shader_module(wgpu::ShaderModuleDescriptor { source: wgpu::ShaderSource::Wgsl(...) })`.
- **Rationale**: WGSL is the mandatory shading language for WebGPU. Compiling WGSL dynamically allows operator fusion (e.g., combining filter operations and projections), which dramatically improves query performance by keeping intermediate records in GPU registers. `wgpu` compiles WGSL quickly at runtime, and we can cache the resulting `ShaderModule` or pipeline in an in-memory `HashMap`.
- **Alternatives Considered**: Pre-compiled WGSL shaders. Rejected because static shaders cannot perform operator fusion for arbitrary user queries.

### 3. Bit-packed Null Masking and Selection Filters in WGSL

- **Decision**: Evaluate comparison filters to output a byte-mask array (1 byte per row, where 1 means matched and 0 means not matched) and then execute a standard bit-packing utility pass to convert every 8 byte-mask values into a single bit-packed byte (as an Arrow-compatible selection mask).
- **Rationale**: This two-stage approach prevents thread-level contention and atomic synchronization issues when writing bitmasks. Individual threads write to their own byte in parallel in Stage 1, and Stage 2 performs a parallel prefix/reduction scan to pack bits.
- **Alternatives Considered**: Directly writing bits using atomic bitwise operations (`atomicOr`). Rejected because standard WebGPU storage buffers do not support arbitrary atomic operations on byte-level offsets, and integer-level atomics would cause severe thread serialization/performance degradation.

### 4. TPC-H Q6 Query Logic & Data Representation

- **Decision**: Load TPC-H SF0.01 data (lineitem table) into standard Apache Arrow `RecordBatch`es in CPU memory, then transfer the required columns (`l_shipdate`, `l_quantity`, `l_extendedprice`, `l_discount`) to `wgpu::Buffer`s on the GPU. Run a fused selection and projection kernel to filter the rows:
  ```rust
  let matches = (l_shipdate >= date_start) && (l_shipdate < date_end)
             && (l_discount >= discount_min) && (l_discount <= discount_max)
             && (l_quantity < quantity_limit);
  let projected = matches ? (l_extendedprice * l_discount) : 0.0;
  ```
  Then aggregate `projected` using a parallel reduction sum kernel.
- **Rationale**: This matches the standard TPC-H Q6 logic and validates both selection filter evaluation, multi-column projection, and floating point parallel reductions on the GPU.
