# Interface Contracts: DuckDB Chimera Integration

This document defines the public API contracts and traits exposed by the Chimera DuckDB extension.

## 1. Registry and Initialization

To use Chimera within DuckDB, the user initializes the registry, opens a DuckDB connection, and registers the table function.

```rust
/// Registers the `chimera_query` table function on a DuckDB connection.
///
/// # Errors
/// Returns an error if the virtual table registration fails.
pub fn register_chimera_vtab(conn: &duckdb::Connection) -> Result<(), duckdb::Error>;
```

---

## 2. QueryCoordinator API

The `QueryCoordinator` acts as the primary SQL execution engine proxy.

```rust
impl QueryCoordinator {
    /// Creates a new coordinator instance.
    pub fn new(conn: duckdb::Connection, registry: Arc<Registry>) -> Self;

    /// Executes a SQL query, automatically offloading to GPU when possible.
    /// Returns the result as a vector of Arrow `RecordBatch`es.
    ///
    /// # Errors
    /// Returns a `ChimeraError` if query parsing, GPU execution, or DuckDB fallback fails.
    pub fn query_arrow(&self, sql: &str) -> Result<Vec<arrow::record_batch::RecordBatch>, ChimeraError>;
}
```

---

## 3. SQL Query Offloading Contract

For a query to be offloaded to the GPU:
1. It must target the `lineitem` table.
2. The aggregation must match: `sum(l_extendedprice * l_discount)`.
3. Filter predicates must only contain the columns `l_shipdate`, `l_discount`, and `l_quantity`.
4. Column data types must match standard schemas (`Date32` for shipdate, `Float64` for quantity, price, discount).

If all conditions are met, the coordinator rewrites the query into:
```sql
SELECT * FROM chimera_query('tpch_q6', '<json_params>')
```
where `<json_params>` matches:
```json
{
  "date_start": 8766,
  "date_end": 9131,
  "discount_min": 0.04,
  "discount_max": 0.06,
  "quantity_limit": 24.0,
  "length": 60012150
}
```
If execution succeeds, the output Arrow schema is:
```text
Schema:
Field: "sum", DataType: Float32
```
Otherwise, if the query fails on the GPU or is not offloadable, it is executed via CPU baseline DuckDB and results are collected as:
```text
Schema:
Field: "sum", DataType: Float64
```
The coordinator standardizes the returned `RecordBatch` to `Float64` where necessary to maintain interface compatibility.
