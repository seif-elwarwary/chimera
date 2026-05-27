# Implementation Plan: JIT Shader Compilation Optimization & Pipeline Caching

**Branch**: `001-tpc-h-wgpu` | **Date**: 2026-05-27 | **Spec**: [spec.md](./spec.md)

**Input**: Feature specification from `/specs/001-tpc-h-wgpu/spec.md`

## Summary

Implement both Rust-level in-memory caching and disk-persistent pipeline caching in `chimera-backend-wgpu` to solve the GPU "JIT tax" (cold latency overhead). This compiles pipelines dynamically once, writes the cached binaries to `target/wgpu_pipeline_cache.bin`, and loads them back on subsequent runs to reduce cold execution times from ~400ms down to sub-milliseconds.

## Technical Context

**Language/Version**: Rust 2024 edition

**Primary Dependencies**: `duckdb`, `wgpu`, `arrow`, `bytemuck`, `pollster`

**Storage**: In-memory hashmap for `ComputePipeline` cache, disk-based binary cache file `target/wgpu_pipeline_cache.bin`.

**Testing**: Run `cargo run --example tpch_wgpu_benchmark --release` twice in succession to verify disk caching.

**Target Platform**: Portable (Vulkan/Metal/DX12)

**Performance Goals**: Reduce first-run (Cold) query latency to < 50ms on subsequent runs.

## Constitution Check

- **Library-First**: Complied with. Cache mechanisms are built into the library traits and driver classes.
- **Test-First**: Complied with. Verified by printing and checking cold timings in successive benchmark runs.

## Project Structure

### Documentation

```text
specs/001-tpc-h-wgpu/
├── plan.md              # This file
├── research.md          # Research findings
├── data-model.md        # Memory structures
├── quickstart.md        # Execution guide
└── contracts/           # Trait definitions
```

### Source Code

```text
crates/
└── chimera-backend-wgpu/
    └── src/
        └── lib.rs       # [MODIFY] Cache pipelines in a hashmap; load/save wgpu::PipelineCache

examples/
└── tpch_wgpu_benchmark.rs # [MODIFY] Call save_pipeline_cache() at the end of execution
```

## Verification Plan

### Automated Tests
* Run the benchmark twice:
  ```bash
  # First run (creates cache file)
  cargo run --example tpch_wgpu_benchmark --release
  
  # Second run (loads cache file, verifying reduced cold timing)
  cargo run --example tpch_wgpu_benchmark --release
  ```
