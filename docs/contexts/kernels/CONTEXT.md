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

1. Load header data from constant memory.
2. For each nonce: compute the three-layer Lotus hash (tx_layer → pow_layer → chain_layer).
3. Compare result against target.
4. If result ≤ target: atomically increment found counter and store nonce.

## Key Invariants

1. **Kernels must be kept in sync.** The OpenCL and Metal versions implement the same algorithm. Any change to hashing logic must be applied to both.
2. **Output buffer protocol is shared.** Index 0x80 stores the found count (via atomic increment). Nonces are stored at `output[NFLAG & nonce] = nonce`.
3. **Atomic operations for output.** Both kernels use `atomic_add` / `atomic_fetch_add_explicit` to avoid races on the found flag.
4. **Kernel function name is `lotus_miner`** in both implementations.

## Key Contracts

```c
// Kernel entry point (identical in both OpenCL and Metal)
kernel void lotus_miner(
    global const uint* data,        // Header data (52 uint32s = 208 bytes)
    global const uint* target,      // Mining target (8 uint32s)
    global uint* output,            // Output buffer (found count at [0x80], nonces at [NFLAG & nonce])
    uint starting_nonce             // Starting nonce for this dispatch
);
```
