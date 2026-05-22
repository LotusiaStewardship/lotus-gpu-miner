# Lotus GPU Miner — Project Context

This is a Rust workspace (edition 2018) with three crates: `lotus-miner-lib` (core GPU mining, stratum, RPC, hashing), `lotus-miner-cli` (CLI binary), and `lotus-miner-gui` (egui-based GUI). Full governance is in `docs/CONSTITUTION.md`.

**Mandatory:** Every plan MUST list which documentation files need updating per the decision matrix in CONSTITUTION.md §1. Before completing any task, run `cargo test --workspace` and ensure all tests pass (currently 11 tests: 7 unit + 4 integration).
