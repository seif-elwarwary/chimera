# Chimera

> [!WARNING]
> **Research Project**: Chimera is currently an experimental research project and is **not ready for production use**. It should not be deployed in production environments until the project explicitly releases version `0.1.0`.

Chimera is a high-performance, multi-backend, hardware-specialized GPU database engine built in Rust. It operates as an **in-process library-first engine**, enabling zero-copy data routing and vectorized execution directly within host process memory (e.g., DuckDB, Rust applications, or client-side WebGPU WASM runtimes).

## Workspace Layout

The engine is partitioned into a dedicated Cargo workspace:

*   **[chimera-backend-traits](file:///Users/seif/_pc/chimera/crates/chimera-backend-traits/)**: Exposes the pure, dependency-free Rust traits (`GpuDevice`, `GpuBuffer`) for memory allocation, FFI integration, and physical operator execution.
*   **[chimera-backend-metal](file:///Users/seif/_pc/chimera/crates/chimera-backend-metal/)**: Native driver implementation for Apple Silicon / macOS. Leverages unified memory, Metal API bindings, and MSL compute kernels.
*   **[chimera-backend-cuda](file:///Users/seif/_pc/chimera/crates/chimera-backend-cuda/)**: Native driver implementation for Nvidia discrete GPUs. Leverages host memory page pinning (`cudaHostRegister`) and runtime compilation (PTX via NVRTC).
*   **[chimera-core](file:///Users/seif/_pc/chimera/crates/chimera-core/)**: The primary query orchestrator. Responsible for parsing Substrait query plans, managing device selection, compiling dynamic compute shaders (JIT), and scheduling operator execution.

---

## Design RFCs (Request for Comments)

To understand specific features, design paths, and execution flows, refer to the individual RFC documents:

1.  **[RFC-001: Hardware Abstraction Layer & Memory Layout](file:///Users/seif/_pc/chimera/docs/rfcs/rfc-001-hal-traits.md)**: Details the physical traits and CPU-to-GPU memory management models (zero-copy unified memory vs discrete PCIe streaming).
2.  **[RFC-002: JIT Compilation & Operator Fusion](file:///Users/seif/_pc/chimera/docs/rfcs/rfc-002-jit-compilation-fusion.md)**: Explains the runtime MSL/CUDA shader code-generation engine, JIT compilation, operator fusion, and our two-tier memory/disk compilation caching design.
3.  **[RFC-003: Parallel Selection & Null Masking](file:///Users/seif/_pc/chimera/docs/rfcs/rfc-003-selection-filter.md)**: Explores the implementation of selection filters, register-level null value masking, MSL/CUDA shader kernels, and parallel bit-packing.
4.  **[RFC-004: Fast Verification Examples Plan](file:///Users/seif/_pc/chimera/docs/rfcs/rfc-004-verification-examples.md)**: Details the suite of examples and mock pipelines built to test pointer alignments, copy fallbacks, cache performance, and streaming.
5.  **[RFC-005: TPC-H SF1 Benchmarking Plan](file:///Users/seif/_pc/chimera/docs/rfcs/rfc-005-tpch-benchmarking.md)**: Outlines our validation and throughput testing scheme against the 1GB TPC-H benchmark suite.

---

## Building & Testing

To compile and check the workspace, run:

```bash
cargo check
cargo test
```

For performance benchmarks (macOS/Metal):

```bash
cargo run --example zero_copy_perf --release
```

---

## Running DuckDB with Chimera Engine

To use Chimera as a GPU-accelerated execution coprocessor for DuckDB in your Rust application:

1. **Add Dependencies**: Configure `duckdb` (with `vtab` and `vtab-arrow` features enabled) and `chimera-core` in your `Cargo.toml`.
2. **Register the Virtual Table**: Initialize the database connection and register the table function:
   ```rust
   let conn = duckdb::Connection::open_in_memory()?;
   chimera_core::register_chimera_vtab(&conn)?;
   ```
3. **Import Data & Register Buffers**: Allocate zero-copy mapped memory or load data buffers onto the GPU device, and register them:
   ```rust
   let gpu_buf = device.import_array(&age_array)?;
   chimera_core::duckdb_vtab::get_buffer_registry()
       .lock()
       .unwrap()
       .insert("age".to_string(), Arc::from(gpu_buf));
   ```
4. **Execute via QueryCoordinator**: Wrap the connection in the query coordinator to intercept, compile, and run supported SQL queries on the GPU, with automatic CPU fallback:
   ```rust
   let coordinator = QueryCoordinator::new(conn, registry);
   let batches = coordinator.query_arrow("SELECT sum(l_extendedprice * l_discount) FROM lineitem WHERE ...")?;
   ```

For detailed usage, refer to the [Quickstart Guide](file:///Users/seif/_pc/chimera/specs/002-duckdb-chimera-engine/quickstart.md) or inspect the integration tests in [duckdb_integration_test.rs](file:///Users/seif/_pc/chimera/crates/chimera-core/tests/duckdb_integration_test.rs).

---

## TPC-H SF1 Q6 Benchmark Results

A comparative benchmark was executed on a dataset containing **60,012,150 rows** (equivalent to TPC-H scale factor 1) to validate execution correctness and performance metrics of the query coordinator offloading flow.

### Benchmark Setup & Command
```bash
cargo run --example tpch_wgpu_benchmark --release
```

### Performance Comparison
| Engine | Cold Run | Warm Average | Warm Std Dev | Speedup (vs CPU Ref) | Speedup (vs DuckDB) | Result Sum |
|---|---|---|---|---|---|---|
| **CPU Reference** | 440.49 ms | 360.41 ms | 6.52 ms | *Baseline* | - | 87,017,511.8000 |
| **DuckDB (In-Memory)** | 139.12 ms | 49.34 ms | 0.72 ms | ~7.3x | *Baseline* | 87,017,511.8000 |
| **Chimera GPU (WGPU)** | 390.64 ms | 12.26 ms | 2.62 ms | **~29.4x** | **~4.0x** | 87,019,576.0000 |

### Key Observations
*   **Vectorized Offloading Speedup**: The GPU execution completed in **12.26 ms**, performing ~4x faster than native in-memory DuckDB and ~30x faster than the CPU baseline.
*   **Zero-Copy Ingestion**: GPU buffer upload and data interleaving of the 60M row dataset completed in **~915.29 ms** utilizing Unified Memory mapping target.
*   **Dynamic Cache Warm-up**: The warm-up dispatch compilation logic caches pipeline states in `target/wgpu_pipeline_cache.bin` to eliminate runtime JIT tax, dropping cold initialization latency to sub-milliseconds on subsequent runs.
*   **Numerical Consistency**: Aggregate floating-point accumulation matches native CPU outputs within **0.002% relative error** (due to GPU parallel floating-point sum reduction precision drift over 60M records).

