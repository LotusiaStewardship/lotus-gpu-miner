# ADR 003: Path-Based Dependency on Bitcoinsuite

**Date:** Original (inherited from initial codebase architecture)

## Context

The miner needs types and functions from the `bitcoinsuite` project:
- `bitcoinsuite-core` for `LotusAddress` type (used in config validation and stratum).
- `bitcoinsuite-bitcoind-stratum` for `build_stratum_header()` and `difficulty_to_target()` (used in stratum share submission).

The key constraints:
- Both projects are actively developed in tandem (Lotus Network ecosystem).
- The `bitcoinsuite` crates are not published to `crates.io`.
- Changes to `bitcoinsuite` often require coordinated changes in the miner.

## Decision

Use **path-based dependencies** in `Cargo.toml`:

```toml
[dependencies]
bitcoinsuite-core = { path = "../../bitcoinsuite/bitcoinsuite-core" }
bitcoinsuite-bitcoind-stratum = { path = "../../bitcoinsuite/bitcoinsuite-bitcoind-stratum" }
```

The dependency path `../../bitcoinsuite/` assumes a monorepo-adjacent layout:

```
~/Code/lotusia/
├── lotus-gpu-miner/     (this repo)
└── bitcoinsuite/        (sibling repo)
```

CI clones `bitcoinsuite` as a sibling directory (see `.github/workflows/build.yml`).

## Considered Options

1. **Path-based dependency** — Chosen. Enables coordinated development, no publish step needed, straightforward for local development.
2. **Publish to crates.io** — Would require maintaining a separate release process for `bitcoinsuite` crates. Adds friction to coordinated changes.
3. **Git-based dependency** (`git = "..."`) — Would work for CI but not for local development without pushing every change. Also adds a dependency on GitHub availability.
4. **Vendor the code** — Copy required types into this repo. Avoids the external dependency but creates duplication and divergence risk.

## Consequences

**Positive:**
- Coordinated changes across repos are straightforward — edit both, test together, commit separately.
- No publish step needed for internal crates.
- CI is explicitly set up to handle the sibling-repo layout.

**Negative:**
- The `../../bitcoinsuite/` relative path is fragile — it assumes a specific workspace layout that isn't documented outside the CI config.
- Anyone cloning only `lotus-gpu-miner` cannot build it without also cloning `bitcoinsuite`.
- The path is relative to the crate directory, not the workspace root, which can be confusing.
- Not compatible with standard `cargo publish` (though publishing is disabled).
