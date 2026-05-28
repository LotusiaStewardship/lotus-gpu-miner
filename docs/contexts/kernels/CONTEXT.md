# Context: GPU Kernels

**Module path:** `kernels/` (project root)

## Boundary

**Inside:** GPU compute shaders implementing the Lotus mining algorithm.
**Outside:** The backends load these files at initialization; changes here require updating both OpenCL and Metal versions identically.

## Files

| File | Platform | Language | Purpose |
|------|----------|----------|---------|
| `lotus_og.cl` | Linux/Windows | OpenCL C | Primary mining kernel (OpenCL) |
| `lotus_macos.metal` | macOS | Metal Shading Language | Primary mining kernel (Metal) |
| `poclbm120327.cl` | Any | OpenCL C | Legacy kernel (unused? preserved from original codebase) |

## Kernel Algorithm

Both `lotus_og.cl` and `lotus_macos.metal` implement the identical algorithm:

1. Load the partial header (84 bytes: header[0..52] + SHA256(header[52..])) from buffer memory.
2. For each nonce: compute the three-layer Lotus hash (pow_layer → chain_layer).
3. Apply the `hash[7] == 0` pre-filter (~1/2³² probability per hash).
4. If the pre-filter passes: atomically increment found counter and store nonce.

CPU-side code (`find_nonce`, `poll_results`) re-verifies every GPU candidate against
the network or share target using `lotus_hash()` before accepting or submitting it.
The kernel is only a pre-filter — no correctness risk from false positives.

## Key Invariants

1. **Kernels must be kept in sync.** The OpenCL and Metal versions implement the same algorithm. Any change to hashing logic must be applied to both.
2. **Output buffer protocol is shared.** Index 0x80 stores the found count (via atomic increment). Nonces are stored at `output[NFLAG & nonce] = nonce`.
3. **Atomic operations for output.** Both kernels use `atomic_add` / `atomic_fetch_add_explicit` to avoid races on the found flag.
4. **Kernel function name is `search`** in both implementations.

## Key Contracts

```c
// OpenCL kernel entry point
__kernel void search(
    const uint offset,                  // Starting nonce offset (from nonce_idx * num_nonces_per_search)
    __global uint *partial_header,      // Partial header (21 uint32s = 84 bytes: header[0..52] + SHA256(header[52..]))
    __global uint *output              // Output buffer (found count at [0x80], nonces at [NFLAG & nonce])
);

// Metal kernel entry point (identical algorithm, GPU thread position via buffer indexing)
kernel void search(
    const device uint& offset [[buffer(0)]],
    const device uint* partial_header [[buffer(1)]],
    device uint* output [[buffer(2)]]
);
```
