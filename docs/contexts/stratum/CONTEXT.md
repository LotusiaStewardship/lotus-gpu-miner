# Context: Stratum Protocol

**Module path:** `lotus-miner-lib/src/lib.rs` (inline, in the `Server` implementation)

## Boundary

**Inside:** Stratum session lifecycle, job tracking, share submission, extranonce management.
**Outside:** TCP networking, logging, GPU mining (Miner), configuration.

## Dependencies

| Dependency | Direction | Why |
|-----------|-----------|-----|
| `Miner` | In → mining-backend | Submit work and poll results for stratum jobs |
| `Log` | In → logging | Session-level logging with severity |
| `ConfigSettings` | In → settings | Stratum URL, worker credentials |
| `bitcoinsuite-bitcoind-stratum` | External crate | `build_stratum_header()`, `difficulty_to_target()` |
| `tokio::net::TcpStream` | System | Async TCP to pool |

## Module Structure

The stratum implementation lives entirely within `lib.rs` as part of the `Server` struct:

```
Server (lib.rs)
├── run_stratum()                   — Reconnection loop with exponential backoff
├── run_stratum_session()           — Single session: connect → handshake → dispatch loop
│   ├── tokio::select!              — Concurrently handles TCP reads + GPU completion
│   │   ├── reader.read_line()      — Parse incoming stratum messages
│   │   └── gpu_waker.notified()    — GPU dispatch completed, collect + submit shares
│   ├── handle_stratum_line()       — Route parsed JSON to handler
│   ├── stratum_submit_gpu_work()   — Build header, set big_nonce, dispatch to GPU
│   └── submit via mining.submit    — Submit found shares to pool
├── StratumJob                      — Job data from mining.notify
├── PendingRequestKind              — Tracks in-flight requests (Subscribe, Authorize, Submit, Ping)
├── StratumShareStats               — Accepted/rejected/errored share counters
├── StratumHandshakeState           — Tracks subscribed/authorized status
├── ParsedNotify                    — Structured mining.notify params
├── parse_notify_params()           — Validate mining.notify params
├── build_stratum_header()          — Construct header for GPU (from dep crate)
├── format_extranonce2()            — Format extranonce2 counter as hex string
├── needs_header_rebuild()          — Detect when extranonce1 or extranonce2 changes
├── should_increment_extranonce2()  — Boundary detection for lower 32-bit nonce space
├── prune_pending()                 — Remove stale pending requests
├── handle_stratum_set_difficulty() — Update share target on mining.set_difficulty
├── handle_stratum_notify()         — Update job on mining.notify
└── handle_stratum_response()       — Route JSON-RPC response to pending request
```

## Key Invariants

1. **One active session at a time.** `run_stratum()` connects to the pool URL from ConfigSettings. Reconnection is handled by re-entering `run_stratum_session()` with exponential backoff (1s → 60s max).
2. **Extranonce2 wrapping is handled explicitly.** `should_increment_extranonce2()` detects when nonce_idx crosses the u32 boundary and increments extranonce2, preventing duplicate work.
3. **Stale jobs are discarded on `clean_jobs`.** When `mining.notify` arrives with `clean_jobs=true`, all previous pending work is discarded.
4. **Headers are rebuilt when extranonce1 or extranonce2 change.** `needs_header_rebuild()` compares the current extranonce1/extranonce2 against the values the header was built with.
5. **Blank lines in stratum data are skipped.** A `fix(stratum): skip blank lines in stratum session loop` commit addressed the resilience to empty lines.

## Key Contracts

```rust
// Stratum message parsing (tested)
fn parse_notify_params(params: &[Value]) -> Result<ParsedNotify>;
fn needs_header_rebuild(extranonce1: &str, extranonce2: &str) -> bool;
fn should_increment_extranonce2(nonce_idx: u32, num_nonces: u64) -> bool;
fn format_extranonce2(counter: u64, extranonce2_size: usize) -> Result<String>;
```

## Open Questions

- Should `extranonce.subscribe` be sent after every reconnect (commit 04b8851 suggests yes)?
