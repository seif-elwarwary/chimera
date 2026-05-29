# Implementation Plan: DuckDB Chimera Execution Engine Integration

**Branch**: `002-duckdb-chimera-engine` | **Date**: 2026-05-28 | **Spec**: [spec.md](./spec.md)

**Input**: Feature specification from `/specs/002-duckdb-chimera-engine/spec.md`

## Summary

Implement the first physical operator coprocessor bridge between DuckDB and the Chimera GPU engine. This is accomplished by implementing a custom table function (`chimera_query`) using DuckDB's Virtual Table (`VTab`) trait, streaming outputs zero-copy to DuckDB via Apache Arrow. A wrapper `QueryCoordinator` intercepts SQL statements, compiles/translates query filters to Chimera shader parameters, and transparently falls back to CPU-based DuckDB for unsupported queries.

## Technical Context

**Language/Version**: Rust 2024 edition

**Primary Dependencies**: `duckdb` (with `vtab` and `vtab-arrow` features enabled), `arrow` (workspace dependency), `sqlparser`, `serde`, `serde_json`

**Storage**: None (in-process computational offloading)

**Testing**: A new integration test in `crates/chimera-core/tests/duckdb_integration_test.rs` and verification via custom Rust example or benchmark.

**Target Platform**: Portable GPU acceleration (WebGPU / Vulkan / Metal) with Unified Memory target.

**Project Type**: Library & Extension wrapper

**Performance Goals**: Sub-millisecond coordinator routing overhead (< 2ms fallback), zero-copy Arrow data transfers between GPU buffer mapping and DuckDB.

## Constitution Check

*GATE: Must pass before Phase 0 research. Re-check after Phase 1 design.*

- **Library-First**: Complied with. The integration is built entirely inside the `chimera-core` crate library boundaries, independent of separate servers or IPC.
- **Test-First**: Complied with. Integration test assertions are defined prior to implementation, validating routing and correct query outputs.

## Project Structure

### Documentation (this feature)

```text
specs/002-duckdb-chimera-engine/
├── plan.md              # This file
├── research.md          # Research findings
├── data-model.md        # Data models and structs
├── quickstart.md        # Code examples and usage
├── contracts/
│   └── integration.md   # Public API interface contracts
└── tasks.md             # Task checklist (Phase 2 output)
```

### Source Code

```text
crates/
└── chimera-core/
    ├── Cargo.toml       # [MODIFY] Add sqlparser, serde, serde_json
    └── src/
        ├── lib.rs       # [MODIFY] Register new modules
        ├── duckdb_vtab.rs # [NEW] Custom VTab implementation (ChimeraVTab)
        └── coordinator.rs # [NEW] QueryCoordinator implementation
```

## Proposed Changes

### chimera-core

Modify `Cargo.toml` and implement the virtual table and coordinator modules.

#### [MODIFY] [Cargo.toml](file:///Users/seif/_pc/chimera/crates/chimera-core/Cargo.toml)
- Add dependencies: `sqlparser = "0.49"`, `serde = { version = "1.0", features = ["derive"] }`, `serde_json = "1.0"`, `duckdb = { workspace = true, features = ["vtab", "vtab-arrow"] }`

#### [MODIFY] [lib.rs](file:///Users/seif/_pc/chimera/crates/chimera-core/src/lib.rs)
- Register `duckdb_vtab` and `coordinator` modules.
- Expose the registration function and `QueryCoordinator`.

#### [NEW] [duckdb_vtab.rs](file:///Users/seif/_pc/chimera/crates/chimera-core/src/duckdb_vtab.rs)
- Implement `duckdb::vtab::VTab` trait for `ChimeraVTab`.
- Parse the SQL query type and parameters JSON in `bind`.
- In `func`, retrieve/compile the matching compute shader on the selected GPU device, execute the shader, build Arrow `RecordBatch`, and stream to DuckDB using `record_batch_to_duckdb_data_chunk`.

#### [NEW] [coordinator.rs](file:///Users/seif/_pc/chimera/crates/chimera-core/src/coordinator.rs)
- Implement `QueryCoordinator` to wrap `duckdb::Connection`.
- Implement `sqlparser` to analyze SQL queries, checking if the query is a GPU-eligible TPC-H Q6 pattern.
- Transform and route GPU-eligible queries to the `chimera_query` table function, and execute others natively on the CPU.

## Verification Plan

### Automated Tests
- Create `crates/chimera-core/tests/duckdb_integration_test.rs` asserting:
  1. `chimera_query` successfully registers on a connection.
  2. Executing query coordinator with Q6-style SQL offloads scan and aggregates values matching native CPU reference.
  3. Non-eligible queries fallback to CPU.
- Execute with:
  ```bash
  cargo test -p chimera-core
  ```

### Manual Verification
- Verify routing speed and execution using:
  ```bash
  cargo run --example tpch_wgpu_benchmark --release
  ```
