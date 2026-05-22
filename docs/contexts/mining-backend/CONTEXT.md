# Context: Mining Backend

**Module path:** `lotus-miner-lib/src/miner.rs`, `lotus-miner-lib/src/miner/opencl_backend.rs`, `lotus-miner-lib/src/miner/metal_backend.rs`

## Boundary

**Inside:** GPU dispatch, kernel execution, nonce search, share detection, polling results.
**Outside:** Stratum protocol, RPC client, block creation, hashing algorithm, logging, config.

## Dependencies

| Dependency | Direction | Why |
|-----------|-----------|-----|
| `FoundShare` | Out → Stratum/RPC | Results of successful GPU mining |
| `Work` | Server → In | Work unit to mine on |
| `MiningSettings` | Server → In | GPU configuration parameters |
| `lotus_hash` | Out → sha256 | Reference hash for test verification |
| `kernels/*.cl` / `kernels/*.metal` | Filesystem → In | GPU compute shaders loaded at init |
| GPU runtime (OpenCL/Metal) | System → In | Platform GPU drivers |

## Module Structure

```
miner.rs                           — Miner struct (platform-independent interface)
  ├── FoundShare                   — Result type for share submission
  ├── Work                         — Work unit (header data + job_id + target)
  ├── MiningSettings               — GPU configuration
  ├── Miner::new()                 — Create from settings
  ├── Miner::setup()               — Reinitialize with new settings
  ├── Miner::submit_work()         — Dispatch work to GPU
  ├── Miner::poll_results()        — Poll GPU for completed work
  ├── Miner::set_intensity()       — Adjust kernel intensity
  └── Miner::update_gpu_index()    — Switch GPU device

opencl_backend.rs                  — OpenCL BackendMiner (Linux/Windows)
  ├── InFlight                     — Per-dispatch state (completion flag, job_id)
  ├── BackendMiner::new()          — Init OpenCL context, program, kernel
  ├── BackendMiner::submit_work()  — Enqueue kernel, return immediately
  ├── BackendMiner::poll_results() — Check completion flag, read output
  └── BackendMiner::wait_for_completion() — #[cfg(test)] blocking wrapper

metal_backend.rs                   — Metal BackendMiner (macOS)
  ├── InFlight                     — Per-dispatch state (completion flag, job_id)
  ├── BackendMiner::new()          — Init Metal device, library, pipeline
  ├── BackendMiner::submit_work()  — Enqueue compute command, return immediately
  ├── BackendMiner::poll_results() — Check completion flag, read output
  └── BackendMiner::wait_for_completion() — #[cfg(test)] blocking wrapper
```

## Key Invariants

1. **At most one in-flight dispatch per Miner.** `submit_work()` replaces any previous in-flight work. The waiter thread from the previous dispatch sees a stale completion flag and its results are discarded.
2. **Stale job detection.** `poll_results()` compares `in_flight.job_id` against `current_job_id` (set by `submit_work()`). If they differ, the results are from a stale dispatch and are silently discarded.
3. **Platform exclusivity.** Exactly one of OpenCL or Metal is compiled in, determined by `#[cfg(target_os = "macos")]`. Never both.
4. **Output buffer protocol.** `FOUND` index (0x80) tracks share count via atomic increment. Nonces are stored at `output[NFLAG & nonce]`. Must match the kernel's output contract exactly.
5. **Kernel files loaded from disk at `new()`.** The OpenCL kernel is loaded from a `.cl` file, the Metal kernel from a `.metal` file relative to the working directory. If the file is missing, initialization fails.

## Key Contracts

```rust
// Public API (miner.rs)
impl Miner {
    pub fn new(settings: MiningSettings) -> Result<Self>;
    pub fn setup(settings: MiningSettings) -> Result<Self>;
    pub fn submit_work(&mut self, work: &Work);
    pub fn poll_results(&mut self) -> Vec<FoundShare>;
    pub fn set_intensity(&mut self, intensity: i32);
    pub fn update_gpu_index(&mut self, gpu_index: i64) -> Result<()>;
    pub fn sleep_ms(&self) -> u32;
    pub fn num_nonces_per_search(&self) -> u64;
}
```

## Open Questions

- Should `MiningSettings` support multiple GPU indices for parallel mining?
- Kernel files are loaded from the working directory; should they be embedded in the binary?
