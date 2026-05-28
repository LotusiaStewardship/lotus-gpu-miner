# Context Map — Lotus GPU Miner

## Bounded Contexts

```
┌─────────────────────────────────────────────────────────────────┐
│                        lotus-miner-cli                          │
│  (thin binary — calls Server::run())                            │
└────────────────┬────────────────────────────────────────────────┘
                 │
                 ▼
┌─────────────────────────────────────────────────────────────────┐
│                        lotus-miner-gui                          │
│  (egui desktop — spawns Server in tokio Runtime)                │
└────────────────┬────────────────────────────────────────────────┘
                 │
                 ▼
┌──────────────────────────────────────────────────────────────────────────────────────────┐
│                              lotus-miner-lib                                            │
│                                                                                         │
│  ┌───────────┐   ┌──────────┐   ┌────────────┐   ┌───────────┐   ┌──────────────────┐  │
│  │  Settings  │──▶│  Server  │──▶│  Stratum   │   │  RPC       │   │  Logging          │  │
│  │ (settings) │   │ (lib.rs) │   │  (lib.rs)  │   │  (lib.rs)  │   │  (lib.rs)         │  │
│  └───────────┘   └────┬─────┘   └────────────┘   └───────────┘   └──────────────────┘  │
│                       │                                                                 │
│                       ▼                                                                 │
│  ┌─────────────────────────────────────────────────────────┐                          │
│  │                    Miner (miner.rs)                      │                          │
│  │  MiningSettings · Work · FoundShare · poll_results()    │                          │
│  └────────────┬────────────────────────────────────────────┘                          │
│               │  cfg(target_os)                                                        │
│        ┌──────┴──────┐                                                                 │
│        ▼              ▼                                                                │
│  ┌──────────┐  ┌───────────┐                                                          │
│  │  OpenCL  │  │   Metal   │                                                          │
│  │  Backend │  │   Backend │                                                          │
│  └────┬─────┘  └─────┬─────┘                                                          │
│       │               │                                                                │
│       ▼               ▼                                                                │
│  ┌────────────────────────────────────────────┐                                       │
│  │         lotus_hash() (sha256.rs)            │                                       │
│  │         create_block() (block.rs)           │                                       │
│  └────────────────────────────────────────────┘                                       │
└──────────────────────────────────────────────────────────────────────────────────────────┘
                                │
                                ▼
                    ┌──────────────────────┐
                    │   GPU Kernels         │
                    │  (kernels/*.cl, *.metal)│
                    └──────────────────────┘
```

## Context Descriptions

| Context | Module Path | Ownership | Dependencies | Key Contracts |
|---------|-------------|-----------|-------------|--------------|
| **Settings** | `lotus-miner-lib/src/settings.rs` | @LotusiaStewardship | `config`, `clap`, `bitcoinsuite-core::LotusAddress` | `ConfigSettings::load()`, `ConfigSettings` struct |
| **Server** | `lotus-miner-lib/src/lib.rs` | @LotusiaStewardship | Settings, Miner, Stratum/RPC, Logging | `Server::from_config()`, `Server::run()`, `ServerRef` |
| **Stratum** | `lotus-miner-lib/src/lib.rs` (inline) | @LotusiaStewardship | Miner, Logging, `bitcoinsuite-bitcoind-stratum` | `run_stratum_session()`, `StratumJob`, `PendingRequestKind` |
| **RPC** | `lotus-miner-lib/src/lib.rs` (inline) | @LotusiaStewardship | `reqwest`, `serde_json`, Block | `update_next_block()`, `submit_block()` |
| **Logging** | `lotus-miner-lib/src/lib.rs` (inline) | @LotusiaStewardship | `colored` | `Log` struct, `LogEntry`, severity levels |
| **Miner** | `lotus-miner-lib/src/miner.rs` | @LotusiaStewardship | BackendMiner (OpenCL/Metal) | `Miner::setup()`, `find_nonce()`, `submit_work()`, `poll_results()` |
| **OpenCL Backend** | `lotus-miner-lib/src/miner/opencl_backend.rs` | @LotusiaStewardship | `ocl`, kernels/*.cl | `BackendMiner::setup()`, `find_nonce()`, `submit_work()`, `poll_results()` |
| **Metal Backend** | `lotus-miner-lib/src/miner/metal_backend.rs` | @LotusiaStewardship | `metal`, `block`, kernels/*.metal | `BackendMiner::setup()`, `find_nonce()`, `submit_work()`, `poll_results()` |
| **Hashing** | `lotus-miner-lib/src/sha256.rs` | @LotusiaStewardship | `sha2` | `lotus_hash(header: &[u8; 160]) -> [u8; 32]` |
| **Block** | `lotus-miner-lib/src/block.rs` | @LotusiaStewardship | `hex`, `serde` | `create_block()`, `Block { header, body, target }` |
| **GUI** | `lotus-miner-gui/src/app.rs` | @LotusiaStewardship | `eframe`, `egui`, `clipboard`, Server | `MinerApp::load()`, `update()` |
| **CLI** | `lotus-miner-cli/src/main.rs` | @LotusiaStewardship | Server | `main()` → `Server::from_config().run()` |
| **GPU Kernels** | `kernels/` | @LotusiaStewardship | OpenCL/Metal runtime | `search()` kernel function signature |

## Shared Kernel

Types that cross context boundaries and are shared between contexts:

| Type | Defined In | Used By | Notes |
|------|-----------|---------|-------|
| `FoundShare` | `miner.rs` | Backends (produce), Stratum/RPC (consume) | `{ job_id, extranonce2, ntime, nonce_hex }` |
| `Work` | `miner.rs` | Server (produces), Miner/Backends (consumes) | Header data + job_id + target |
| `MiningSettings` | `miner.rs` | GUI, CLI, Miner | GPU config: kernel size, intensity, GPU index |
| `ConfigSettings` | `settings.rs` | Server, CLI, GUI | All user-facing configuration |
| `Block` | `block.rs` | RPC (creates), Miner (consumes via Work) | `{ header: [u8; 160], body, target }` |
| `Log` / `LogEntry` | `lib.rs` | Server, Stratum, GUI | Structured logging |

## Cross-Cutting Concerns

| Concern | Primary Owner | Secondary Owner |
|---------|--------------|----------------|
| **Error handling** | Each context (via `eyre::Result` or `thiserror`) | Server (top-level error reporting) |
| **Configuration loading** | Settings context | Server (mode selection: RPC vs Stratum) |
| **GPU compatibility** | OpenCL Backend / Metal Backend | Miner (via `BackendMiner` abstraction) |
| **Logging** | Logging subsystem | All contexts (consume `Log` through `ServerRef`) |
| **Async execution** | Server (tokio runtime) | Stratum (async I/O), RPC (async HTTP) |
