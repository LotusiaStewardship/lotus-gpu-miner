# Context: RPC Client

**Module path:** `lotus-miner-lib/src/lib.rs` (inline, in the `Server` implementation)

## Boundary

**Inside:** JSON-RPC calls to Lotus node, work fetching, share submission, nonce monitoring.
**Outside:** HTTP networking, block parsing, logging, mining backend.

## Dependencies

| Dependency | Direction | Why |
|-----------|-----------|-----|
| `reqwest` | External | Async HTTP client for JSON-RPC |
| `serde_json` | External | Parse RPC responses |
| `block::create_block()` | In → block | Parse raw block hex into Block struct |
| `Miner` | In → mining-backend | Submit work units |
| `Log` | In → logging | RPC session logging |

## Module Structure

The RPC implementation is inline in `lib.rs` as part of the `Server` struct:

```
Server (lib.rs)
├── rpc_loop()                     — Main polling loop (RPC mode)
├── get_work_rpc()                 — Fetch unsolved block via getrawunsolvedblock
├── submit_work_rpc()              — Submit share via submitblock
├── LotusAuth                      — HTTP basic auth for RPC
├── call_rpc()                     — Generic JSON-RPC caller
```

## Key Invariants

1. **Poll interval is configurable.** `ConfigSettings.rpc_poll_interval` (default: 3s) controls how often `get_work_rpc()` is called.
2. **Block creation is synchronous.** `create_block()` in `block.rs` panics on malformed hex — the RPC client trusts the node response format.
3. **Work is fetched as raw hex.** The node returns `blockhex` and `target` as hex strings, decoded by the block context.

## Key Contracts

```rust
// RPC operations (part of Server)
async fn get_work_rpc(client: &reqwest::Client, auth: &LotusAuth, url: &str)
    -> Result<GetRawUnsolvedBlockResponse>;
async fn submit_work_rpc(client: &reqwest::Client, auth: &LotusAuth, url: &str, block_hex: &str)
    -> Result<bool>;
```

## Open Questions

- Should RPC requests have a timeout?
- Should the node URL support fallback/retry?
- The default credentials (lotus/lotus) are a security concern for production use.
