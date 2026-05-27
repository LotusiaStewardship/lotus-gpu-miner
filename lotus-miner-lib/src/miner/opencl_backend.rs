//! OpenCL backend for Linux/Windows GPU mining
//!
//! Event-driven GPU dispatch: `submit_work()` enqueues the kernel and returns
//! immediately. A waiter thread blocks on `Queue::finish()`, reads the output
//! buffer, and signals completion via `Arc<AtomicBool>`. `poll_results()`
//! checks the flag non-blockingly and compares in-flight `job_id` against
//! `current_job_id` to detect and discard stale dispatches.

use ocl::{
    builders::{DeviceSpecifier, ProgramBuilder},
    Buffer, Context, Device, Kernel, Platform, Queue,
};
use std::{
    convert::TryInto,
    fs,
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};

use crate::miner::{FoundShare, MiningSettings, Work};
use crate::Log;

#[derive(Debug, thiserror::Error)]
pub enum MinerError {
    #[error("Ocl error: {0:?}")]
    Ocl(ocl::Error),
    #[error("Backend error: {0}")]
    Other(String),
}

impl From<ocl::Error> for MinerError {
    fn from(err: ocl::Error) -> Self {
        MinerError::Ocl(err)
    }
}

// Output buffer indices (must match lotus_og.cl)
const FOUND: usize = 0x80;
const NFLAG: usize = 0x7F;

/// Tracks an in-flight GPU dispatch.
struct InFlight {
    /// Set to `true` by the waiter thread when the GPU finishes and the
    /// output buffer has been read back into `output_data`.
    completed: Arc<AtomicBool>,
    /// Output buffer contents, read by the waiter thread after GPU completion.
    output_data: Arc<Mutex<Option<Vec<u32>>>>,
    job_id: String,
    extranonce2: String,
    ntime: String,
    /// Snapshot of the work header at submit time (needed for CPU verification).
    header: [u8; 160],
    /// Target hash threshold (little-endian).
    target: [u8; 32],
}

pub struct BackendMiner {
    search_kernel: Kernel,
    header_buffer: Buffer<u32>,
    buffer: Buffer<u32>,
    target_buffer: Buffer<u32>,
    queue: Queue,
    in_flight: Option<InFlight>,
    /// The job_id that the stratum loop considers active.
    /// Compared against in_flight.job_id at poll time to detect stale dispatches.
    current_job_id: String,
    /// Signalled on reset() to tell the waiter thread from a prior session
    /// to discard its results instead of firing on_complete.
    waiter_abort: Option<Arc<AtomicBool>>,
}

