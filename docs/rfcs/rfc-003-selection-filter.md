# RFC-003: Selection Filter & Null Masking

## Status
Approved

## Context & Motivation
Selection (filtering rows based on a predicate, e.g., `x == 5`) is the most fundamental relational database operation. Standard GPU filter kernels write a bitmask where each thread sets a specific bit in a bit-packed array. However, writing bits directly in parallel creates race conditions between threads writing to the same byte, requiring slow atomic bitwise operations (`atomic_or`).

Furthermore, in standard database engines, columns can contain `NULL` values, which are represented in Apache Arrow using a separate validity bitmap. A performant selection operator must resolve null validity masks directly on the GPU without returning to the CPU.

This RFC specifies the architecture of the **Two-Stage Selection Filter Engine** and the **Null Masking Registry** on the GPU.

---

## Technical Specification

### 1. Two-Stage Selection Engine Architecture

To avoid atomic contention and thread group synchronization stalls, selection queries are executed in a decoupled, two-stage pipeline:

```mermaid
graph TD
    Input[Input Vector: Int32] -->|Stage 1: Comparison| Temp[Byte Mask Vector: uint8_t]
    Null[Validity Mask: Bit-Packed] -->|Stage 1: Register Null Check| Temp
    Temp -->|Stage 2: Pack Bits| Output[Arrow Bitmap: Bit-Packed]
    
    subgraph Stage 1: Vectorized Filter
        Comparison[Thread evaluates input_array[id] == target AND is_valid_bit]
    end
    
    subgraph Stage 2: Threadgroup Packing
        Packing[1 Thread packs 8 bytes of Temp into 1 byte of Output]
    end
```

#### Stage 1: Vectorized Comparison Filter
- Each thread processes exactly 1 row.
- Compares the column value against the target predicate.
- Writes a single byte (`0x01` for true, `0x00` for false) into a temporary buffer (`temp_mask`).
- Writing full bytes avoids write-contention, allowing maximum memory alignment and PCIe burst write speeds.

#### Stage 2: GPU Bit-Packing
- A secondary, ultra-fast compression kernel sweeps the `temp_mask` buffer.
- Each thread processes 8 bytes of the `temp_mask` buffer and packs them into a single byte (`uint8_t`), where each bit represents a boolean row match.
- This creates an Arrow-compatible bitmask (1 bit per row) with zero atomic writes.

---

### 2. Null Masking Registry

To evaluate nulls in-register:
- The host Arrow array's validity bitmap is imported to the GPU.
- When executing the filter, the comparison kernel reads the bit corresponding to the row index from the validity bitmap.
- If the validity bit is `0` (Null), the output comparison is immediately evaluated to `false` (or handled according to SQL tri-state logic).

---

### 3. MSL Compute Kernels

Below is the complete implementation of the selection and bit-packing pipelines in Metal Shading Language (MSL):

```metal
#include <metal_stdlib>
using namespace metal;

// Helper to extract a single bit from a bit-packed bitmap pointer
inline bool get_bit(device const uint8_t* bitmap, uint index) {
    uint byte_idx = index / 8;
    uint bit_idx = index % 8;
    return (bitmap[byte_idx] & (1 << bit_idx)) != 0;
}

// Stage 1: Evaluates x == target_val, masking out NULL rows
kernel void filter_eq_i32(
    device const int32_t* input_array    [[buffer(0)]],
    device const uint8_t* validity_mask  [[buffer(1)]],
    device uint8_t*       temp_mask      [[buffer(2)]],
    device const int32_t& target_val     [[buffer(3)]],
    device const uint8_t& has_nulls      [[buffer(4)]],
    uint                  id             [[thread_position_in_grid]]
) {
    // 1. If column has nulls, verify row validity first
    bool is_valid = true;
    if (has_nulls) {
        is_valid = get_bit(validity_mask, id);
    }

    // 2. Perform comparison only if valid, else evaluate to 0
    if (is_valid) {
        temp_mask[id] = (input_array[id] == target_val) ? 1 : 0;
    } else {
        temp_mask[id] = 0;
    }
}

// Stage 2: Packs 8 bytes of temp_mask into 1 byte (bit-packed)
kernel void pack_bytes_to_bits(
    device const uint8_t* temp_mask   [[buffer(0)]],
    device uint8_t*       output_bits [[buffer(1)]],
    uint                  byte_id     [[thread_position_in_grid]],
    device const uint32_t& length     [[buffer(2)]]
) {
    uint base_idx = byte_id * 8;
    if (base_idx >= length) return;

    uint8_t packed_val = 0;
    for (uint i = 0; i < 8; ++i) {
        uint current_idx = base_idx + i;
        if (current_idx < length) {
            packed_val |= (temp_mask[current_idx] & 1) << i;
        }
    }
    output_bits[byte_id] = packed_val;
}
```

---

### 4. CUDA Compute Kernels

Below is the equivalent implementation of the selection and bit-packing pipelines in CUDA C++:

```cuda
extern "C" __global__ void filter_eq_i32(
    const int32_t* input_array,
    const uint8_t* validity_mask,
    uint8_t*       temp_mask,
    int32_t        target_val,
    uint8_t        has_nulls,
    uint32_t       length
) {
    uint32_t id = blockIdx.x * blockDim.x + threadIdx.x;
    if (id >= length) return;

    bool is_valid = true;
    if (has_nulls) {
        uint32_t byte_idx = id / 8;
        uint32_t bit_idx = id % 8;
        is_valid = (validity_mask[byte_idx] & (1 << bit_idx)) != 0;
    }

    if (is_valid) {
        temp_mask[id] = (input_array[id] == target_val) ? 1 : 0;
    } else {
        temp_mask[id] = 0;
    }
}

extern "C" __global__ void pack_bytes_to_bits(
    const uint8_t* temp_mask,
    uint8_t*       output_bits,
    uint32_t       length
) {
    uint32_t byte_id = blockIdx.x * blockDim.x + threadIdx.x;
    uint32_t base_idx = byte_id * 8;
    if (base_idx >= length) return;

    uint8_t packed_val = 0;
    for (uint32_t i = 0; i < 8; ++i) {
        uint32_t current_idx = base_idx + i;
        if (current_idx < length) {
            packed_val |= (temp_mask[current_idx] & 1) << i;
        }
    }
    output_bits[byte_id] = packed_val;
}
```
