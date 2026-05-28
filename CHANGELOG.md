# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.4.10] - 2026-05-28

### Documentation

- Add comprehensive project governance and documentation system

### Fixed

- *(solo)* Wrap nonce_idx when lower 32-bit space is exhausted (#6)

- *(solo)* Add explicit GPU sync to OpenCL find_nonce

- *(kernel)* Restore solo-mining candidate visibility in OG OpenCL kernel

- *(test)* Avoid Instant overflow on Windows CI with low uptime

- *(backends)* Log GPU candidates in solo mode outside target gate

- *(kernel)* Remove GPU-side target check, restore hash[7]==0 pre-filter for both backends

## [0.4.9] - 2026-05-22

### Fixed

- *(backends)* Recover GPU mining after stratum reconnect (#6)

## [0.4.6] - 2026-05-22

### Fixed

- Include CHANGELOG.md in release commit via hook

- Use $WORKSPACE_ROOT in release hook to prevent stray CHANGELOG.md

## [0.4.5] - 2026-05-22

### Fixed

- Add missing package metadata for cargo-release validation

- Move cargo-release config to release.toml (not .cargo/release.toml)

### Other

- Do not publish crates to `crates.io`

- Use workspace-level tags instead of per-crate tags

## [0.4.4] - 2026-05-22

### Added

- *(backends)* Event-driven GPU dispatch with stale job discard (#4)

### Other

- Send mining.extranonce.subscribe after subscribe

- Add centralized versioning via [workspace.package] (#5)

## [0.4.3] - 2026-05-20

### Fixed

- *(stratum)* Skip blank lines in stratum session loop

## [0.4.2] - 2026-05-18

### Fixed

- *(miner)* Correct extranonce2 increment logic to reduce share timing variance

## [0.4.1] - 2026-05-14

### Fixed

- *(stratum)* Add missing share rejection classifiers

### Other

- Update LICENSE

## [0.4.0] - 2026-05-14

### Added

- Stratum V1 implementation with native `mining.notify` and Lotus extensions (#1)

- Overhaul stratum logging with colors, share tracking, and improved UX (#3)

### Fixed

- *(stratum)* Correctly classify rejected shares as rejected, not errored

### Other

- Initial version of miner, without config

- Fix kernel defaults

- Add gpu_indices to set multiple GPUs

- Add CLI parameter support as well as config files

- Merge pull request #1 from LogosFoundation/add-configuration

- Add MIT license file (#2)

- Add basic README (#3)

- Lotus blockheader (#4)

- Use `getunsolvedblock` RPC for mining (#5)

- Create default config file if missing. (#6)

- Improve error messages (#7)

- Bump version to 0.2.0 (#8)

- Set the upper bits of the bignonce randomly (#9)

- Refactor crates for GUI (#10)

- Add a nice GUI for mining (#11)

- Fix --gpu-index to work with non-zero platform index  (#12)

- Update to egui 0.14 (#13)

- Update dependencies (#14)

- Add Metal compute shader backend for macOS with proper target comparison (#2)

- Update package authors/edition

- Update `.gitignore`

- Remove deprecated `docs/stratum-impl`

- Escape TOML backslashes
