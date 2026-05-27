# Feature Specification: Local DuckDB Integration and Comparative Benchmark

**Feature Branch**: `001-tpc-h-wgpu`

**Created**: 2026-05-27

**Status**: Draft

**Input**: User description: "I want u to get duck db numbers from real running of these sql queries on duck db locally on this machine then compare the numbers, run each benchmark 5 times and get the average and std, also we should have cold, and warm numbers for each workload and for each tpc h query"

## User Scenarios & Testing *(mandatory)*

### User Story 1 - Local DuckDB vs. Chimera Comparative Benchmarking (Priority: P1)

As a database performance engineer, I want to execute the TPC-H Q6 benchmark 5 times on both local DuckDB and Chimera (WebGPU and CPU scalar) to calculate averages, standard deviations, and cold/warm execution metrics.

**Why this priority**: Highly critical for scientific verification of GPU database acceleration claims against a real state-of-the-art CPU baseline.

**Independent Test**: Can be verified by running `cargo run --example tpch_wgpu_benchmark --release` which will print the cold timings, warm timings, average, and standard deviation for DuckDB, Chimera GPU, and Chimera CPU.

**Acceptance Scenarios**:

### Acceptance Scenarios:

1. **Given** 60,012,150 lineitem rows generated in-memory, **When** executing the benchmark runner, **Then** it must run the Q6 query 5 times on DuckDB, Chimera GPU, and Chimera CPU reference.
2. **Given** the 5 runs, **When** aggregating results, **Then** it must output the exact Cold Run duration and the average + standard deviation of the remaining 4 Warm Runs for all three engines.

---

### Edge Cases

- **DuckDB Insertion Overhead**: Inserting 60 million rows into DuckDB can take time. The upload/ingestion phase must be measured separately from actual query execution times.

## Requirements *(mandatory)*

### Functional Requirements

- **FR-001**: Add the `duckdb` crate to Cargo dependencies in the root project.
- **FR-002**: Initialize an in-memory DuckDB database and insert the 60M lineitem rows from Arrow vectors.
- **FR-003**: Execute Q6 query on DuckDB 5 times, recording the cold latency (run 1) and warm latencies (runs 2-5).
- **FR-004**: Execute Q6 query on Chimera GPU 5 times, recording cold and warm latencies.
- **FR-005**: Execute Q6 query on CPU reference 5 times, recording cold and warm latencies.
- **FR-006**: Calculate the average and standard deviation (std) for warm runs of all three backends.
- **FR-007**: Print a structured comparison table containing Cold, Warm (Avg), and Std dev for all backends.
- **FR-008**: Implement Rust-level in-memory compute pipeline caching inside `WgpuDevice` to prevent compiling the shader module and creating the pipeline layout on every query.
- **FR-009**: Implement disk-persistent pipeline caching using `wgpu::PipelineCache` to save and load serialized shader caches to/from a local cache file (e.g., `target/wgpu_pipeline_cache.bin`).

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: The runner outputs the detailed average and standard deviation of 5 runs matching correct calculations.
- **SC-002**: DuckDB queries run successfully and return correct results matching Chimera's sums.
- **SC-003**: The first query execution (Cold Run) latency is significantly reduced (down from ~400ms to < 50ms) on subsequent runs when loading the serialized pipeline cache from disk.