impl BackendMiner {
    pub fn setup(settings: &MiningSettings) -> Result<Self, MinerError> {
        // Load kernel source with CWD-relative path first (works for binary
        // execution from workspace root), falling back to
        // CARGO_MANIFEST_DIR/../kernels/ (works for tests run from package dir).
        let kernel_name = &settings.kernel_name;
        let kernel_src = fs::read_to_string(format!("kernels/{}.cl", kernel_name))
            .or_else(|_| {
                let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
                let fallback = crate_dir
                    .parent()
                    .unwrap_or(crate_dir)
                    .join("kernels")
                    .join(format!("{}.cl", kernel_name));
                fs::read_to_string(&fallback).map_err(|e| {
                    MinerError::Other(format!(
                        "Failed to read kernel (tried CWD and {}): {}",
                        fallback.display(),
                        e
                    ))
                })
            })?;
        let mut prog_builder = ProgramBuilder::new();
        prog_builder
            .src(&kernel_src)
            .cmplr_def("WORKSIZE", settings.local_work_size)
            .cmplr_def("ITERATIONS", settings.inner_iter_size);
        let platforms = Platform::list();
        println!("[GPU] Backend: OpenCL");
        println!("[GPU] Kernel: kernels/{}.cl", kernel_name);
        println!("[GPU] Available devices:");
        for (platform_idx, platform) in platforms.iter().enumerate() {
            let platform_name = platform.name().unwrap_or_else(|_| "<invalid platform>".to_string());
            let devices = Device::list_all(platform).map_err(MinerError::Ocl)?;
            for (device_idx, device) in devices.iter().enumerate() {
                let device_name = device.name().map_err(MinerError::Ocl)?;
                println!("  [{}{}] {}: {}", platform_idx, device_idx, platform_name, device_name);
            }
        }
        let mut platform_device = None;
        let mut gpu_index = 0;
        for cur_platform in platforms {
            if let Ok(devices) = Device::list_all(cur_platform.clone()) {
                for cur_device in devices {
                    if gpu_index == settings.gpu_indices[0] {
                        platform_device = Some((cur_platform, cur_device));
                    }
                    gpu_index += 1;
                }
            }
        }
        let (platform, device) = platform_device.expect("No such GPU");
        let ctx = Context::builder()
            .platform(platform.clone())
            .devices(DeviceSpecifier::Single(device.clone()))
            .build()
            .map_err(MinerError::Ocl)?;
        let queue = Queue::new(&ctx, device, None).map_err(MinerError::Ocl)?;
        prog_builder.devices(DeviceSpecifier::Single(device.clone()));
        let program = prog_builder.build(&ctx).map_err(MinerError::Ocl)?;
        let mut kernel_builder = Kernel::builder();
        kernel_builder
            .program(&program)
            .name("search")
            .queue(queue.clone());
        let buffer = Buffer::builder()
            .len(0xff)
            .queue(queue.clone())
            .build()
            .map_err(MinerError::Ocl)?;
        let header_buffer = Buffer::builder()
            .len(0xff)
            .queue(queue.clone())
            .build()
            .map_err(MinerError::Ocl)?;
        let target_buffer = Buffer::builder()
            .len(8)
            .queue(queue.clone())
            .build()
            .map_err(MinerError::Ocl)?;
        let mut kernel_builder = Kernel::builder();
        kernel_builder
            .program(&program)
            .name("search")
            .queue(queue.clone());
        let search_kernel = kernel_builder
            .arg_named("offset", 0u32)
            .arg_named("partial_header", None::<&Buffer<u32>>)
            .arg_named("output", None::<&Buffer<u32>>)
            .arg_named("target", None::<&Buffer<u32>>)
            .build()
            .map_err(MinerError::Ocl)?;
        Ok(BackendMiner {
            search_kernel,
            buffer,
            header_buffer,
            target_buffer,
            queue,
            in_flight: None,
            current_job_id: String::new(),
            waiter_abort: None,
        })
    }

