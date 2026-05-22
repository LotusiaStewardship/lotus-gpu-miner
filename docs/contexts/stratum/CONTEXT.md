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
├── start_stratum()                 — Entry point, spawns session task
├── handle_stratum_session()        — Async loop: read → parse → dispatch
├── StratumSessionState             — Tracks connection, extranonce, jobs
├── StratumJob                      — Job data from mining.notify
├── pending: VecDeque<PendingWork>  — Work units awaiting GPU processing
├── current_job: Arc<Mutex<>>       — Currently active job
├── StratumMessage                  — Parsed pool messages
├── parse_notify_params()           — Validate mining.notify params
├── build_stratum_header()          — Construct header for GPU (from dep crate)
├── submit_share_stratum()          — Submit found share via mining.submit
├── should_increment_extranonce2()  — Boundary detection for extranonce2 wrap
└── needs_header_rebuild()          — Detect when header must be rebuilt
```

## Key Invariants

1. **One active session at a time.** `start_stratum()` connects to the pool URL from ConfigSettings. Reconnection is handled by re-entering `handle_stratum_session()`.
2. **Extranonce2 wrapping is handled explicitly.** `should_increment_extranonce2()` detects when nonce_idx crosses the u32 boundary and increments extranonce2, preventing duplicate work.
3. **Stale jobs are discarded on `clean_jobs`.** When `mining.notify` arrives with `clean_jobs=true`, all previous pending work is discarded.
4. **Headers are rebuilt when extranonce1 or extranonce2 change.** `needs_header_rebuild_detects_extranonce1_changes()` verifies this.
5. **Blank lines in stratum data are skipped.** A `fix(stratum): skip blank lines in stratum session loop` commit addressed the resilience to empty lines.

## Key Contracts

```rust
// Stratum message parsing (tested)
fn parse_notify_params(params: &[Value]) -> Result<StratumJob>;
fn needs_header_rebuild(extranonce1: &str, extranonce2: &str) -> bool;
fn should_increment_extranonce2(nonce_idx: u32, n: u32) -> bool;
```

## Open Questions

- Should stratum reconnection use exponential backoff?
- Should `extranonce.subscribe` be sent after every reconnect (commit 04b8851 suggests yes)?
