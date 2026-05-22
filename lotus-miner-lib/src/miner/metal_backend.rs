//! Metal backend for macOS GPU mining
//!
//! Uses Metal compute shaders instead of OpenCL (deprecated on macOS)

use metal::*;
use block::ConcreteBlock;
use metal::CommandBufferRef;
use std::convert::TryInto;
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use crate::miner::{FoundShare, MiningSettings, Work};
use crate::Log;

#[derive(Debug, thiserror::Error)]
pub enum MinerError {
    #[error("Backend error: {0}")]
    Other(String),
}

// Output buffer indices (must match lotus_macos.metal)
const FOUND: usize = 0x80;
const NFLAG: usize = 0x7F;

/// Tracks an in-flight GPU dispatch.
struct InFlight {
    /// Set to `true` by the Metal completion handler when the GPU finishes.
    completed: Arc<AtomicBool>,
    job_id: String,
    extranonce2: String,
    ntime: String,
    /// Snapshot of the work header at submit time (needed for CPU verification).
    header: [u8; 160],
    /// Target hash threshold (little-endian).
    target: [u8; 32],
}

pub struct BackendMiner {
    command_queue: CommandQueue,
    pipeline_state: ComputePipelineState,
    header_buffer: Buffer,
    output_buffer: Buffer,
    offset_buffer: Buffer,
    target_buffer: Buffer,
    in_flight: Option<InFlight>,
    /// The job_id that the stratum loop considers active.
    /// Compared against in_flight.job_id at poll time to detect stale dispatches.
    current_job_id: String,
}

impl BackendMiner {
    pub fn setup(settings: &MiningSettings) -> Result<Self, MinerError> {
        // Get Metal device
        let devices = Device::all();
        let device_idx = settings.gpu_indices.get(0).copied().unwrap_or(0);
        let device = devices
            .get(device_idx)
            .cloned()
            .ok_or_else(|| MinerError::Other(format!("No Metal device at index {}", device_idx)))?;

        let device_name = device.name();
        println!("[GPU] Backend: macOS Metal");
        println!("[GPU] Device #{}: {}", device_idx, device_name);
        println!("[GPU] Kernel: kernels/lotus_macos.metal");

        // Create command queue
        let command_queue = device.new_command_queue();

        // Load and compile Metal shader
        // Try CWD-relative path first (for binary execution from workspace root),
        // then fall back to CARGO_MANIFEST_DIR-relative path (for tests).
        let shader_source = fs::read_to_string("kernels/lotus_macos.metal").or_else(|_| {
            let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
            let fallback = crate_dir
                .parent()
                .unwrap_or(crate_dir)
                .join("kernels")
                .join("lotus_macos.metal");
            fs::read_to_string(&fallback)
                .map_err(|e| {
                    MinerError::Other(format!(
                        "Failed to read Metal shader (tried CWD and {}): {}",
                        fallback.display(),
                        e
                    ))
                })
        })?;

        let library = device
            .new_library_with_source(&shader_source, &CompileOptions::new())
            .map_err(|e| MinerError::Other(format!("Failed to compile Metal shader: {}", e)))?;

        let kernel = library
            .get_function("search", None)
            .map_err(|e| MinerError::Other(format!("Kernel 'search' not found: {}", e)))?;

        // Create compute pipeline
        let pipeline_state = device
            .new_compute_pipeline_state_with_function(&kernel)
            .map_err(|e| MinerError::Other(format!("Failed to create pipeline: {}", e)))?;

        // Allocate buffers
        // header_buffer: 21 u32s (84 bytes) for partial_header
        let header_buffer = device.new_buffer(84, MTLResourceOptions::StorageModeShared);

        // output_buffer: 256 u32s (1024 bytes)
        let output_buffer = device.new_buffer(1024, MTLResourceOptions::StorageModeShared);

        // offset_buffer: 1 u32 (4 bytes)
        let offset_buffer = device.new_buffer(4, MTLResourceOptions::StorageModeShared);

        // target_buffer: 8 u32s (32 bytes) for target
        let target_buffer = device.new_buffer(32, MTLResourceOptions::StorageModeShared);

        Ok(BackendMiner {
            command_queue,
            pipeline_state,
            header_buffer,
            output_buffer,
            offset_buffer,
            target_buffer,
            in_flight: None,
            current_job_id: String::new(),
        })
    }

