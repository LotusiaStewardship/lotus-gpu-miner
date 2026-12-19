# lotus-gpu-miner: the human story

> A cross-platform GPU miner for Lotus, with OpenCL and Metal backends and Rust command-line and GUI applications (source: README.md).

## Purpose

lotus-gpu-miner is GPU mining software for the Lotus network, implemented in Rust with OpenCL and Metal support (source: README.md). It supports direct RPC mining against a Lotus node and pooled Stratum mining, and ships a command-line interface and an egui desktop GUI (source: README.md; CLAUDE.md).

## Who it serves

- People who want to participate in Lotus proof of work using a GPU (source: README.md).
- Users who mine through the Rust command-line and desktop GUI clients (source: README.md).

## Non-negotiables

- The miner has no database; its state is defined in `docs/SCHEMA.md` (source: docs/SCHEMA.md; docs/CONSTITUTION.md).
- OpenCL and Metal kernels implement the same algorithm and must be kept in sync (source: docs/contexts/kernels/CONTEXT.md).
- CPU-side code re-verifies every GPU candidate with `lotus_hash()` before accepting or submitting it (source: docs/contexts/kernels/CONTEXT.md).
- GPU dispatch is event-driven and discards stale jobs (source: docs/adrs/001-event-driven-gpu-dispatch.md).
- The GPU backend is selected at compile time via `#[cfg]` (source: docs/adrs/002-cfg-gpu-backend-selection.md).
- `bitcoinsuite` is a path dependency, not a published crate (source: docs/adrs/003-path-based-bitcoinsuite-dependency.md).
- The workspace uses one shared version across its three crates (source: docs/adrs/004-workspace-level-versioning.md).
- The repository carries the MIT license with the Logos Foundation notice (source: LICENSE).

## Scope

In scope: the `lotus-miner-lib`, `lotus-miner-cli`, and `lotus-miner-gui` crates, the OpenCL and Metal kernels under `kernels/`, and the settings, stratum, RPC, hashing, logging, block, and GUI contexts (source: README.md; docs/CONTEXT_MAP.md).

Out of scope: the Lotus node, the pool server, and the `bitcoinsuite` libraries, which are siblings or path dependencies (source: README.md; docs/adrs/003-path-based-bitcoinsuite-dependency.md).

## Why, and where its record lives

- The repository provides both CLI and GUI mining clients for participation in Lotus proof of work (source: README.md).
- Architecture decisions are recorded in `docs/adrs/001` through `004` (source: docs/adrs/001-event-driven-gpu-dispatch.md; docs/adrs/002-cfg-gpu-backend-selection.md; docs/adrs/003-path-based-bitcoinsuite-dependency.md; docs/adrs/004-workspace-level-versioning.md).
- The repository has no `AGENTS.md` or `CONTRIBUTING.md`; agent guidance is in `CLAUDE.md` and `docs/CONSTITUTION.md` (source: CLAUDE.md; docs/CONSTITUTION.md).
- `TODO(owner): Is lotus-gpu-miner the forward desktop Rust CLI/GUI client, or an operate-only repository? Confirm and record the answer in a local ADR.`
