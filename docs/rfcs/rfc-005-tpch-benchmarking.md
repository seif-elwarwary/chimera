# RFC-005: TPC-H Scale Factor 1 Benchmarking Plan

## Status
Approved

## Context & Motivation
Micro-benchmarks on synthetic 10M integer arrays are helpful for verification, but they do not represent real-world database workloads. To validate Chimera's viability as an embeddable analytical query accelerator, we need to benchmark it against a standard industry benchmark: **TPC-H**.

This RFC specifies the plan to run and measure Chimera's performance against the **TPC-H Scale Factor 1 (SF1)** benchmark (representing ~1GB of structured tabular data and ~6,000,000 rows in the largest table, `lineitem`).

---

## Technical Specification

### 1. Benchmark Scope & Target Queries

For Phase 1, we will target queries that are heavily bottlenecked by scan speed, selection filtering, and arithmetic projections. Specifically, we will focus on **TPC-H Query 6** and **TPC-H Query 1**.

```mermaid
graph TD
    DataGen[TPC-H SF1 Data Generator] -->|Generate CSV/Parquet| Disk[Local Storage]
    Disk -->|Read via Arrow| HostArrow[Host Arrow Record Batches]
    HostArrow -->|Dynamic FFI Import| ChimeraEngine[Chimera Engine]
    
    subgraph GPU Execution Pass
        ChimeraEngine -->|JIT Compilation| JIT[Fused Kernels]
        JIT -->|Filter & Project| VRAM[VRAM Registers]
        VRAM -->|Bit-Packed Output| HostExport[Host CPU Arrow Results]
    end
```

#### TPC-H Query 6 (Foregone Revenue Query)
Q6 is a scan/filter-heavy query with multiple range predicates. It fits perfectly into our JIT Operator Fusion model:
```sql
SELECT sum(l_extendedprice * l_discount) AS revenue
FROM lineitem
WHERE l_shipdate >= date '1994-01-01'
  AND l_shipdate < date '1994-01-01' + interval '1' year
  AND l_discount BETWEEN 0.06 - 0.01 AND 0.06 + 0.01
  AND l_quantity < 24;
```
- **Fitted Operator**: Fuses `l_shipdate`, `l_discount`, and `l_quantity` checks into a single MSL/CUDA comparison filter that writes a byte-mask, and computes `l_extendedprice * l_discount` only for rows where the mask is true.

#### TPC-H Query 1 (Pricing Summary Report)
Q1 involves scanning the massive `lineitem` table, filtering on a date check, and projecting several arithmetic columns:
```sql
SELECT 
    l_returnflag,
    l_linestatus,
    sum(l_quantity) as sum_qty,
    sum(l_extendedprice) as sum_base_price,
    sum(l_extendedprice * (1 - l_discount)) as sum_disc_price,
    sum(l_extendedprice * (1 - l_discount) * (1 + l_tax)) as sum_charge,
    ...
FROM lineitem
WHERE l_shipdate <= date '1998-12-01' - interval '90' day
GROUP BY l_returnflag, l_linestatus;
```
- **Fitted Operator**: Fuses date comparison and arithmetic operations (`l_extendedprice * (1 - l_discount) * (1 + l_tax)`) into a single pass. The subsequent aggregation (`sum` and `group by`) is completed on the host CPU in Phase 1 using the GPU's filter bitmask.

---

### 2. Schema Mapping & Table Layout

We will focus on the `lineitem` table. Its schema is mapped to Apache Arrow record batches as follows:

| TPC-H Field | SQL Type | Arrow Data Type | Physical Memory Size (SF1) |
| :--- | :--- | :--- | :--- |
| `l_quantity` | DECIMAL(15,2) | `Float64` | 48 MB |
| `l_extendedprice` | DECIMAL(15,2) | `Float64` | 48 MB |
| `l_discount` | DECIMAL(15,2) | `Float64` | 48 MB |
| `l_tax` | DECIMAL(15,2) | `Float64` | 48 MB |
| `l_shipdate` | DATE | `Date32` (days since epoch) | 24 MB |
| `l_returnflag` | CHAR(1) | `Dictionary(Int32, UTF8)` | 24 MB |
| `l_linestatus` | CHAR(1) | `Dictionary(Int32, UTF8)` | 24 MB |

---

### 3. Execution & Evaluation Metrics

We will compare Chimera's execution time against:
1. **DuckDB (CPU-only execution)** running the same query.
2. **Apache Arrow DataFusion (CPU-only Rust runtime)**.

#### Recorded Metrics
We will measure and log the following:
*   **VRAM Transfer Throughput**: Total gigabytes per second (GB/s) transferred during buffer import (checking zero-copy memory address matching on Apple Silicon).
*   **JIT Compilation Latency**: Time in milliseconds to compile the fused shader (verifying cache hits on warm runs).
*   **Total Query Latency**: Time from query submission to result delivery.
*   **Speedup Multiplier**: Ratio of CPU execution time to Chimera GPU execution time.

#### Success Criteria
- **On Unified Memory (Metal)**: Zero-copy FFI pointer mapping must be active for all non-offset column vectors. Warm execution time of TPC-H Q6 on SF1 must be `< 5ms`.
- **On Discrete Memory (CUDA)**: Pinned Host memory registration must be active. Stream overlap must yield at least a `1.5x` throughput improvement over sequential copying for out-of-core transfers.
