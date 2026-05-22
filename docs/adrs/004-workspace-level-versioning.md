# ADR 004: Workspace-Level Versioning (Shared-Version)

**Date:** 2026-05-18 (introduced in commit 6d3f516, refined in subsequent commits)

## Context

The Rust workspace has three crates (`lotus-miner-lib`, `lotus-miner-cli`, `lotus-miner-gui`). Initially, each crate had its own version, leading to:

- Per-crate git tags (`lotus-miner-lib-v0.4.3`, `lotus-miner-gui-v0.4.3`).
- Complex release process with multiple version bumps.
- Confusion about which version combinations were compatible.

These crates are always released together — they are developed as a single product with a layered architecture.

## Decision

Use **workspace-level shared versioning** via `[workspace.package]`:

```toml
# Cargo.toml (workspace root)
[workspace.package]
version = "0.4.9"
edition = "2018"
authors = ["Tobias Ruck <ruck.tobias@gmail.com>", "The Lotusia Stewardship <stewardship@lotusia.org>"]
description = "High-performance GPU miner for the Lotus Network"
license = "MIT"
repository = "https://github.com/LotusiaStewardship/lotus-gpu-miner"
```

Each member crate uses `version.workspace = true` to inherit the workspace version.

Release configuration (`release.toml`):
```toml
shared-version = true                              # All crates share one version
tag-name = "v{{version}}"                          # Workspace-level tags (v0.4.9)
publish = false                                    # GitHub-only releases
pre-release-hook = ["bash", "-c", "git-cliff ..."]  # Auto-generate CHANGELOG.md
```

The `publish = false` flag in all `Cargo.toml` files prevents accidental publication to `crates.io`.

## Considered Options

1. **Shared workspace version** — Chosen. Simple, reflects the reality that these crates are always released together. Single tag, single version bump.
2. **Independent per-crate versioning** — Original approach. More flexible for independent releases but adds complexity for a tightly-coupled workspace. Rejected because all crates are released together.
3. **Single crate** — Merge everything into one crate. Stronger coupling than desired (the GUI binary doesn't need lib's dev-dependencies). The workspace separation provides clean dependency boundaries.

## Consequences

**Positive:**
- Single version number across the project — clear and unambiguous.
- Single git tag per release — `v0.4.9` instead of `lotus-miner-lib-v0.4.9`.
- Simplified release process — one `cargo release` command bumps everything.
- The `pre-release-hook` auto-generates CHANGELOG.md, reducing manual release work.

**Negative:**
- Cannot release a single crate independently (not relevant since publishing is disabled).
- All crates share the same version even if only one changed — version bumps are more frequent for unchanged crates.
- The edition is shared at the workspace level; if a crate needs a different edition, this would need rethinking.
