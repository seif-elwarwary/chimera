# Research: DuckDB Chimera Execution Engine Integration

This document outlines the research and design decisions made for integrating Chimera as a physical coprocessor / execution engine for DuckDB using Rust.

## 1. DuckDB User-Defined Table Functions (UDTF)

### Decision
We will implement a custom virtual table connector `ChimeraVTab` implementing the `duckdb::vtab::VTab` trait. We will register a single table function `chimera_query(query_name, params)` where:
- `query_name` is a string (e.g. `'filter_eq'` or `'tpch_q6'`)
- `params` is a JSON-serialized configuration string containing columns, filter values, and sizes.

### Rationale
- **Extensibility**: Adding new GPU-accelerated operations (e.g. joins, group-by) will not require registering new UDTFs. The generic table function dynamically delegates execution based on the JSON configuration.
- **FFI Boundary**: Passing a single JSON string simplifies the parameter passing across the Rust-to-C FFI boundary of DuckDB.

### Alternatives Considered
- **Separate UDTF for each kernel**: (e.g. `chimera_filter_eq(col, val)`, `chimera_tpch_q6(...)`). This would make the SQL schema more rigid but would require modifying the extension setup and schema registration every time we add a new compute pipeline.
- **Dynamic Table creation**: Intercepting and creating actual DuckDB tables. This incurs metadata catalog lock overheads and is not suitable for high-performance query execution.

---

## 2. Zero-Copy Arrow Integration

### Decision
Use the `duckdb` crate's `vtab-arrow` feature. Inside `ChimeraVTab::func`, the GPU buffer is mapped back to host memory (or directly accessed via Unified Memory), wrapped into an Apache Arrow `RecordBatch`, and stream-converted to DuckDB's `DataChunkHandle` using `duckdb::vtab::arrow::record_batch_to_duckdb_data_chunk`.

### Rationale
- **Vector Slicing**: DuckDB's execution engine pulls data in chunks of `STANDARD_VECTOR_SIZE` (typically 2048 rows). Slicing the Arrow `RecordBatch` using `RecordBatch::slice` is a zero-copy operation.
- **Standardized Bridge**: Using `record_batch_to_duckdb_data_chunk` ensures that any data type conversions follow the official `duckdb-rs` FFI mappings, avoiding custom unsafe alignment/pointer errors.

### Alternatives Considered
- **Direct Pointer FFI Passing**: Bypassing `DataChunkHandle` and casting raw GPU memory pointers to DuckDB vectors. This is highly unsafe, depends on internal DuckDB memory layout assumptions, and fails if the OS does not support direct page-aligned GPU-to-CPU pointer casting.

---

## 3. Query Coordinator Parser

### Decision
Implement `QueryCoordinator` wrapping `duckdb::Connection`. It will use the `sqlparser` crate to parse SQL queries.
- For supported queries (e.g., TPC-H Q6 aggregates and selection), it parses the AST, extracts parameters (filters, column projections), and transforms the query to run on the `ChimeraVTab`.
- For unsupported queries, it transparently passes the raw SQL to the underlying DuckDB connection.

### Rationale
- **Safety**: Robust AST-based inspection prevents incorrect offloading of queries that look like Q6 but contain unsupported features (e.g., complex window functions, unsupported subqueries).
- **Usability**: Client applications query a single unified coordinator API without needing to know which operators are GPU-accelerated.

### Alternatives Considered
- **Regex Query Matching**: Fast but highly fragile. Simple syntax variations (e.g., spacing, casing, order of WHERE clauses) would bypass acceleration or cause incorrect parsing.
