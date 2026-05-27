# RFC-002: JIT Compilation & Operator Fusion

## Status
Approved

## Context & Motivation
Traditional query execution engines run in an interpretive loop (volcano-style) or process vector chunks by calling separate, isolated compute kernels sequentially. For example, filtering a column and projecting a calculated field requires running a filter kernel, writing the results to memory, and then running a projection kernel. 

On GPUs, memory bandwidth is the primary bottleneck. Writing intermediate results back to VRAM and reading them back in the next step wastes memory cycles. To solve this, Chimera uses JIT compilation to dynamically merge (fuse) adjacent operations into a single kernel, evaluating operations inside GPU registers.

---

## Technical Specification

### 1. Code Generation and Fusion Architecture

Instead of compiling pre-defined shaders, `chimera-core` constructs a unified compute shader source string on the fly based on the operator DAG.

#### Fusion Flow Example
For a query plan containing a filter `x == 5` and a projection `x * 2`, the engine generates a single consolidated shader:

```mermaid
graph LR
    Substrait[Substrait DAG] -->|1. Parse Operator Chain| CoreCompiler[Core Compiler]
    CoreCompiler -->|2. Generate Code String| CodeGen[Dynamic Code Generator]
    CodeGen -->|3. Check Cache| Cache{Cache Hit?}
    Cache -->|Yes| Exec[Execute Pipeline]
    Cache -->|No| Compile[JIT Driver Compiler]
    Compile -->|4. Compile & Cache| Exec
```

---

### 2. Runtime Driver Compilation APIs

We bypass build-time shader compiler toolchains (`xcrun`, `nvcc`) entirely, ensuring zero build-time bloat. Instead, compilation is offloaded to native runtime drivers:

#### Metal JIT (macOS)
- We use the `metal` crate bindings to call:
  ```rust
  let options = metal::CompileOptions::new();
  let library = device.new_library_with_source(&shader_source_string, &options)?;
  let function = library.get_function("fused_kernel", None)?;
  let pipeline_state = device.new_compute_pipeline_state_with_function(&function)?;
  ```

#### CUDA JIT (Nvidia)
- We use `cudarc` NVRTC (Nvidia Runtime Compilation) wrappers to compile C++ source strings to PTX dynamically:
  ```rust
  use cudarc::nvrtc::compile_program;
  let ptx = compile_program(&cuda_source_string)?;
  device.load_ptx(ptx, "fused_module", &["fused_kernel"])?;
  ```

---

### 3. Two-Tier Caching System Design

To prevent the JIT compilation overhead (~1-3ms) from impacting throughput on repeated queries, Chimera implements a two-tier caching strategy:

```mermaid
flowchart TD
    Q[Query Plan Hash] --> C1{Tier 1: In-Memory Cache}
    C1 -->|Hit| R1[Return Pipeline State]
    C1 -->|Miss| C2{Tier 2: Persistent Disk Cache}
    
    C2 -->|Hit| L1[Load Binary from Disk]
    L1 --> Load[Load to GPU API]
    Load --> Ins1[Insert to Tier 1 Cache]
    Ins1 --> R1

    C2 -->|Miss| JIT[Execute JIT Compilation]
    JIT --> Save[Save Binary to Disk]
    JIT --> Ins2[Insert to Tier 1 Cache]
    Ins2 --> R1
```

#### Tier 1: In-Memory Session Cache
- **Structure**: A concurrent hash map (`DashMap<String, metal::ComputePipelineState>` or CUDA equivalent) keyed by the SHA-256 hash of the generated shader source code.
- **Lookup Cost**: Sub-microsecond (direct memory pointer return).

#### Tier 2: Persistent Disk Cache
- **Structure**: A file-based cache located in the standard platform cache directory (e.g., `~/.cache/chimera/` on Linux/macOS).
- **Behavior**:
  - For Metal: Saves the compiled bytecode (extracted using `library.serialize_to_data()`).
  - For CUDA: Saves the compiled PTX assembly string.
- **Benefits**: Bypasses the compiler entirely across application restarts, reducing cold-start times of the database engine to zero for previously seen query structures.

---

### 4. Cache Key and Template Strategy

To prevent cache misses due to minor literal changes (e.g. `x == 5` vs `x == 10`), the shader generator uses **parameter binding**:
1. Literals are extracted from the physical plan and replaced with bound parameter variables (e.g. `device const int32_t& param_0 [[buffer(3)]]`).
2. The generated code string maintains a stable layout, ensuring a cache hit.
3. The literal values are passed via uniform parameter buffers at dispatch time.
