# Tasks: DuckDB Chimera Execution Engine Integration

**Input**: Design documents from `/specs/002-duckdb-chimera-engine/`

**Prerequisites**: plan.md (required), spec.md (required for user stories), research.md, data-model.md, contracts/

**Organization**: Tasks are grouped by user story to enable independent implementation and testing of each story.

## Format: `[ID] [P?] [Story] Description`

- **[P]**: Can run in parallel (different files, no dependencies)
- **[Story]**: Which user story this task belongs to (e.g., US1, US2, etc.)
- Include exact file paths in descriptions

---

## Phase 1: Setup (Shared Infrastructure)

**Purpose**: Project initialization and basic structure

- [x] T001 [P] Add required dependencies (`sqlparser`, `serde`, `serde_json`, `duckdb`) to `crates/chimera-core/Cargo.toml`
- [x] T002 Register `duckdb_vtab` and `coordinator` modules in `crates/chimera-core/src/lib.rs`

---

## Phase 2: Foundational (Blocking Prerequisites)

**Purpose**: Core test harness and data mocks that all user stories depend on

- [x] T003 Setup integration test file with helper functions to generate mock TPC-H lineitem records in `crates/chimera-core/tests/duckdb_integration_test.rs`

**Checkpoint**: Foundation ready - user story implementation can now begin

---

## Phase 3: User Story 1 - Custom Table Function Bridge (Priority: P1) 🎯 MVP

**Goal**: Execute GPU shaders dynamically via the `chimera_query` table function registered on DuckDB, returning zero-copy Arrow record batches.

**Independent Test**: Register the UDTF and run direct query: `SELECT * FROM chimera_query('filter_eq', '{"column": "age", "value": 30}')` matching reference output.

### Implementation for User Story 1

- [x] T004 [P] [US1] Implement serialization structs (`QueryParams`) in `crates/chimera-core/src/duckdb_vtab.rs`
- [x] T005 [P] [US1] Define `ChimeraBindData` and `ChimeraInitData` structs in `crates/chimera-core/src/duckdb_vtab.rs`
- [x] T006 [US1] Implement base `duckdb::vtab::VTab` trait for `ChimeraVTab` in `crates/chimera-core/src/duckdb_vtab.rs`
- [x] T007 [US1] Implement `VTab::bind` parsing JSON query params and mapping output columns schema in `crates/chimera-core/src/duckdb_vtab.rs`
- [x] T008 [US1] Implement `VTab::init` to discover and select device in `crates/chimera-core/src/duckdb_vtab.rs`
- [x] T009 [US1] Implement `VTab::func` to run filter/aggregate shaders and convert Arrow arrays to DuckDB chunk output using `record_batch_to_duckdb_data_chunk` in `crates/chimera-core/src/duckdb_vtab.rs`
- [x] T010 [US1] Implement `register_chimera_vtab` on `duckdb::Connection` in `crates/chimera-core/src/duckdb_vtab.rs`
- [x] T011 [US1] Create integration tests validating direct UDTF query execution and Arrow data extraction in `crates/chimera-core/tests/duckdb_integration_test.rs`

**Checkpoint**: At this point, User Story 1 (UDTF bridge) is fully functional and testable.

---

## Phase 4: User Story 2 - Query Execution Coordinator Proxy (Priority: P2)

**Goal**: Transparent query optimization and offloading proxy intercepting standard SQL queries.

**Independent Test**: Send Q6 SQL query to `QueryCoordinator::query_arrow` and assert that it offloads execution to the GPU; send unsupported queries and assert CPU execution path.

### Implementation for User Story 2

- [x] T012 [P] [US2] Implement `QueryCoordinator` structure and constructor in `crates/chimera-core/src/coordinator.rs`
- [x] T013 [US2] Integrate `sqlparser` to parse query statement and evaluate GPU eligibility criteria in `crates/chimera-core/src/coordinator.rs`
- [x] T014 [US2] Rewrite query AST to transform supported projection/filters into `chimera_query` UDTF SQL call in `crates/chimera-core/src/coordinator.rs`
- [x] T015 [US2] Implement `QueryCoordinator::query_arrow` to execute rewritten queries or fallback to CPU execution in `crates/chimera-core/src/coordinator.rs`
- [x] T016 [US2] Create integration tests verifying query coordination, AST rewriting, and graceful CPU fallback in `crates/chimera-core/tests/duckdb_integration_test.rs`

**Checkpoint**: User Stories 1 and 2 are fully integrated and functional.

---

## Phase 5: Polish & Cross-Cutting Concerns

**Purpose**: Optimizations, documentation, and validation checks

- [x] T017 Optimize GPU pipeline cache warm-up step to minimize connection init latency in `crates/chimera-backend-wgpu/src/lib.rs`
- [x] T018 Refine error messages and fallback logic during GPU memory constraints in `crates/chimera-core/src/duckdb_vtab.rs`
- [x] T019 Run validation examples specified in `specs/002-duckdb-chimera-engine/quickstart.md`
- [x] T020 [P] Create the implementation walkthrough documentation in `specs/002-duckdb-chimera-engine/walkthrough.md`
- [x] T021 [US1] Add assertions in `crates/chimera-core/tests/duckdb_integration_test.rs` validating that DuckDB Arrow-exposed buffer addresses match physical GPU mapped memory addresses (zero-copy verification)

---

## Dependencies & Execution Order

### Phase Dependencies

- **Setup (Phase 1)**: No dependencies - can start immediately.
- **Foundational (Phase 2)**: Depends on Setup completion - blocks user story development.
- **User Stories (Phases 3 & 4)**: Depend on Foundational completion. US2 can start after US1 is functional.
- **Polish (Phase 5)**: Depends on all user stories completion.

### Parallel Opportunities

- T001 and T002 can run in parallel.
- T004 and T005 can run in parallel.
- T012 (QueryCoordinator scaffold) can run in parallel with US1 implementation tasks (T006-T010) as it depends only on interface structures.

---

## Implementation Strategy

### MVP First (User Story 1 Only)

1. Complete Setup and Foundational tasks (T001-T003).
2. Complete UDTF Bridge tasks (T004-T010).
3. Validate by running integration tests (T011) to assert that custom virtual tables can successfully load and yield Arrow records.

### Incremental Delivery

1. Foundation ready.
2. Add UDTF Bridge (User Story 1) -> Test independently (T011).
3. Add Query Coordinator AST Rewrite and routing (User Story 2) -> Verify transparent offload and fallback (T016).
4. Run full suite and polish (T017-T020).
