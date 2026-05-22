# ADR 001: Event-Driven GPU Dispatch with Stale Job Discard

**Date:** 2026-05 (introduced in commit 1352c9c)

## Context

The GPU miner needs to continuously mine without blocking on GPU completion. OpenCL's `Queue::finish()` blocks the calling thread until all queued commands complete, which would prevent the server loop from processing new jobs, checking timeouts, or handling stratum messages. The initial implementation likely used a blocking dispatch model.

The key constraints:
- The server loop must remain responsive to new jobs while the GPU computes.
- Stratum pools can send new jobs at any time; stale GPU results must be discarded.
- Multiple GPU dispatches may complete out of order if job switches happen rapidly.

## Decision

Use an **event-driven dispatch model**:

1. `submit_work()` enqueues the GPU kernel and returns immediately.
2. A waiter thread blocks on `Queue::finish()` (OpenCL) or a Metal completion handler.
3. When the GPU finishes, the waiter sets `Arc<AtomicBool>` to signal completion.
4. `poll_results()` checks the flag non-blockingly and, if set:
   - Compares the in-flight `job_id` against `current_job_id`.
   - If they match: reads results and returns `FoundShare`s.
   - If they differ: silently discards results (stale job).

The state is tracked in an `InFlight` struct:

```rust
struct InFlight {
    completed: Arc<AtomicBool>,
    job_id: String,
    // ... buffer references
}
```

## Considered Options

1. **Synchronous blocking dispatch** — Simplest to implement but blocks the event loop. Rejected because it prevents responsive job switching.
2. **Event-driven with completion queue** — The chosen approach. Adds complexity of managing `InFlight` state but keeps the main loop responsive.
3. **Two-stage dispatch with double buffering** — Could overlap GPU computation with CPU work but adds significant complexity. No clear benefit given the current single-GPU, single-job pattern.
4. **Polling with non-blocking finish check** — OpenCL doesn't directly support non-blocking finish checks, so the waiter thread approach is the practical equivalent.

## Consequences

**Positive:**
- The main loop remains responsive — it can handle new stratum jobs, RPC polls, and UI updates while the GPU computes.
- Stale job results are automatically discarded by the `job_id` comparison, eliminating a class of bugs where late GPU results overwrite correct ones.
- The test helper `wait_for_completion()` (gated by `#[cfg(test)]`) provides deterministic behavior for tests.

**Negative:**
- Each `submit_work()` drops the previous in-flight state, which may still be completing. The old waiter thread observes the stale completion flag and its results are lost — this is by design, but the GPU cycles spent on the stale job are wasted.
- The `Arc<AtomicBool>` signaling adds a level of indirection and requires careful memory ordering (Acquire/Release).
- Currently supports only a single in-flight dispatch. Multiple GPUs or concurrent dispatches would need a more sophisticated design.
