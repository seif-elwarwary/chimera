# RFC-004: Fast Verification Examples Specification

## Status
Approved

## Context & Motivation
Testing complex GPU execution pipelines in continuous integration (CI) can be slow, fragile, and difficult to debug. To maintain development speed, we need a set of lightweight, single-purpose verification examples that execute in seconds. These examples will act as integration smoke tests to validate memory safety, alignment mechanics, JIT caching correctness, and throughput bounds.

---

## Technical Specification

We will implement four core examples inside the `examples/` directory of the workspace:

```mermaid
graph TD
    A[Test Suite Run] --> B[examples/zero_copy_perf]
    A --> C[examples/alignment_fallback]
    A --> D[examples/jit_cache_validator]
    A --> E[examples/stream_overlap_stub]

    B -->|Check| M1[Unified Shared Memory / zero copies]
    C -->|Check| M2[Alignment Checks & Copy Offloads]
    D -->|Check| M3[Session & Disk Cache Hit/Miss Latencies]
    E -->|Check| M4[Double Buffer Pipeline Simulation]
```

---

### Example 1: Zero-Copy Performance & Correctness (`examples/zero_copy_perf.rs`)
- **Objective**: Verify that unified memory on Apple Silicon results in true zero-copy allocations and that query execution meets our success metrics (< 10ms for 10,000,000 rows).
- **Setup**:
  1. Generate an Arrow primitive array (`PrimitiveArray<Int32Type>`) containing 10,000,000 integers.
  2. Instantiate a `MetalDevice` or the best discovered GPU device.
  3. Import the Arrow array via `.import_array()`.
  4. Perform selection filter equality scan.
  5. Read the resulting Arrow bit-packed bitmap back to the host CPU.
- **Verification Assertions**:
  - Assert that the pointer address passed to the GPU matches the host memory address (confirming 0 copy cycles).
  - Assert that selection bitmask matches a baseline CPU filter run element-for-element.
  - Record and display time taken (target: `< 10ms` for warm runs).

---

### Example 2: Alignment Fallback Correctness (`examples/alignment_fallback.rs`)
- **Objective**: Verify that non-aligned host memory arrays (e.g. sub-slices of Arrow buffers) are safely detected and copied into page-aligned buffers without memory faults or crashes.
- **Setup**:
  1. Create a large page-aligned Arrow vector.
  2. Create a sub-slice starting at an odd offset (e.g., offset of 7 bytes, which breaks the 4096-byte alignment rule).
  3. Attempt to import this sub-sliced array.
- **Verification Assertions**:
  - Assert that the pointer is detected as non-aligned.
  - Assert that the fallback path allocates a new page-aligned buffer and copies data.
  - Run the filter and assert correctness of the results.

---

### Example 3: JIT Cache Validator (`examples/jit_cache_validator.rs`)
- **Objective**: Verify that the dynamic shader generator compiles JIT code only once, successfully loading compiled pipeline states from the in-memory cache and persistent disk cache on subsequent runs.
- **Setup**:
  1. Initialize the GPU device.
  2. Run a query plan that generates dynamic MSL/CUDA shader code.
  3. Run the exact same query plan a second time.
  4. Restart the runtime mock, pointing to the same disk cache directory, and run the query a third time.
- **Verification Assertions**:
  - Run 1 (Cold): Verify it triggers JIT compilation (measured compiler latency ~1-3ms).
  - Run 2 (Warm In-Memory): Verify compilation latency is `0.0ms` (cached hit).
  - Run 3 (Warm Disk): Verify compilation latency is `< 0.2ms` (persistent disk cache load).

---

### Example 4: Double-Buffered Stream Overlap Stub (`examples/stream_overlap_stub.rs`)
- **Objective**: Simulate and test the Discrete PCIe out-of-core pipeline's stream overlap logic (overlapping Host-to-Device transfer on Stream A with Compute execution on Stream B).
- **Setup**:
  1. Emulate a discrete memory transfer pipeline.
  2. Break a large 10,000,000-row array into 10 sequential chunks (1,000,000 rows each).
  3. Async queue chunk $i$ transfer while chunk $i-1$ is executing.
- **Verification Assertions**:
  - Assert that execution streams are scheduled concurrently without blocking the host thread.
  - Verify that the total runtime is less than the sum of sequential transfer + compute times, indicating successful overlap.
