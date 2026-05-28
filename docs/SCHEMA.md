# Data Schema — Lotus GPU Miner

This project has **no database**. State is managed in-memory only. This document describes the key data types that serve as the in-memory "schema."

## Core Types

### `Block` (block.rs)

| Field | Type | Description |
|-------|------|-------------|
| `header` | `[u8; 160]` | Block header (160 bytes — prev_hash, merkle, ntime, nbits, nonce) |
| `body` | `Vec<u8>` | Block body (transactions) |
| `target` | `[u8; 32]` | Mining target (big-endian, reversed from hex on creation) |

Created by `create_block()` from `RawUnsolvedBlockAndTarget` (RPC response).

### `FoundShare` (miner.rs)

| Field | Type | Description |
|-------|------|-------------|
| `job_id` | `String` | Stratum job identifier |
| `extranonce2` | `String` | Extra nonce 2 (hex) |
| `ntime` | `String` | Network time (hex) |
| `nonce_hex` | `String` | Found nonce (hex) |

### `StratumJob` (lib.rs)

| Field | Type | Description |
|-------|------|-------------|
| `job_id` | `String` | Job identifier from pool |
| `prev_hash` | `String` | Previous block hash (hex) |
| `coinbase1` | `String` | First part of coinbase (hex) |
| `coinbase2` | `String` | Second part of coinbase (hex) |
| `merkle_branches` | `Vec<String>` | Merkle branch hashes |
| `version` | `String` | Block version (hex) |
| `nbits` | `String` | Network bits (hex) |
| `ntime` | `String` | Network time (hex) |
| `clean_jobs` | `bool` | Whether to clear previous jobs |

### `ConfigSettings` (settings.rs)

| Field | Type | Default | Description |
|-------|------|---------|-------------|
| `rpc_url` | `String` | `"http://127.0.0.1:10604"` | Lotus node RPC URL |
| `rpc_user` | `String` | `"lotus"` | RPC auth user |
| `rpc_password` | `String` | `"lotus"` | RPC auth password |
| `rpc_poll_interval` | `i64` | `3` | RPC poll interval (seconds) |
| `mine_to_address` | `String` | (none) | Mining payout address |
| `kernel_size` | `i64` | `21` | GPU kernel size (log2) |
| `gpu_index` | `i64` | `0` | GPU device index |
| `stratum_url` | `Option<String>` | (none) | Stratum pool URL (enables stratum mode when set) |
| `stratum_worker_name` | `Option<String>` | (none) | Stratum worker name |
| `stratum_password` | `Option<String>` | `"x"` | Stratum worker password |
| `no_color` | `bool` | `false` | Disable colored terminal output |

### `MiningSettings` (miner.rs)

| Field | Type | Description |
|-------|------|-------------|
| `local_work_size` | `i32` | OpenCL local work size |
| `kernel_size` | `u32` | GPU kernel size (nonces per dispatch) |
| `inner_iter_size` | `i32` | Inner iterations per work item |
| `kernel_name` | `String` | Kernel function name |
| `sleep` | `u32` | Poll sleep interval (ms) |
| `gpu_indices` | `Vec<usize>` | GPU device indices |

### `HashrateEntry` (lib.rs)

| Field | Type | Description |
|-------|------|-------------|
| `hashrate` | `f64` | Hashrate value (hashes/sec) |
| `time` | `SystemTime` | When measured |

## Type Relationships

```
ConfigSettings ──configures──▶ Server
                                   │
                    ┌──────────────┼──────────────┐
                    ▼              ▼              ▼
             StratumJob       Block         MiningSettings
             (from pool)   (from RPC)     (GPU config)
                    │              │              │
                    └──────────────┼──────────────┘
                                   ▼
                              Miner/Miner
                                   │
                                   ▼
                             FoundShare
                                   │
                    ┌──────────────┘
                    ▼
              Submitted to pool
              (stratum submit / RPC submit)
```