    pub fn find_nonce(
        &mut self,
        settings: &MiningSettings,
        work: &Work,
        log: &Log,
    ) -> Result<Option<u64>, MinerError> {
        use sha2::Digest;
        use std::convert::TryInto;

        let base_u64 = (work.nonce_idx as u64).saturating_mul(self.num_nonces_per_search(settings));
        if base_u64 > u32::MAX as u64 {
            log.error(
                "Error: Nonce base overflow, skipping. This could be fixed by lowering \
                       rpc_poll_interval.",
            );
            return Ok(None);
        }
        let base = base_u64 as u32;

        // Build partial header
        let mut partial_header = [0u8; 84];
        partial_header[..52].copy_from_slice(&work.header[..52]);
        partial_header[52..].copy_from_slice(&sha2::Sha256::digest(&work.header[52..]));
        let mut partial_header_ints = [0u32; 21];
        for (chunk, int) in partial_header.chunks(4).zip(partial_header_ints.iter_mut()) {
            *int = u32::from_be_bytes(chunk.try_into().unwrap());
        }

        // Write partial header to buffer
        unsafe {
            std::ptr::copy_nonoverlapping(
                partial_header_ints.as_ptr() as *const _,
                self.header_buffer.contents() as *mut _,
                84,
            );
        }

        // Write offset to buffer
        unsafe {
            std::ptr::write(self.offset_buffer.contents() as *mut u32, base);
        }

        // Write target to buffer (already in little-endian format)
        unsafe {
            std::ptr::copy_nonoverlapping(
                work.target.as_ptr() as *const _,
                self.target_buffer.contents() as *mut _,
                32,
            );
        }

        // Clear output buffer
        unsafe {
            std::ptr::write_bytes(self.output_buffer.contents() as *mut u8, 0, 1024);
        }

        // Build command buffer
        let command_buffer = self.command_queue.new_command_buffer();
        let encoder = command_buffer.new_compute_command_encoder();
        encoder.set_compute_pipeline_state(&self.pipeline_state);
        encoder.set_buffer(0, Some(&self.offset_buffer), 0);
        encoder.set_buffer(1, Some(&self.header_buffer), 0);
        encoder.set_buffer(2, Some(&self.output_buffer), 0);
        encoder.set_buffer(3, Some(&self.target_buffer), 0);

        // Dispatch compute kernel
        let kernel_size = settings.kernel_size as u64;
        let threads_per_grid = MTLSize::new(kernel_size, 1, 1);
        let threads_per_threadgroup = MTLSize::new(256, 1, 1);
        encoder.dispatch_threads(threads_per_grid, threads_per_threadgroup);
        encoder.end_encoding();
        command_buffer.commit();
        command_buffer.wait_until_completed();

        // Read output buffer
        let output_ptr = self.output_buffer.contents() as *const u32;
        let output_slice = unsafe { std::slice::from_raw_parts(output_ptr, 256) };

        if output_slice[FOUND] != 0 {
            for &nonce in &output_slice[..NFLAG + 1] {
                let nonce = nonce.swap_bytes();
                if nonce != 0 {
                    let mut header = work.header;
                    header[44..48].copy_from_slice(&nonce.to_le_bytes());
                    let result_nonce = u64::from_le_bytes(header[44..52].try_into().unwrap());
                    let hash = crate::sha256::lotus_hash(&header);
                    let mut candidate_hash = hash;
                    candidate_hash.reverse();
                    /* if hash.last() != Some(&0) {
                        log.bug(
                            "BUG: found nonce's hash has no leading zero byte. Contact the \
                                   developers.",
                        );
                    } */
                    let mut below_or_equal_target = true;
                    for (&h, &t) in hash.iter().zip(work.target.iter()).rev() {
                        if h > t {
                            below_or_equal_target = false;
                            break;
                        }
                        if h < t {
                            break;
                        }
                    }
                    if below_or_equal_target {
                        log.debug(format!(
                            "Candidate: nonce={}, hash={}",
                            result_nonce,
                            hex::encode(&candidate_hash)
                        ));
                        return Ok(Some(result_nonce));
                    }
                }
            }
        }

        Ok(None)
    }

