# ADR 002: Compile-Time GPU Backend Selection via `#[cfg]`

**Date:** Original (inherited from initial codebase architecture)

## Context

The miner must support both macOS (Apple Silicon) and Linux/Windows (AMD/NVIDIA GPUs). On macOS, Apple deprecated OpenCL in favor of Metal, and newer macOS versions have incomplete OpenCL support. On Linux and Windows, OpenCL is the standard for GPU compute.

The key constraints:
- The mining kernel algorithm is identical across platforms; only the GPU API differs.
- Dependencies are platform-specific: `metal` and `block` crates on macOS, `ocl` on other platforms.
- The caller (Miner struct, stratum/RPC loops) should not need to know which backend is active.

## Decision

Use **compile-time backend selection** via `#[cfg(target_os = "macos")]`:

```rust
// In miner.rs (module declarations)
#[cfg(target_os = "macos")]
mod metal_backend;
#[cfg(not(target_os = "macos"))]
mod opencl_backend;

#[cfg(target_os = "macos")]
use metal_backend::BackendMiner;
#[cfg(not(target_os = "macos"))]
use opencl_backend::BackendMiner;
```

Both backends expose the same `BackendMiner` type (struct name is coincidentally the same; they are separate types in separate modules). The `Miner` struct holds a `BackendMiner` and calls `submit_work()` / `poll_results()` identically regardless of the backend.

Platform-specific Cargo dependencies are declared in `lotus-miner-lib/Cargo.toml`:

```toml
[target.'cfg(target_os = "macos")'.dependencies]
metal = "0.29"
block = "0.1"

[target.'cfg(not(target_os = "macos"))'.dependencies]
ocl = "0.19.3"
```

## Considered Options

1. **Compile-time `#[cfg]` selection** — Chosen. Simple, zero runtime overhead, clear separation. Downsides: cannot switch backends without recompilation, cannot ship a universal binary that supports both.
2. **Runtime trait object dispatch** — Define a `GpuBackend` trait and select at runtime. More flexible for universal binaries but adds vtable overhead and requires both backend dependencies to be present at compile time.
3. **Dynamic library loading** — Load OpenCL or Metal at runtime via FFI. Most flexible but significantly more complex, harder to test, and fragile across OS versions.

## Consequences

**Positive:**
- No runtime dispatch overhead — the unused backend is completely compiled out.
- Platform-specific dependencies are isolated — `ocl` is never compiled on macOS, avoiding potential build failures.
- The `Miner` struct's interface is identical across platforms — the caller never needs conditional code.
- Both backends are tested independently on their respective platforms.

**Negative:**
- Cannot build a universal macOS binary that uses Metal on Apple Silicon and falls back to OpenCL on Intel (though Intel Macs could use the OpenCL backend via the non-macOS build).
- Adding a new backend (e.g., Vulkan via Vulkano) would require either adding another `#[cfg]` branch or migrating to runtime dispatch.
- The shared `BackendMiner` type name is coincidental — the types are unrelated across modules, which could confuse new contributors.
