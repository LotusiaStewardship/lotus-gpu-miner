# Context: Configuration / Settings

**Module path:** `lotus-miner-lib/src/settings.rs`

## Boundary

**Inside:** Config file loading, CLI argument parsing, environment variable resolution, config validation.
**Outside:** All other contexts consume `ConfigSettings` but have no role in loading it.

## Dependencies

| Dependency | Direction | Why |
|-----------|-----------|-----|
| `config` crate | External | Multi-source config loading (file + env) |
| `clap` (v2, YAML) | External | CLI argument definition |
| `bitcoinsuite-core::LotusAddress` | External crate | Stratum address validation |
| `serde` | External | Deserialize config struct |

## Module Structure

```
settings.rs
├── ConfigSettings                  — All user-facing configuration
├── ConfigSettings::load()         — Load + merge from all sources
├── ConfigSettings::load_yaml()    — Read CLI YAML definition
├── Custom Deserialize impl        — Validation (stratum mode requires valid address)
├── Constants:
│   ├── DEFAULT_URL, DEFAULT_USER, DEFAULT_PASSWORD
│   ├── DEFAULT_RPC_POLL_INTERVAL (3)
│   ├── DEFAULT_KERNEL_SIZE (21)
│   ├── DEFAULT_GPU_INDEX (0)
│   ├── DEFAULT_STRATUM_PASSWORD ("x")
│   └── FOLDER_DIR (".lotus-miner")
```

## Key Invariants

1. **Config file location**: `~/.lotus-miner/config.toml` (via `dirs::home_dir()`).
2. **Resolution order**: Defaults → config file → CLI args → env vars (each overrides previous).
3. **Mode selection**: If `stratum_url` is set and non-empty → stratum mode. Otherwise → RPC mode.
4. **Validation**: In stratum mode, `mine_to_address` must parse as a valid `LotusAddress`. Invalid addresses produce a `ConfigError::Message`.
5. **CLI uses clap v2 with YAML definition** (legacy approach). The YAML file is embedded via `load_yaml!()`.

## Key Contracts

```rust
impl ConfigSettings {
    pub fn load(is_cli: bool) -> Result<Self, ConfigError>;
}

// Primary output consumed by all other contexts
pub struct ConfigSettings {
    pub rpc_url: String,
    pub rpc_user: String,
    pub rpc_password: String,
    pub rpc_poll_interval: i64,
    pub mine_to_address: String,
    pub kernel_size: i64,
    pub gpu_index: i64,
    pub stratum_url: Option<String>,
    pub stratum_worker_name: Option<String>,
    pub stratum_password: Option<String>,
    pub no_color: bool,
}
```

## Open Questions

- Should we migrate from clap v2 (YAML) to clap v4 (derive)?
- Config file path is hardcoded; should it be overridable via `--config` flag?
- The `rpc_user`/`rpc_password` defaults (lotus/lotus) are insecure for production.