    pub fn find_nonce(
        &mut self,
        settings: &MiningSettings,
        work: &Work,
        log: &Log,
    ) -> Result<Option<u64>, MinerError> {
        use sha2::Digest;

        let base_u64 = (work.nonce_idx as u64).saturating_mul(self.num_nonces_per_search(settings));
        if base_u64 > u32::MAX as u64 {
            log.error(
                "Error: Nonce base overflow, skipping. This could be fixed by lowering \
                           rpc_poll_interval.",
            );
            return Ok(None);
        }
        let base = base_u64 as u32;
        let mut partial_header = [0u8; 84];
        partial_header[..52].copy_from_slice(&work.header[..52]);
        partial_header[52..].copy_from_slice(&sha2::Sha256::digest(&work.header[52..]));
        let mut partial_header_ints = [0u32; 21];
        for (chunk, int) in partial_header.chunks(4).zip(partial_header_ints.iter_mut()) {
            *int = u32::from_be_bytes(chunk.try_into().unwrap());
        }
        self.header_buffer
            .write(&partial_header_ints[..])
            .enq()
            .map_err(MinerError::Ocl)?;
        self.search_kernel
            .set_arg("partial_header", &self.header_buffer)
            .map_err(MinerError::Ocl)?;
        self.search_kernel
            .set_arg("output", &self.buffer)
            .map_err(MinerError::Ocl)?;
        self.search_kernel
            .set_arg("offset", base)
            .map_err(MinerError::Ocl)?;

        // Write target to buffer (convert to u32 array for OpenCL)
        let target_u32: [u32; 8] = unsafe { std::mem::transmute_copy(&work.target) };
        self.target_buffer
            .write(&target_u32[..])
            .enq()
            .map_err(MinerError::Ocl)?;
        self.search_kernel
            .set_arg("target", &self.target_buffer)
            .map_err(MinerError::Ocl)?;

        let mut vec = vec![0; self.buffer.len()];
        self.buffer.write(&vec).enq().map_err(MinerError::Ocl)?;
        let cmd = self
            .search_kernel
            .cmd()
            .global_work_size(settings.kernel_size);
        unsafe {
            cmd.enq().map_err(MinerError::Ocl)?;
        }
        // Explicit flush+finish guarantees the kernel is submitted to the
        // device and completes before we read results back. Without this,
        // solo mining relied on the blocking read's implicit flush, which
        // is unreliable on some Windows OpenCL implementations — especially
        // under continuous back-to-back dispatch (the nonce wrap path from
        // the HEAD~1 solo mining fix).  The stratum path already uses this
        // pattern via its waiter thread (queue.finish() before and after
        // the non-blocking read).
        self.queue.flush().map_err(MinerError::Ocl)?;
        self.queue.finish().map_err(MinerError::Ocl)?;
        self.buffer.read(&mut vec).enq().map_err(MinerError::Ocl)?;
        self.queue.finish().map_err(MinerError::Ocl)?;
        if vec[0x80] != 0 {
            let mut header = work.header;
            for &nonce in &vec[..0x7f] {
                let nonce = nonce.swap_bytes();
                if nonce != 0 {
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

    pub fn list_device_names() -> Vec<String> {
        let platforms = Platform::list();
        let mut device_names = Vec::new();
        for (platform_idx, platform) in platforms.iter().enumerate() {
            let platform_name = platform.name().unwrap_or_else(|_| "<invalid platform>".to_string());
            let devices = Device::list_all(platform).unwrap_or(vec![]);
            for (device_idx, device) in devices.iter().enumerate() {
                let device_name = device.name().unwrap_or_else(|_| "<invalid device>".to_string());
                device_names.push(format!(
                    "[{}{}] {} - {}",
                    platform_idx, device_idx, platform_name, device_name
                ));
            }
        }
        device_names
    }

    fn num_nonces_per_search(&self, settings: &MiningSettings) -> u64 {
        settings.kernel_size as u64 * settings.inner_iter_size as u64
    }

    /// Submit work to the GPU for processing. Non-blocking — enqueues the
    /// kernel, spawns a waiter thread that blocks on `Queue::finish()`, reads
    /// the output buffer, and fires `on_complete`.
    ///
    /// The waiter thread pattern mirrors Metal's `add_completed_handler`
    /// callback. `ocl::Event` is not `Send`, so we cannot use event-based
    /// completion across threads.
    pub fn submit_work(
        &mut self,
        settings: &MiningSettings,
        work: &Work,
        job_id: &str,
        extranonce2: &str,
        ntime: &str,
        on_complete: Box<dyn Fn() + Send + 'static>,
    ) -> Result<(), MinerError> {
        use sha2::Digest;

        if self.in_flight.is_some() {
            return Err(MinerError::Other(
                "GPU is busy, cannot submit work".to_string(),
            ));
        }

        let base_u64 = (work.nonce_idx as u64)
            .saturating_mul(self.num_nonces_per_search(settings));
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
        for (chunk, int) in partial_header
            .chunks(4)
            .zip(partial_header_ints.iter_mut())
        {
            *int = u32::from_be_bytes(chunk.try_into().unwrap());
        }

        // Write buffers
        self.header_buffer
            .write(&partial_header_ints[..])
            .enq()
            .map_err(MinerError::Ocl)?;
        self.search_kernel
            .set_arg("partial_header", &self.header_buffer)
            .map_err(MinerError::Ocl)?;
        self.search_kernel
            .set_arg("output", &self.buffer)
            .map_err(MinerError::Ocl)?;
        self.search_kernel
            .set_arg("offset", base)
            .map_err(MinerError::Ocl)?;

        // Write target to buffer
        let target_u32: [u32; 8] =
            unsafe { std::mem::transmute_copy(&work.target) };
        self.target_buffer
            .write(&target_u32[..])
            .enq()
            .map_err(MinerError::Ocl)?;
        self.search_kernel
            .set_arg("target", &self.target_buffer)
            .map_err(MinerError::Ocl)?;

        // Clear output buffer
        let clear_vec = vec![0u32; self.buffer.len()];
        self.buffer
            .write(&clear_vec)
            .enq()
            .map_err(MinerError::Ocl)?;

        // Enqueue kernel (non-blocking — just places it on the queue)
        let cmd = self
            .search_kernel
            .cmd()
            .global_work_size(settings.kernel_size);
        unsafe {
            cmd.enq().map_err(MinerError::Ocl)?;
        }

        // Flush to kick off execution
        self.queue.flush().map_err(MinerError::Ocl)?;

        // ── Waiter thread ──
        // Clones the queue and buffer for use from a separate thread.
        // Both `ocl::Queue` and `ocl::Buffer` are `Send` (they use
        // inner `Arc`s around the core OpenCL objects).
        let queue = self.queue.clone();
        let output_buffer = self.buffer.clone();
        let completed = Arc::new(AtomicBool::new(false));
        let output_data: Arc<Mutex<Option<Vec<u32>>>> =
            Arc::new(Mutex::new(None));
        let completed_for_thread = completed.clone();
        let output_data_for_thread = output_data.clone();
        let abort_flag = Arc::new(AtomicBool::new(false));
        let abort_for_thread = abort_flag.clone();

        std::thread::Builder::new()
            .name("ocl-gpu-waiter".into())
            .spawn(move || {
                // Block until all previously enqueued commands (kernel)
                // have completed. This replaces Metal's
                // add_completed_handler callback.
                let _ = queue.finish();

                // If this dispatch was aborted by a reset(), discard
                // results without calling on_complete.
                if abort_for_thread.load(Ordering::Acquire) {
                    return;
                }

                // Read output buffer back into host memory.
                let mut vec = vec![0u32; output_buffer.len()];
                let _ = output_buffer.read(&mut vec).enq();
                let _ = queue.finish(); // Ensure read completes

                // Double-check abort flag after reading (race: reset
                // could have happened during the read)
                if abort_for_thread.load(Ordering::Acquire) {
                    return;
                }

                *output_data_for_thread.lock().unwrap() = Some(vec);
                completed_for_thread.store(true, Ordering::Release);
                on_complete();
            })
            .map_err(|e| {
                MinerError::Other(format!(
                    "Failed to spawn GPU waiter thread: {}",
                    e
                ))
            })?;

        self.waiter_abort = Some(abort_flag);
        self.in_flight = Some(InFlight {
            completed,
            output_data,
            job_id: job_id.to_string(),
            extranonce2: extranonce2.to_string(),
            ntime: ntime.to_string(),
            header: work.header,
            target: work.target,
        });

        Ok(())
    }

    /// Poll for completed GPU results. Returns `Ok(None)` if the GPU is still
    /// running, no share met the target, or the result was stale.
    pub fn poll_results(
        &mut self,
        _log: &Log,
    ) -> Result<Option<FoundShare>, MinerError> {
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
        // discard the in-flight results.
        // Only enforce when current_job_id has been explicitly set (non-empty).
        if !self.current_job_id.is_empty()
            && in_flight.job_id != self.current_job_id
        {
            self.in_flight = None;
            return Ok(None);
        }

        // Take output data from the waiter thread
        let output_slice = match in_flight.output_data.lock().unwrap().take() {
            Some(v) => v,
            None => return Ok(None),
        };

        if output_slice.len() <= FOUND || output_slice[FOUND] == 0 {
            return Ok(None);
        }

        for &nonce_val in output_slice.iter().take(NFLAG + 1) {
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
    /// can accept new work after a reconnection. Signals any prior waiter
    /// thread to abort so it doesn't fire a stale on_complete.
    pub fn reset(&mut self) {
        self.in_flight = None;
        self.current_job_id.clear();
        // Signal stale waiter thread to discard results
        if let Some(ref abort) = self.waiter_abort {
            abort.store(true, Ordering::Release);
        }
        self.waiter_abort = None;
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
}
