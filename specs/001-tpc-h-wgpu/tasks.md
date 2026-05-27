# Tasks: JIT Shader Compilation Optimization & Pipeline Caching

**Input**: Design documents from `/specs/001-tpc-h-wgpu/`

**Prerequisites**: [plan.md](./plan.md) (required), [spec.md](./spec.md) (required)

**Organization**: Tasks are grouped by setup and user story to enable independent implementation and testing of each phase.

## Format: `[ID] [P?] [Story] Description`

- **[P]**: Can run in parallel (different files, no dependencies)
- **[Story]**: Which user story this task belongs to (e.g., US1, US2)
- Include exact file paths in descriptions

## Phase 1: Setup (Shared Infrastructure)

**Purpose**: Project initialization and basic workspace structure

*No setup tasks required.*

---

## Phase 2: Foundational (Blocking Prerequisites)

**Purpose**: Core infrastructure that MUST be complete before ANY user story can be implemented

- [x] T001 Modify WgpuDevice struct in crates/chimera-backend-wgpu/src/lib.rs to include an in-memory compute pipeline cache hashmap and a persistent pipeline_cache field. Load target/wgpu_pipeline_cache.bin on startup if it exists.
- [x] T002 Implement save_pipeline_cache(&self) method on WgpuDevice in crates/chimera-backend-wgpu/src/lib.rs to serialize and write cache binary to target/wgpu_pipeline_cache.bin.

---

## Phase 3: User Story 1 - Local DuckDB vs. Chimera Comparative Benchmarking with JIT Caching (Priority: P1) 🎯 MVP

**Goal**: Execute benchmark, persist compiled pipelines, and verify cold latency reduction on successive runs.

**Independent Test**: Run `cargo run --example tpch_wgpu_benchmark --release` twice and verify that the second run has a much faster Cold timing.

### Implementation for User Story 1

- [x] T003 [US1] Update query execution methods in crates/chimera-backend-wgpu/src/lib.rs to fetch pipelines from the in-memory cache and use the persistent pipeline cache during compilation.
- [x] T004 [US1] Update examples/tpch_wgpu_benchmark.rs to invoke save_pipeline_cache() at the end of the benchmark run.

**Checkpoint**: Caching is integrated and pipeline cache file is generated/loaded.

---

## Phase 4: Polish & Cross-Cutting Concerns

**Purpose**: Improvements that affect multiple areas

- [x] T005 Verify execution of benchmark twice to assert that the cold latency is successfully reduced to < 50ms.

---

## Dependencies & Execution Order

### Phase Dependencies

- **Foundational (Phase 2)**: T001 and T002 must be completed first to provide caching interfaces.
- **User Story 1 (Phase 3)**: Depends on Foundational (Phase 2) completion.
- **Polish (Phase 4)**: Depends on User Story 1 completion.
