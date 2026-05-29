# Feature Specification: DuckDB Chimera Execution Engine Integration

**Feature Branch**: `002-duckdb-chimera-engine`

**Created**: 2026-05-28

**Status**: Draft

**Input**: User description: "make chimera the execution engine of duckdb"

## User Scenarios & Testing *(mandatory)*

### User Story 1 - Custom Table Function Bridge (Priority: P1) 🎯 MVP

As an analytics developer, I want to execute specialized analytical queries on the GPU by querying a DuckDB User-Defined Table Function (UDTF) like `chimera_query(query_name, params)`, which offloads filter/aggregation workloads to Chimera and returns the results zero-copy as an Arrow-compatible table.

**Why this priority**: Core integration mechanism. Exposes Chimera's high-performance GPU execution directly to DuckDB's SQL frontend with zero-copy memory transfers.

**Independent Test**: Can be verified by running a Rust binary that registers a custom UDTF in DuckDB, queries it with filter parameters, and asserts that the returned rows match the expected GPU-computed output.

**Acceptance Scenarios**:
1. **Given** a DuckDB connection initialized with Chimera backend registered, **When** executing `SELECT * FROM chimera_query('filter_eq', '{"column": "age", "value": 30}')`, **Then** the scan and filter operation must be run on the selected GPU device and the resulting bitpacked mask returned as an Arrow virtual table.
2. **Given** GPU-computed results, **When** DuckDB consumes them, **Then** data transfer must be zero-copy via the Arrow C Data interface with no memory allocation/serialization overhead.

---

### User Story 2 - Query Execution Coordinator Proxy (Priority: P2)

As a database administrator, I want to query a single unified interface that automatically inspects SQL statements, detects plans that can be accelerated (e.g., TPC-H Q6), translates them to Chimera GPU tasks, and transparently falls back to DuckDB for unsupported operations.

**Why this priority**: High usability improvement. Hides the complexity of choosing backends from the end-user, making GPU offloading transparent.

**Independent Test**: Can be verified by submitting various queries (some supported, some unsupported) to the Chimera Query Coordinator and asserting that GPU-eligible queries compile and run on the GPU while others run successfully on DuckDB CPU.

**Acceptance Scenarios**:
1. **Given** a SQL query containing a TPC-H Q6 filter pattern, **When** submitted to the coordinator, **Then** it must parse the query, route the execution to Chimera GPU, and return the aggregated sum.
2. **Given** a SQL query containing complex joins or unsupported functions, **When** submitted to the coordinator, **Then** it must gracefully delegate the entire execution to the CPU-based DuckDB engine.

---

### Edge Cases

- **Unsupported Types and Operations**: If the coordinator detects columns or filter types not currently implemented on the GPU, it must fall back to CPU execution without throwing errors.
- **Empty Query Results**: When filters match zero records, the GPU kernels must return an empty Arrow record batch, and DuckDB must handle the empty stream gracefully.

## Requirements *(mandatory)*

### Functional Requirements

- **FR-001**: Enable the `vtab` and `vtab-arrow` (or equivalent Arrow-supporting virtual table) features in the `duckdb` crate dependencies.
- **FR-002**: Implement a custom virtual table struct `ChimeraVTab` in `crates/chimera-core` that implements the DuckDB virtual table trait (`VTab`).
- **FR-003**: The `ChimeraVTab` must receive execution parameters, select the best GPU device from the registry, execute the target compute shader, and yield Arrow record batches using the zero-copy Arrow C Data Interface.
- **FR-004**: Implement a `QueryCoordinator` structure that parses SQL queries, checks if they match supported Chimera patterns (e.g., Q6 predicates), and runs them on the GPU when possible.
- **FR-005**: Provide helper methods to register the `chimera_query` table function on a standard DuckDB connection.

### Key Entities

- **ChimeraVTab**: Represents the virtual table connector registered in DuckDB.
- **QueryCoordinator**: The routing engine that intercepts, analyzes, and executes SQL queries.

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: The virtual table function `chimera_query` compiles and successfully registers on a DuckDB connection.
- **SC-002**: A query offloaded to Chimera via DuckDB returns correct results matching CPU references.
- **SC-003**: The query coordinator falls back to DuckDB's native engine in < 2ms if a query is not GPU-accelerated.
- **SC-004**: Data transfer between DuckDB and the GPU uses zero-copy memory mapping on Unified Memory backends, resulting in 0% CPU-to-GPU data serialization overhead.

## Assumptions

- DuckDB is used as the SQL frontend and metadata coordinator, and Chimera acts strictly as a physical operator co-processor.
- We assume that the host environment has unified memory or page-locked memory access enabled for zero-copy operations on macOS/Apple Silicon.
