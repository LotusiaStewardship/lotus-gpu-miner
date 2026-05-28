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

## Key Invariants

1. **Poll interval is configurable.** `ConfigSettings.rpc_poll_interval` (default: 3s) controls how often `update_next_block()` is called.
2. **Block creation is synchronous.** `create_block()` in `block.rs` panics on malformed hex — the RPC client trusts the node response format.
3. **Work is fetched as raw hex.** The node returns `blockhex` and `target` as hex strings, decoded by the block context.
4. **Nonce space wraps on exhaustion.** When the lower 32-bit nonce window is exhausted, `nonce_idx` wraps to 0. The per-dispatch `set_big_nonce()` call randomizes the upper 32 bits of nNonce, giving each wrap epoch a unique hash context.
5. **GPU synchronization is explicit.** OpenCL `find_nonce` calls `queue.flush()` and `queue.finish()` before and after the blocking read to ensure correct results on all drivers.

## Key Contracts

```rust
// Solo mining operations (part of Server)
async fn update_next_block(server: &Server) -> Result<(), Box<dyn std::error::Error>>;
async fn mine_some_nonces(server: ServerRef) -> Result<()>;
async fn submit_block(server: &Server, block: &Block) -> Result<(), Box<dyn std::error::Error>>;
```

Where `init_request()` builds the authenticated POST request:

```rust
async fn init_request(server: &Server) -> RequestBuilder;
```

## Open Questions

- Should RPC requests have a timeout?
- Should the node URL support fallback/retry?
- The default credentials (lotus/lotus) are a security concern for production use.
