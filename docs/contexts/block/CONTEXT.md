# Context: Block

**Module path:** `lotus-miner-lib/src/block.rs`

## Boundary

**Inside:** Block structure, block creation from raw hex, target parsing.
**Outside:** RPC client (calls `create_block()`), miner (consumes `Block` field).

## Dependencies

| Dependency | Direction | Why |
|-----------|-----------|-----|
| `hex` crate | External | Decode hex-encoded block from RPC |
| `serde` | External | Deserialize RPC response |

## Module Structure

```
block.rs
├── Block                           — Core block struct
├── GetRawUnsolvedBlockResponse      — RPC response wrapper (result + error fields)
├── RawUnsolvedBlockAndTarget        — Hex-encoded block + target from node
└── create_block()                   — Decode hex → Block
```

## Key Invariants

1. **Header is always 160 bytes.** Extracted via `block[0..160]`.
2. **Target is reversed on creation.** The hex target from the node is reversed (big-endian → little-endian) after decoding.
3. **Panics on malformed input.** `create_block()` uses `unwrap()` — assumes the node returns valid hex. This is a weakness; the node is trusted.

## Key Contracts

```rust
pub struct Block {
    pub header: [u8; 160],
    pub body: Vec<u8>,
    pub target: [u8; 32],
}

impl Block {
    pub fn prev_hash(&self) -> &[u8];  // Returns &self.header[..32]
}

pub fn create_block(unsolved_block_and_target: &RawUnsolvedBlockAndTarget) -> Block;
```
