# Chimera DuckDB Integration Constitution

## Core Principles

### I. Library-First
Every new feature must start and reside inside self-contained library boundaries (e.g., `chimera-core`).
No logic should depend on out-of-process orchestration or separate IPC mechanisms unless explicitly specified.

### II. Test-First (NON-NEGOTIABLE)
TDD is strictly mandated. Implementation plans must specify integration test designs before any logic is modified.
Verification must use deterministic test datasets (e.g. TPC-H metrics).

### III. Zero-Copy Performance
Analytical data transfers between CPU/DuckDB and GPU engines must bypass standard copying.
All structures must use the Apache Arrow C Data Interface to maintain zero-copy memory mapping on Apple Silicon and Unified Memory backends.

### IV. Fast Fallback Routing
Any query coordinator or optimizer proxy must execute routing logic within sub-millisecond ranges.
Fallback routes for unsupported queries to DuckDB CPU execution must compile and transfer control in less than 2ms.

## Quality Gates & Performance Standards

- **CI Coverage Gate**: Integration tests must cover both eligible GPU offloads and CPU fallbacks.
- **Zero Copy Check**: Buffer address verification must be instrumented in the integration test suite to assert that physical allocations are shared.

## Governance
The constitution is the supreme authority governing structural and architectural rules in this repository.
PR reviews must verify conformance with these rules. Exceptions must be documented explicitly in the feature specifications.

**Version**: 1.0.0 | **Ratified**: 2026-05-28 | **Last Amended**: 2026-05-28
