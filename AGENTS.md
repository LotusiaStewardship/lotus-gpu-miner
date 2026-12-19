# AGENTS.md — lotus-gpu-miner

Last verified: 2026-12-19

> Governance lives in `docs/CONSTITUTION.md`; read it before changing code or
> documentation.

## Commands

- Verify: `cargo test --workspace` — all tests must pass (currently 11 tests:
  7 unit + 4 integration on macOS). This is the contract and the `test` job in
  `.github/workflows/ci.yml`.
- Diagnostics: `cargo check --workspace` — no new warnings or errors beyond the
  pre-existing baseline (`docs/CONSTITUTION.md` §6.5).
- Build: `cargo build --release` (CLI), `cargo build --release -p
  lotus-miner-gui` (GUI), or `cargo build --release --workspace`.
- Rust 1.70+ per `README.md`; the workspace is edition 2018.

## Non-obvious facts

- Workspace crates: `lotus-miner-lib` (core GPU mining, stratum, RPC,
  hashing), `lotus-miner-cli` (CLI binary), and `lotus-miner-gui` (egui GUI).
  GPU kernels live in `kernels/`.
- CI's `test` job clones `LotusiaStewardship/bitcoinsuite` at `master` into
  `../bitcoinsuite` before running `cargo test --workspace` on `ubuntu-latest`.
- GPU-dependent tests are gated by the `gpu-tests` feature in
  `lotus-miner-lib/Cargo.toml`; backend tests are platform-conditional
  (Metal on macOS, OpenCL elsewhere) and run against real GPU dispatch.
- No doc-tests currently: prefer doc-tests for simple public API examples and
  unit tests for complex scenarios.
- Every plan must include a "Documentation Updates" subsection per
  `docs/CONSTITUTION.md` §1.1 and §3.3; when unsure whether a doc needs
  updating, update the relevant `docs/contexts/*/CONTEXT.md`.
- Implementation tasks follow the five phases in `docs/CONSTITUTION.md` §3.1:
  EXPLORE, DEFINE, PLAN, TODO, EXECUTE.
- Releases use `cargo release` and `git-cliff`; publishing is disabled
  (`publish = false` in all `Cargo.toml` files), and `build.yml` builds release
  artifacts on tag pushes.

## Boundaries

- Always: run `cargo test --workspace` before finishing; add tests per
  `docs/CONSTITUTION.md` §2.2; update documentation per the §1.1 matrix; handle
  every `Result` (no silent error suppression); keep diagnostics clean.
- Never: suppress, skip, or delete tests; modify `kernels/` except as part of a
  mining algorithm change; publish crates.
- Design decisions: create an ADR only when all three `docs/CONSTITUTION.md`
  §1.2 criteria hold; otherwise record a design note in the relevant
  `CONTEXT.md`.

