---
name: gpu-layout-profiler
description: Analyzes analytical batch layouts, column chunk sizes, and memory-alignment strategies. Triggers when writing code that builds vectors, aligns buffers, or optimizes host-to-device data transfers.
---

# Data Layout & GPU Ingestion Profiler

## Execution Guidelines

1. **Memory Coalescing & Alignment**
   - Scan data-generation routines to ensure buffers are strictly layout-aligned for rapid SIMD processing and host-to-device DMA (Direct Memory Access) transfers.
   - Flag any structural fallback into row-oriented or fragmented configurations within performance-critical analytical pipelines.

2. **Batch & Chunk Sizing**
   - Monitor allocation patterns to ensure record batches are appropriately sized to maximize GPU warp occupancy without overwhelming onboard VRAM boundaries.
