# Context: CLI

**Module path:** `lotus-miner-cli/src/main.rs`

## Boundary

**Inside:** Entry point, server lifecycle.
**Outside:** All logic delegated to `lotus-miner-lib`.

## Dependencies

| Dependency | Direction | Why |
|-----------|-----------|-----|
| `lotus-miner-lib` | Workspace dep | `ConfigSettings`, `Server` |
| `tokio` | External | Async runtime |

## Module Structure

```
lotus-miner-cli/
└── src/main.rs                     — Single function: main()
    ├── Load ConfigSettings::load(true)
    ├── Create Server::from_config(config, interval)
    └── Call server.run().await
```

## Key Invariants

1. **Thinnest possible wrapper.** The CLI does nothing but load config and run the server. All logic is in the library crate.
2. **No GUI dependencies.** The CLI does not depend on `eframe` or `egui` — it's the lightweight binary.

## Key Contracts

```rust
// The entire CLI interface
#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>>;
```
