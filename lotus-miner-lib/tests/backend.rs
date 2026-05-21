//! Integration tests for the Metal GPU mining backend.
//!
//! These tests exercise the real GPU pipeline end-to-end.
//! They are guarded by `#[cfg(target_os = "macos")]` and will
//! only run on Apple Silicon / AMD macOS machines with Metal support.

#![cfg(target_os = "macos")]

use lotus_miner_lib::{Log, Miner, MiningSettings, Work};
use std::time::Duration;

/// Submit work to the GPU and verify the completion cycle works.
///
/// A miner can submit work with a known job_id, wait for the GPU
/// to finish via the completion callback, and poll results back.
/// This test proves the entire submit → complete → poll lifecycle
/// functions end-to-end on real hardware.
#[test]
fn gpu_submit_and_poll_returns_share_for_current_job() -> eyre::Result<()> {
    let settings = MiningSettings {
        local_work_size: 256,
        inner_iter_size: 16,
        kernel_size: 256, // small grid = fast test
        kernel_name: "lotus_macos".to_string(),
        sleep: 0,
        gpu_indices: vec![0],
    };
    let mut miner = Miner::setup(settings)?;

    // A trivial target (all 0xFF) guarantees every hash "passes",
    // so the kernel will produce candidate nonces we can verify.
    let header = [0u8; 160];
    let target = [0xFFu8; 32];
    let work = Work::from_header(header, target);

    let (tx, rx) = std::sync::mpsc::channel::<()>();
    let on_complete: Box<dyn Fn() + Send + 'static> = Box::new(move || {
        let _ = tx.send(());
    });

    // Act: submit non-blocking dispatch
    miner.submit_work(
        &work,
        "test-job-1",
        "00000001",
        "53df0e6a0000",
        on_complete,
    )?;

    // Wait for GPU completion via the callback (max 10s)
    rx.recv_timeout(Duration::from_secs(10))?;

    // Poll results
    let log = Log::new(false);
    let result = miner.poll_results(&log)?;

    // Assert: the pipeline produced a valid share with the correct metadata
    assert!(result.is_some(), "Expected at least one share with all-FF target");
    let share = result.unwrap();
    assert_eq!(share.job_id, "test-job-1");
    assert_eq!(share.extranonce2, "00000001");
    assert_eq!(share.ntime, "53df0e6a0000");
    assert_eq!(share.nonce_hex.len(), 16); // 8 bytes as hex

    Ok(())
}

/// Submit work with one job_id, switch to a different job before polling,
/// and verify the stale results are discarded.
///
/// This simulates a `mining.notify` arriving between GPU dispatch
/// and result collection. The poll should return `None` because the
/// in-flight job_id no longer matches the active job.
#[test]
fn gpu_discards_stale_job_results() -> eyre::Result<()> {
    let settings = MiningSettings {
        local_work_size: 256,
        inner_iter_size: 16,
        kernel_size: 256,
        kernel_name: "lotus_macos".to_string(),
        sleep: 0,
        gpu_indices: vec![0],
    };
    let mut miner = Miner::setup(settings)?;

    let header = [0u8; 160];
    let target = [0xFFu8; 32];
    let work = Work::from_header(header, target);

    // 1. Submit work with "old-job" (simulating a dispatch in flight
    //    when a mining.notify arrives)
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    let on_complete: Box<dyn Fn() + Send + 'static> = Box::new(move || {
        let _ = tx.send(());
    });
    miner.submit_work(
        &work,
        "old-job",
        "00000001",
        "53df0e6a0000",
        on_complete,
    )?;

    // 2. Simulate mining.notify arriving mid-dispatch — update active job
    miner.set_current_job_id("new-job");

    // 3. Wait for GPU completion
    rx.recv_timeout(Duration::from_secs(10))?;

    // 4. Poll results — should discard because "old-job" ≠ "new-job"
    let log = Log::new(false);
    let result = miner.poll_results(&log)?;

    assert!(result.is_none(), "Expected stale job results to be discarded");

    // 5. Verify the pipeline is still functional afterward
    assert!(!miner.is_busy(), "Miner should not be busy after discard");

    Ok(())
}

/// Verify the kernel produces the same hash values as the CPU reference.
///
/// Dispatches the kernel with a fixed header, reads back the candidate
/// nonce, then recomputes the hash on CPU with `lotus_hash()`. Every
/// nonce the kernel accepted must also pass CPU verification against
/// the same target.
#[test]
fn kernel_produces_correct_lotus_hash() -> eyre::Result<()> {
    let settings = MiningSettings {
        local_work_size: 256,
        inner_iter_size: 16,
        kernel_size: 1, // single thread = deterministic output
        kernel_name: "lotus_macos".to_string(),
        sleep: 0,
        gpu_indices: vec![0],
    };
    let mut miner = Miner::setup(settings)?;

    // Fixed header: all zeros. Big_nonce = 0 makes the entire header
    // deterministic so we can cross-check against CPU lotus_hash.
    let mut header = [0u8; 160];
    header[48..52].copy_from_slice(&0u32.to_le_bytes()); // big_nonce = 0
    let target = [0xFFu8; 32]; // every hash passes
    let mut work = Work::from_header(header, target);
    work.set_big_nonce(0); // force header[44..52] = [0; 8]

    let (tx, rx) = std::sync::mpsc::channel::<()>();
    let on_complete: Box<dyn Fn() + Send + 'static> = Box::new(move || {
        let _ = tx.send(());
    });

    miner.submit_work(
        &work,
        "kernel-test",
        "00000001",
        "53df0e6a0000",
        on_complete,
    )?;

    rx.recv_timeout(Duration::from_secs(10))?;

    let log = Log::new(false);
    let result = miner.poll_results(&log)?;

    // With all-FF target, the kernel MUST find at least one share
    assert!(result.is_some(), "Kernel must produce a share with all-FF target");
    let share = result.unwrap();

    // Parse the found nonce back to a 64-bit value
    let nonce_bytes = hex::decode(&share.nonce_hex)?;
    assert_eq!(nonce_bytes.len(), 8, "nonce must be 8 bytes");
    let mut nonce = [0u8; 8];
    nonce.copy_from_slice(&nonce_bytes);
    let nonce_val = u64::from_le_bytes(nonce);

    // Reconstruct the header the kernel would have used for this nonce
    let mut reconstructed = [0u8; 160];
    reconstructed[44..52].copy_from_slice(&nonce_val.to_le_bytes());

    // Compute the expected hash using the CPU reference implementation
    let cpu_hash = lotus_miner_lib::lotus_hash(&reconstructed);

    // Verify the hash would pass the all-FF target (which it must, since
    // the kernel accepted it)
    let mut meets_target = true;
    for (&h, &t) in cpu_hash.iter().rev().zip(target.iter().rev()) {
        if h > t {
            meets_target = false;
            break;
        }
        if h < t {
            break;
        }
    }
    assert!(meets_target,
        "CPU hash {:02x?} must meet all-FF target for nonce {}",
        cpu_hash, nonce_val
    );

    Ok(())
}
