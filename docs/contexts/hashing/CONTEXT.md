# Context: Hashing

**Module path:** `lotus-miner-lib/src/sha256.rs`

## Boundary

**Inside:** The single `lotus_hash()` function — the Lotus-specific PoW hash.
**Outside:** All other contexts import `lotus_hash`; no context reaches into this module.

## Dependencies

| Dependency | Direction | Why |
|-----------|-----------|-----|
| `sha2` crate | External | SHA-256 implementation |
| `hex_literal` | Dev only | Test vector hex |
| GPU kernels | Conceptual | The kernels implement the same algorithm in OpenCL/Metal |

## Module Structure

```
sha256.rs
├── lotus_hash(header: &[u8; 160]) -> [u8; 32]     — The main function
└── test_lotus_hash                                  — Unit test with known vector
```

## Hash Algorithm

The Lotus hash is a three-layer SHA-256 construction:

```
TX_LAYER   = SHA256(header[52..])           // hash of tx-related portion
POW_LAYER  = SHA256(header[32..52] || TX_LAYER)  // mix of prev_output + tx_hash
CHAIN_LAYER = SHA256(header[..32] || POW_LAYER)  // final: prev_hash + pow_hash
result     = CHAIN_LAYER
```

Output: 32 bytes (SHA-256 digest). The full 160-byte header is consumed:
- `header[0..32]` — previous block hash (chain layer input)
- `header[32..52]` — previous output data (pow layer input)
- `header[52..160]` — transaction data (tx layer input)

## Key Invariants

1. **Input must be exactly 160 bytes.** The function signature enforces this via `[u8; 160]`.
2. **No mutability.** The function is pure — no side effects, no state.
3. **GPU kernels implement the identical algorithm.** The Metal (`lotus_macos.metal`) and OpenCL (`lotus_og.cl`) kernels replicate this three-layer SHA-256 in GPU code.

## Key Contracts

```rust
pub fn lotus_hash(header: &[u8; 160]) -> [u8; 32];
```

## Verification

The test vector in `sha256.rs` verifies against a known header and expected hash:

```
header (first 20 bytes hex): 00000000...934755...89539a
expected hash (reversed):    000000006275dc5039da85620773f3223d629759495f80b49a381d79cae77c11
```

## Open Questions

- Is this algorithm documented anywhere outside the code? Is it specific to Lotus Network's chain?
- The `hex_literal` import is in dev-dependencies only — test vectors are hardcoded.
