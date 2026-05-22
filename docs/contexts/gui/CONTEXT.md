# Context: GUI

**Module path:** `lotus-miner-gui/src/app.rs`, `lotus-miner-gui/src/main.rs`

## Boundary

**Inside:** egui window management, user settings form, log display, hashrate chart, GPU controls.
**Outside:** All mining logic is delegated to `lotus-miner-lib` via `ServerRef`.

## Dependencies

| Dependency | Direction | Why |
|-----------|-----------|-----|
| `lotus-miner-lib` | Workspace dep | `Server`, `ServerRef`, `LogEntry`, `ConfigSettings`, `Miner` |
| `eframe` / `egui` | External | GUI framework + immediate-mode rendering |
| `clipboard` | External | Clipboard integration (copy address) |
| `serde` | External | Persist `UserSettings` |
| `tokio` | External | Async runtime for server |

## Module Structure

```
lotus-miner-gui/
├── src/main.rs                     — entry point: eframe::run_native(MinerApp)
└── src/app.rs                      — MinerApp: the egui Application
    ├── UserSettings                — GUI-specific settings (serialized to disk)
    ├── MinerApp::load()            — Load saved settings, create Server
    ├── MinerApp::update()          — egui update: render all panels
    ├── MinerApp::apply_settings()  — Push user changes to Server
    └── Panel rendering             — Config form, logs, hashrate, GPU list
```

## Key Invariants

1. **GUI does not run mining logic.** The GUI runs a tokio Runtime that hosts the Server. The GUI itself uses `ServerRef` to observe and control.
2. **Settings persist via eframe's `persistence` feature.** `UserSettings` is serialized/deserialized automatically by `eframe`.
3. **Single tokio Runtime.** Created once at startup, shared for all async operations.

## Key Contracts

```rust
pub struct MinerApp {
    server: Arc<Server>,
    user_settings: UserSettings,
    runtime: tokio::runtime::Runtime,
    // ... egui state
}

impl MinerApp {
    pub fn load() -> Self;           // Initialize from persisted settings
    fn apply_settings(&self);       // Push user settings to Server
}
```
