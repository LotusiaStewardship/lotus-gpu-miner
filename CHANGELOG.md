# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [unreleased]

### Added

- Event-driven GPU dispatch with stale job discard (Metal + OpenCL)
- `mining.extranonce.subscribe` sent after subscribe

## [0.4.3] - 2026-05-20

### Fixed

- Skip blank lines in stratum session loop

## [0.4.2] - 2026-05-17

### Fixed

- Correct extranonce2 increment logic to reduce share timing variance

## [0.4.1] - 2026-05-13

### Fixed

- Add missing share rejection classifiers

## [0.4.0] - 2026-05-13

### Added

- Initial GPU mining release (OpenCL + Metal)
- Stratum protocol support
- Configuration system
- CLI and GUI interfaces
