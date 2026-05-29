# Quickstart: DuckDB Chimera Execution Engine

This guide walks you through registering the Chimera GPU virtual table and using the Query Coordinator to transparently run queries on the GPU.

## Prerequisites

Ensure you have a system with a supported GPU backend (WebGPU/wgpu).

## 1. Using Query Coordinator in Rust

```rust
use std::sync::Arc;
use chimera_core::Registry;
use chimera_core::duckdb_integration::{register_chimera_vtab, QueryCoordinator};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // 1. Initialize GPU Registry
    let registry = Arc::new(Registry::new().await);
    
    // 2. Open an in-memory DuckDB Connection
    let conn = duckdb::Connection::open_in_memory()?;
    
    // 3. Register Chimera Virtual Table
    register_chimera_vtab(&conn)?;
    
    // 4. Load or append some mock data to local DuckDB table "lineitem"
    // (See examples/tpch_wgpu_benchmark.rs for detail)
    
    // 5. Wrap connection in the QueryCoordinator
    let coordinator = QueryCoordinator::new(conn, registry);
    
    // 6. Query through the coordinator
    let sql = "
        SELECT sum(l_extendedprice * l_discount)
        FROM lineitem
        WHERE l_shipdate >= 8766
          AND l_shipdate < 9131
          AND l_discount >= 0.04
          AND l_discount <= 0.06
          AND l_quantity < 24.0
    ";
    
    // This will parse the query, detect that it can be GPU-accelerated,
    // execute the wgpu shader, and return the aggregated results.
    let results = coordinator.query_arrow(sql)?;
    
    for batch in results {
        println!("Result Batch: {:?}", batch);
    }
    
    Ok(())
}
```

## 2. Dynamic Table Query (Manual offloading)

You can query the table function directly via SQL using:

```sql
SELECT * FROM chimera_query(
    'tpch_q6',
    '{"date_start": 8766, "date_end": 9131, "discount_min": 0.04, "discount_max": 0.06, "quantity_limit": 24.0, "length": 60012150}'
);
```
