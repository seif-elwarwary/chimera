# **Chimera Strategic Roadmap**

This document outlines the 12-month evolutionary roadmap for **Chimera**, a high-performance, multi-backend, hardware-specialized GPU database engine built in Rust.

The strategy focuses on **Phased Specialization**: achieving universal execution across mobile, browser, and desktop platforms on Day 1 using a standard WebGPU/WASM baseline, and sequentially replacing hot paths with native CUDA (Nvidia) and Metal (Apple Silicon) engines.

## **Roadmap Overview**

| Phase | Focus | Timeline   |
| :---- | :---- | :---- |
| **Phase 1** | The Foundry & Zero-Copy Bridge | Months 1–2 |
| **Phase 2** | Vectorized Relational Elements | Months 3–5 |
| **Phase 3** | Complex State & Parallel Primitives | Months 6–8 |
| **Phase 4** | The Substrait Control Plane | Months 8–9 |
| **Phase 5** | Ecosystem & Integration Hooks | Months 9–10 |
| **Phase 6** | Cloud Storage, Edge Synchronizers, & Security | Months 11–12 |

## **Phase 1: The Foundry & Zero-Copy Bridge (Months 1–2)**

**Objective:** Establish the Cargo workspace, complete the Hardware Abstraction Layer (HAL) traits, and demonstrate zero-copy data routing from CPU to GPU.

* Formalize GpuDevice and GpuBuffer traits to support unified and discrete memory layouts.  
* Build the native Apple Metal (chimera-backend-metal) baseline to leverage zero-copy shared pointers (MTLResourceStorageModeShared).  
* Implement a vectorized element-wise comparison filter (==, \>, \<) for standard Int32 and Float64 arrays on the GPU.  
* Verify throughput bounds using an integration example processing 10,000,000 rows in under 10 milliseconds.

**Success Metric:** 0% memory copies on unified memory architectures when passing Apache Arrow buffers down to Metal compute encoders.

## **Phase 2: Vectorized Relational Elements (Months 3–5)**

**Objective:** Expand GPU capabilities to cover standard projection, selection, and math primitives across all target backends.

* **Cross-Platform Baseline:** Write and compile portable WGSL shaders via chimera-backend-wgpu to bring Chimera onto WASM/browser and mobile Android (Adreno) environments.  
* **Arithmetic Vector Engine:** Build GPU projection kernels for basic math operators (+, \-, \*, /) with automatic SIMD lanes.  
* **Null-Value Masking:** Implement bit-packed null mask registers inside compute shaders to resolve null states directly on the GPU thread block without CPU intervention.  
* **Multi-Type Support:** Add support for Date, Timestamp, and dictionary-encoded string lookups.

**Success Metric:** Run the complete analytical filter suite across Chrome WebGPU, Apple Metal, and Vulkan backends without modifying the query orchestrator.

## **Phase 3: Complex State & Parallel Primitives (Months 6–8)**

**Objective:** Break past simple single-pass kernels and implement multi-pass, stateful algorithms essential for sorting, grouping, and joining.

* **Parallel Radix Sort:** Design a multi-pass, high-occupancy parallel Radix Sort on the GPU utilizing local threadgroup memory offsets and warp prefix scans.  
* **Lock-Free Hash Tables:** Construct a hardware-level hash map using atomic operations to perform high-speed aggregations and equi-joins directly in VRAM.  
* **Asynchronous Spilling Engine:** Implement discrete device out-of-core memory streaming for Nvidia (using CUDA streams and virtual memory management in cudarc) to gracefully spill large tables to disk without choking the host PCIe bus.

**Success Metric:** Perform a 100-million-row GPU Hash Join completely in parallel on hardware without CPU intervention.

## **Phase 4: The Substrait Control Plane (Months 8–9)**

**Objective:** Transform Chimera from a library of execution kernels into a structured physical query graph execution engine.

* Integrate the substrait protobuf parsing suite inside chimera-core.  
* Write a physical plan compilation compiler that translates a serialized Substrait DAG directly into sequential GPU pipeline batches.  
* **Kernel Fusion:** On-the-fly consolidation of adjacent physical operators (e.g., merging a Filter and a Projection) into a single JIT-compiled shader kernel, eliminating redundant VRAM writes.

**Success Metric:** Successfully consume and execute a complex, nested Substrait analytical physical plan emitted from a third-party framework (such as Apache Arrow DataFusion).

## **Phase 5: Ecosystem & Integration Hooks (Months 9–10)**

**Objective:** Connect Chimera to upstream transactional and analytical databases to act as an embeddable query accelerator.

* **DuckDB Extension:** Implement the dynamic C++ to Rust FFI wrapper allowing Chimera to compile as a loadable DuckDB extension.  
* **Apache Arrow DataFusion Provider:** Provide a custom ExecutionPlan structure to offload physical execution trees straight to local system GPUs.  
* **WASM Client-Side Binding:** Create native npm package bindings for browser runtimes, enabling local browser-based database analytical processing.

**Success Metric:** Execute a SQL statement in a standard DuckDB CLI, offloading the physical scan and compute phases to Chimera with 0% serialization overhead.

## **Phase 6: Cloud Storage, Edge Synchronizers, & Security (Months 11–12)**

**Objective:** Secure, package, and optimize Chimera for edge devices and distributed analytical setups.

* **Zero-Copy Cloud Scans:** Optimize Parquet file parsers to directly stream compressed disk bytes to GPU memory via DirectStorage or nvme-direct wrappers.  
* **Collaborative Shared State:** Offer shared memory synchronization to allow multiple local in-memory engines to read the same persistent GPU buffers securely.  
* **Enterprise-Grade Encryption:** Incorporate on-the-fly AES decryption of stored columns inside GPU compute kernels.

**Success Metric:** Read, decrypt, parse, and analyze an encrypted Parquet file directly from local NVMe storage using the GPU without materializing unencrypted columns on host CPU RAM.