    /// Submit work to the GPU for processing. Non-blocking — returns immediately
    /// after encoding and committing the command buffer.
    ///
    /// `on_complete` is called (from a Metal thread) when the GPU finishes.
    pub fn submit_work(
        &mut self,
        settings: &MiningSettings,
        work: &Work,
        job_id: &str,
        extranonce2: &str,
        ntime: &str,
        on_complete: Box<dyn Fn() + Send + 'static>,
    ) -> Result<(), MinerError> {
        // Reject double-submission to match OpenCL backend behaviour
        if self.in_flight.is_some() {
            return Err(MinerError::Other(
                "GPU is busy, cannot submit work".to_string(),
            ));
        }

        use sha2::Digest;

        let base_u64 =
            (work.nonce_idx as u64).saturating_mul(Self::num_nonces_per_search_static(settings));
        if base_u64 > u32::MAX as u64 {
            return Err(MinerError::Other(
                "Nonce base overflow".to_string(),
            ));
        }
        let base = base_u64 as u32;

        // Build partial header (same computation as find_nonce)
        let mut partial_header = [0u8; 84];
        partial_header[..52].copy_from_slice(&work.header[..52]);
        partial_header[52..]
            .copy_from_slice(&sha2::Sha256::digest(&work.header[52..]));
        let mut partial_header_ints = [0u32; 21];
        for (chunk, int) in partial_header.chunks(4).zip(partial_header_ints.iter_mut()) {
            *int = u32::from_be_bytes(chunk.try_into().unwrap());
        }

        // Write buffers
        unsafe {
            std::ptr::copy_nonoverlapping(
                partial_header_ints.as_ptr() as *const _,
                self.header_buffer.contents() as *mut _,
                84,
            );
            std::ptr::write(self.offset_buffer.contents() as *mut u32, base);
            std::ptr::copy_nonoverlapping(
                work.target.as_ptr() as *const _,
                self.target_buffer.contents() as *mut _,
                32,
            );
            std::ptr::write_bytes(self.output_buffer.contents() as *mut u8, 0, 1024);
        }

        // Encode dispatch
        let command_buffer = self.command_queue.new_command_buffer();
        let encoder = command_buffer.new_compute_command_encoder();
        encoder.set_compute_pipeline_state(&self.pipeline_state);
        encoder.set_buffer(0, Some(&self.offset_buffer), 0);
        encoder.set_buffer(1, Some(&self.header_buffer), 0);
        encoder.set_buffer(2, Some(&self.output_buffer), 0);
        encoder.set_buffer(3, Some(&self.target_buffer), 0);

        let kernel_size = settings.kernel_size as u64;
        let threads_per_grid = MTLSize::new(kernel_size, 1, 1);
        let threads_per_threadgroup = MTLSize::new(256, 1, 1);
        encoder.dispatch_threads(threads_per_grid, threads_per_threadgroup);
        encoder.end_encoding();

        // Register completion handler (Metal retains the command buffer
        // internally after commit, so dropping the Rust reference is safe).
        let completed = Arc::new(AtomicBool::new(false));
        let completed_for_handler = completed.clone();
        let handler = ConcreteBlock::new(move |_cmd_buf: &CommandBufferRef| {
            completed_for_handler.store(true, Ordering::Release);
            on_complete();
        });
        let heap_block = handler.copy();
        command_buffer.add_completed_handler(&heap_block);
        command_buffer.commit();

        self.in_flight = Some(InFlight {
            completed,
            job_id: job_id.to_string(),
            extranonce2: extranonce2.to_string(),
            ntime: ntime.to_string(),
            header: work.header,
            target: work.target,
        });

        Ok(())
    }

