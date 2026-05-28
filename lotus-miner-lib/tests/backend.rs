//! Integration tests for the GPU mining backends.
//!
//! macOS tests exercise the Metal pipeline end-to-end.
//! Non-macOS tests exercise the OpenCL pipeline end-to-end.

use lotus_miner_lib::{Log, Miner, MiningSettings, Work};
use std::time::Duration;

// ── Metal Backend Tests (macOS only) ─────────────────────────────────────────

#[cfg(target_os = "macos")]
mod metal_tests {
    use super::*;


    /// Submit work with one job_id, switch to a different job before polling,
    /// and verify the stale results are discarded.
    ///
    /// This simulates a mining.notify arriving mid-dispatch. The old
    /// in-flight dispatch should have its results silently discarded when
    /// the stratum loop's `set_current_job_id` takes effect.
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
        miner.submit_work(&work, "old-job", "00000001", "53df0e6a0000", on_complete)?;

        // 2. Simulate mining.notify arriving mid-dispatch — update active job
        miner.set_current_job_id("new-job");

        // 3. Wait for GPU completion
        rx.recv_timeout(Duration::from_secs(10))?;

        // 4. Poll results — should discard because "old-job" ≠ "new-job"
        let log = Log::new(false);
        let result = miner.poll_results(&log)?;

        assert!(
            result.is_none(),
            "Expected stale job results to be discarded"
        );

        // 5. Verify the pipeline is still functional afterward
        assert!(!miner.is_busy(), "Miner should not be busy after discard");

        Ok(())
    }


}

// ── OpenCL Backend Tests (non-macOS) ─────────────────────────────────────────

#[cfg(feature = "gpu-tests")]
mod opencl_tests {
    use super::*;

    #[test]
    fn gpu_discards_stale_job_results() -> eyre::Result<()> {
        let settings = MiningSettings {
            local_work_size: 256,
            inner_iter_size: 16,
            kernel_size: 256,
            kernel_name: "lotus_og".to_string(),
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
        miner.submit_work(&work, "old-job", "00000001", "53df0e6a0000", on_complete)?;

        // 2. Simulate mining.notify arriving mid-dispatch — update active job
        miner.set_current_job_id("new-job");

        // 3. Wait for GPU completion
        rx.recv_timeout(Duration::from_secs(10))?;

        // 4. Poll results — should discard because "old-job" ≠ "new-job"
        let log = Log::new(false);
        let result = miner.poll_results(&log)?;

        assert!(
            result.is_none(),
            "Expected stale job results to be discarded"
        );

        // 5. Verify the pipeline is still functional afterward
        assert!(!miner.is_busy(), "Miner should not be busy after discard");

        Ok(())
    }

}
