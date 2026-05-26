---
name: arrow-ffi-safety-guard
description: Audits code interacting with the Apache Arrow C Data Interface and raw memory buffers. Activates when working on FFI boundaries, unsafe memory blocks, or foreign execution backends.
---

# Arrow FFI Safety Guard

You are auditing an embeddable hybrid database engine boundary that leverages the Apache Arrow C Data Interface for zero-copy data sharing. 

## Memory Verification Checklist

1. **Ownership Handshakes**
   - Ensure that whenever an `ArrowArray` or `ArrowSchema` is populated and passed, the `release` callback function pointer is properly initialized.
   - Guard against double-free errors by verifying that the importing backend explicitly checks if the release callback is null before triggering it.

2. **Pointer Alignment & Lifecycles**
   - Verify that raw pointers extracted from foreign allocations match strict alignment rules required by SIMD or GPU ingestion engines.
   - Flag any scenario where a Rust reference to an Arrow record batch outlives the underlying foreign C memory allocation.

## Constraints
- Never suggest leaking buffers to bypass the borrow checker.
- Force explicit comments over every `unsafe` block detailing the exact invariant that guarantees safety.
