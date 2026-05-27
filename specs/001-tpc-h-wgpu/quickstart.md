# Quickstart: TPC-H Smallest Dataset Benchmark on WebGPU (wgpu)

This guide helps you run the portable WebGPU database engine benchmarks locally.

## Prerequisites

1. **Rust toolchain** (version 1.75 or later is recommended).
2. A system with a working GPU supporting Vulkan, Metal, DX12, or OpenGL. Headless environments are supported if a software backend (like SwiftShader) is configured.

## Running the Benchmark

To compile the project and execute the smallest TPC-H scale factor (SF0.01) benchmark utilizing the portable `wgpu` backend:

```bash
# 1. Compile the workspace in release mode
cargo build --release

# 2. Run the TPC-H wgpu benchmark example
cargo run --example tpch_wgpu_benchmark --release
```

## Running Crate Unit Tests

To run the unit tests inside the `chimera-backend-wgpu` crate:

```bash
cargo test -p chimera-backend-wgpu
```