    /// Poll for completed GPU results. Returns `Ok(None)` if the GPU is still
    /// running or no share met the target.
    pub fn poll_results(&mut self, _log: &Log) -> Result<Option<FoundShare>, MinerError> {
        let in_flight = match self.in_flight.take() {
            Some(ef) => ef,
            None => return Ok(None),
        };

        // Non-blocking check — if GPU hasn't finished, put it back
        if !in_flight.completed.load(Ordering::Acquire) {
            self.in_flight = Some(in_flight);
            return Ok(None);
        }

        // Stale job check: if the job changed between submit and poll,
        // discard the in-flight results without reading the output buffer.
        // Only enforce when current_job_id has been explicitly set (non-empty).
        if !self.current_job_id.is_empty()
            && in_flight.job_id != self.current_job_id
        {
            // Output buffer still has old data — clear it for next use
            unsafe {
                std::ptr::write_bytes(self.output_buffer.contents() as *mut u8, 0, 1024);
            }
            return Ok(None);
        }

        // Read output buffer
        let output_ptr = self.output_buffer.contents() as *const u32;
        let output_slice = unsafe { std::slice::from_raw_parts(output_ptr, 256) };

        if output_slice[FOUND] == 0 {
            return Ok(None);
        }

        for &nonce_val in &output_slice[..NFLAG + 1] {
            let nonce = nonce_val.swap_bytes();
            if nonce == 0 {
                continue;
            }

            // Reconstruct the full header with this nonce
            let mut header = in_flight.header;
            header[44..48].copy_from_slice(&nonce.to_le_bytes());

            // CPU-side verification
            let hash = crate::sha256::lotus_hash(&header);
            let mut below_or_equal_target = true;
            for (&h, &t) in hash.iter().zip(in_flight.target.iter()).rev() {
                if h > t {
                    below_or_equal_target = false;
                    break;
                }
                if h < t {
                    break;
                }
            }

            if below_or_equal_target {
                let result_nonce =
                    u64::from_le_bytes(header[44..52].try_into().unwrap());
                let nonce_hex = hex::encode(result_nonce.to_le_bytes());
                return Ok(Some(FoundShare {
                    job_id: in_flight.job_id,
                    extranonce2: in_flight.extranonce2,
                    ntime: in_flight.ntime,
                    nonce_hex,
                }));
            }
        }

        Ok(None)
    }

    /// Whether a GPU dispatch is currently in flight.
    pub fn is_busy(&self) -> bool {
        self.in_flight.is_some()
    }

    /// Reset GPU state between stratum sessions.
    ///
    /// Clears any stale in-flight dispatch and job tracking so the miner
    /// can accept new work after a reconnection.
    pub fn reset(&mut self) {
        self.in_flight = None;
        self.current_job_id.clear();
        // Zero the output buffer to prevent stale reads
        unsafe {
            std::ptr::write_bytes(self.output_buffer.contents() as *mut u8, 0, 1024);
        }
    }

    /// Set the active job_id. Subsequent `poll_results` calls will compare
    /// in-flight results against this value and discard stale ones.
    pub fn set_current_job_id(&mut self, job_id: &str) {
        self.current_job_id = job_id.to_string();
    }

    /// Block until the current in-flight dispatch completes.
    /// Spins on the completion flag (only used in tests).
    #[cfg(test)]
    pub fn wait_for_completion(&mut self) {
        while let Some(ref ef) = self.in_flight {
            if ef.completed.load(Ordering::Acquire) {
                break;
            }
            std::thread::yield_now();
        }
    }

    fn num_nonces_per_search_static(settings: &MiningSettings) -> u64 {
        settings.kernel_size as u64 * settings.inner_iter_size as u64
    }

    pub fn list_device_names() -> Vec<String> {
        let devices = Device::all();
        devices
            .iter()
            .enumerate()
            .map(|(i, dev)| format!("[{}] macOS Metal - {}", i, dev.name()))
            .collect()
    }

    fn num_nonces_per_search(&self, settings: &MiningSettings) -> u64 {
        settings.kernel_size as u64 * settings.inner_iter_size as u64
    }
}
