use eyre::Result;
use std::convert::TryInto;

#[cfg(target_os = "macos")]
mod metal_backend;
#[cfg(not(target_os = "macos"))]
mod opencl_backend;

#[cfg(target_os = "macos")]
use metal_backend::BackendMiner;
#[cfg(not(target_os = "macos"))]
use opencl_backend::BackendMiner;

use crate::Log;

/// A share found by the GPU, ready for stratum submission.
#[derive(Debug, Clone)]
pub struct FoundShare {
    pub job_id: String,
    pub extranonce2: String,
    pub ntime: String,
    pub nonce_hex: String,
}

#[derive(Debug, Clone)]
pub struct MiningSettings {
    pub local_work_size: i32,
    pub kernel_size: u32,
    pub inner_iter_size: i32,
    pub kernel_name: String,
    pub sleep: u32,
    pub gpu_indices: Vec<usize>,
}

pub struct Miner {
    backend: BackendMiner,
    settings: MiningSettings,
}

#[derive(Debug, Clone, Copy)]
pub struct Work {
    header: [u8; 160],
    target: [u8; 32],
    pub nonce_idx: u32,
}

impl Work {
    pub fn from_header(header: [u8; 160], target: [u8; 32]) -> Work {
        Work {
            header,
            target,
            nonce_idx: 0,
        }
    }

    pub fn set_big_nonce(&mut self, big_nonce: u64) {
        self.header[44..52].copy_from_slice(&big_nonce.to_le_bytes());
    }

    pub fn header(&self) -> &[u8; 160] {
        &self.header
    }
}

impl Default for Work {
    fn default() -> Self {
        Work {
            header: [0; 160],
            target: [0; 32],
            nonce_idx: 0,
        }
    }
}

impl Miner {
    pub fn setup(settings: MiningSettings) -> Result<Self> {
        let backend = BackendMiner::setup(&settings)?;
        Ok(Miner { backend, settings })
    }

    pub fn list_device_names() -> Vec<String> {
        BackendMiner::list_device_names()
    }

    pub fn has_nonces_left(&self, work: &Work) -> bool {
        let searched = (work.nonce_idx as u64).saturating_mul(self.num_nonces_per_search());
        searched <= u32::MAX as u64
    }

    pub fn num_nonces_per_search(&self) -> u64 {
        self.settings.kernel_size as u64 * self.settings.inner_iter_size as u64
    }

    pub fn submit_work(
        &mut self,
        work: &Work,
        job_id: &str,
        extranonce2: &str,
        ntime: &str,
        on_complete: Box<dyn Fn() + Send + 'static>,
    ) -> Result<()> {
        self.backend
            .submit_work(&self.settings, work, job_id, extranonce2, ntime, on_complete)
            .map_err(|e| eyre::eyre!("{}", e))
    }

    /// Poll for completed GPU results. Returns the first valid share found,
    /// or `None` if the GPU hasn't finished yet or no share met the target.
    pub fn poll_results(&mut self, log: &Log) -> Result<Option<FoundShare>> {
        self.backend
            .poll_results(log)
            .map_err(|e| eyre::eyre!("{}", e))
    }

    /// Whether a GPU dispatch is currently in flight.
    pub fn is_busy(&self) -> bool {
        self.backend.is_busy()
    }

    /// Reset GPU state between stratum sessions.
    ///
    /// Clears any stale in-flight dispatch and job tracking so the miner
    /// can accept new work after a reconnection. Called by `run_stratum()`
    /// before establishing a new session.
    pub fn reset(&mut self) {
        self.backend.reset();
    }

    /// Set the active job_id. Subsequent `poll_results` calls will compare
    /// in-flight results against this value and discard stale ones.
    pub fn set_current_job_id(&mut self, job_id: &str) {
        self.backend.set_current_job_id(job_id);
    }

    /// Block until the current in-flight dispatch completes.
    /// Only used in tests.
    #[cfg(test)]
    pub fn wait_for_completion(&mut self) {
        self.backend.wait_for_completion();
    }

    pub fn find_nonce(&mut self, work: &Work, log: &Log) -> Result<Option<u64>> {
        self.backend
            .find_nonce(&self.settings, work, log)
            .map_err(|e| eyre::eyre!("{}", e))
    }

    pub fn set_intensity(&mut self, intensity: i32) {
        self.settings.kernel_size = 1 << intensity;
    }

    pub fn update_gpu_index(&mut self, gpu_index: i64) -> Result<()> {
        if self.settings.gpu_indices[0] == gpu_index as usize {
            return Ok(());
        }
        let mut settings = self.settings.clone();
        settings.gpu_indices = vec![gpu_index.try_into().unwrap()];
        *self = Miner::setup(settings)?;
        Ok(())
    }
}
