# Data Model: DuckDB Chimera Execution Engine Integration

This document defines the key entities, memory structures, and data models required to integrate DuckDB and the Chimera GPU execution engine.

## 1. ChimeraVTab

`ChimeraVTab` is the virtual table implementation registered within DuckDB to execute GPU compute shader tasks and stream the results back to DuckDB.

### Structures

```rust
/// Holds metadata and parameters parsed from SQL query arguments during binding.
/// Passed from `VTab::bind` to `VTab::func` and is read-only.
pub struct ChimeraBindData {
    /// Target query type or GPU kernel to execute (e.g., "filter_eq", "tpch_q6")
    pub query_name: String,
    
    /// Parameters parsed from the second argument (JSON format)
    pub params: QueryParams,
    
    /// The expected output columns and Arrow-compatible data types
    pub schema: arrow::datatypes::SchemaRef,
}

/// Represents the deserialized query parameters for execution routing.
#[derive(serde::Deserialize, Debug)]
pub struct QueryParams {
    pub column: Option<String>,
    pub value: Option<serde_json::Value>,
    pub date_start: Option<i32>,
    pub date_end: Option<i32>,
    pub discount_min: Option<f32>,
    pub discount_max: Option<f32>,
    pub quantity_limit: Option<f32>,
    pub length: usize,
}

/// Tracks the progress and local state of a dynamic GPU query run.
pub struct ChimeraInitData {
    /// Atomic offset tracking next row chunk index to stream
    pub offset: std::sync::atomic::AtomicUsize,
    
    /// Selected GPU device for the execution run
    pub device: std::sync::Arc<dyn chimera_backend_traits::GpuDevice>,
    
    /// Cached result of the GPU shader execution (Arrow RecordBatch)
    pub result_cache: std::sync::OnceLock<arrow::record_batch::RecordBatch>,
}
```

### State Transitions (Table Scan)

```mermaid
state_id [State Transition diagram]
[*] --> Bind : VTab::bind()
Bind --> Init : VTab::init()
Init --> ExecuteGPU : First VTab::func() call
ExecuteGPU --> SliceChunk : GPU Kernel executed; Arrow Batch cached
SliceChunk --> YieldRows : Return slice of STANDARD_VECTOR_SIZE
YieldRows --> SliceChunk : Offset < Total Rows
YieldRows --> [*] : Offset >= Total Rows
```

---

## 2. QueryCoordinator

The main coordinator structure routing incoming queries between DuckDB CPU and Chimera GPU.

### Structures

```rust
pub struct QueryCoordinator {
    /// Connection to the active in-process DuckDB database
    pub connection: duckdb::Connection,
    
    /// The global device registry for GPU discoverability
    pub registry: std::sync::Arc<chimera_core::Registry>,
}
```

---

## 3. SQL AST Rewriting Layout

When a query is analyzed:

```text
Original query:
SELECT sum(l_extendedprice * l_discount) FROM lineitem WHERE l_shipdate >= 8766 ...

Parsed AST:
Query -> Projection (sum) -> Filter (l_shipdate, l_discount, l_quantity) -> Scan (lineitem)

Rewritten Query:
SELECT * FROM chimera_query('tpch_q6', '{"date_start": 8766, ...}')
```
