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
