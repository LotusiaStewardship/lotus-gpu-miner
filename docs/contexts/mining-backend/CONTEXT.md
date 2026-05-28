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
  ├── Work                         — Work unit (header + target + nonce_idx)
  ├── MiningSettings               — GPU configuration
  ├── Miner::setup()               — Initialize with new settings (replaces new())
  ├── Miner::list_device_names()   — Enumerate available GPU devices
  ├── Miner::has_nonces_left()     — Check if lower 32-bit nonce window remains
  ├── Miner::submit_work()         — Dispatch work to GPU (stratum path)
  ├── Miner::poll_results()        — Poll GPU for completed shares (stratum path)
  ├── Miner::find_nonce()          — Synchronous search (solo path)
  ├── Miner::is_busy()             — Check if GPU dispatch is in flight
  ├── Miner::reset()               — Clear in-flight state (stratum reconnect)
  ├── Miner::set_current_job_id()  — Set active job for stale detection
  ├── Miner::set_intensity()       — Adjust kernel intensity
  └── Miner::update_gpu_index()    — Switch GPU device

opencl_backend.rs                  — OpenCL BackendMiner (Linux/Windows)
  ├── InFlight                     — Per-dispatch state (completion flag, job_id, target)
  ├── BackendMiner::setup()        — Init OpenCL context, program, kernel
  ├── BackendMiner::find_nonce()   — Synchronous dispatch + read (solo path)
  ├── BackendMiner::submit_work()  — Non-blocking dispatch with waiter thread (stratum path)
  ├── BackendMiner::poll_results() — Check completion flag, read output, CPU-verify
  ├── BackendMiner::is_busy()      — Check in-flight dispatch
  ├── BackendMiner::reset()        — Clear state and abort waiter thread
  ├── BackendMiner::set_current_job_id() — Set active job for stale discard
  └── BackendMiner::wait_for_completion() — #[cfg(test)] blocking wrapper

metal_backend.rs                   — Metal BackendMiner (macOS)
  ├── InFlight                     — Per-dispatch state (completion flag, job_id, target)
  ├── BackendMiner::setup()        — Init Metal device, library, pipeline
  ├── BackendMiner::find_nonce()   — Synchronous dispatch + read (solo path)
  ├── BackendMiner::submit_work()  — Non-blocking dispatch with completion handler
  ├── BackendMiner::poll_results() — Check completion flag, read output, CPU-verify
  ├── BackendMiner::is_busy()      — Check in-flight dispatch
  ├── BackendMiner::reset()        — Clear state and re-create command queue
  ├── BackendMiner::set_current_job_id() — Set active job for stale discard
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
    pub fn setup(settings: MiningSettings) -> Result<Self>;
    pub fn list_device_names() -> Vec<String>;
    pub fn has_nonces_left(&self, work: &Work) -> bool;
    pub fn num_nonces_per_search(&self) -> u64;
    pub fn submit_work(&mut self, work: &Work, job_id: &str, extranonce2: &str,
                       ntime: &str, on_complete: Box<dyn Fn() + Send + 'static>)
        -> Result<()>;
    pub fn poll_results(&mut self, log: &Log) -> Result<Option<FoundShare>>;
    pub fn find_nonce(&mut self, work: &Work, log: &Log) -> Result<Option<u64>>;
    pub fn is_busy(&self) -> bool;
    pub fn reset(&mut self);
    pub fn set_current_job_id(&mut self, job_id: &str);
    pub fn set_intensity(&mut self, intensity: i32);
    pub fn update_gpu_index(&mut self, gpu_index: i64) -> Result<()>;
}
```

## Open Questions

- Should `MiningSettings` support multiple GPU indices for parallel mining?
- Kernel files are loaded from the working directory; should they be embedded in the binary?
