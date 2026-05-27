mod block;
mod miner;
pub mod settings;
mod sha256;

pub use miner::{FoundShare, Miner, MiningSettings, Work};
pub use settings::ConfigSettings;
pub use sha256::lotus_hash;

use colored::Colorize;
use eyre::Result;

use std::{
    collections::HashMap,
    convert::TryInto,
    fmt::Display,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
    time::{Duration, SystemTime},
};

use bitcoinsuite_bitcoind_stratum::{build_stratum_header, difficulty_to_target};
use bitcoinsuite_core::LotusAddress;
use block::{create_block, Block, GetRawUnsolvedBlockResponse};
use rand::{Rng, SeedableRng};
use reqwest::{RequestBuilder, StatusCode};
use serde::Deserialize;
use serde_json::Value;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::TcpStream,
    sync::{Mutex, MutexGuard},
};

pub struct Server {
    client: reqwest::Client,
    miner: std::sync::Mutex<Miner>,
    node_settings: Mutex<NodeSettings>,
    stratum_settings: Mutex<StratumSettings>,
    block_state: Mutex<BlockState>,
    rng: Mutex<rand::rngs::StdRng>,
    metrics_timestamp: Mutex<SystemTime>,
    metrics_nonces: AtomicU64,
    log: Log,
    report_hashrate_interval: Duration,
}

pub struct NodeSettings {
    pub bitcoind_url: String,
    pub bitcoind_user: String,
    pub bitcoind_password: String,
    pub rpc_poll_interval: u64,
    pub miner_addr: String,
}

pub struct StratumSettings {
    pub stratum_url: Option<String>,
    pub stratum_worker_name: Option<String>,
    pub stratum_password: String,
    pub stratum_extranonce1: String,
    pub stratum_extranonce2_size: usize,
    pub stratum_difficulty: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogStyle {
    Status,      // Cyan - connection/session state
    Work,        // White - job updates
    Difficulty,  // Magenta - difficulty changes
    ShareAccepted,   // Green
    ShareRejected, // Yellow
    ShareErrored,  // Red
    Hashrate,    // Blue
    Block,       // Bright Green + Bold
    Warn,        // Yellow
    Error,       // Red
    Bug,         // Bright Red
    Debug,       // Gray
}

pub struct Log {
    logs: std::sync::RwLock<Vec<LogEntry>>,
    hashrates: std::sync::RwLock<Vec<HashrateEntry>>,
    no_color: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogSeverity {
    Info,
    Warn,
    Error,
    Bug,
}

pub struct LogEntry {
    pub msg: String,
    pub severity: LogSeverity,
    pub timestamp: chrono::DateTime<chrono::Local>,
    pub style: LogStyle,
}

pub struct HashrateEntry {
    pub hashrate: f64,
    pub timestamp: chrono::DateTime<chrono::Local>,
}

struct BlockState {
    current_work: Work,
    current_block: Option<Block>,
    next_block: Option<Block>,
    extra_nonce: u64,
    stratum_job: Option<StratumJob>,
}

#[derive(Debug, Clone)]
struct StratumJob {
    job_id: String,
    ntime_hex_6b: String,
    notify: ParsedNotify,
    share_target_le: [u8; 32],
    extranonce2_counter: u64,
    extranonce2_size: usize,
    /// Tracks which extranonce2 the current header was built with.
    /// Header rebuild is needed when extranonce2_counter != header_extranonce2_counter
    /// or extranonce1 has changed.
    header_extranonce2_counter: u64,
    /// Tracks which extranonce1 the current header was built with.
    /// Header rebuild is needed when this differs from the pool's current extranonce1.
    header_extranonce1: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum PendingRequestKind {
    Subscribe,
    Authorize,
    Submit {
        job_id: String,
        extranonce2: String,
        ntime_hex_6b: String,
        nonce_hex_8b: String,
    },
    Ping,
}

#[derive(Debug, Default)]
struct StratumShareStats {
    accepted: u64,
    rejected: u64,
    errored: u64,
    total_submitted: u64,
}

#[derive(Debug, Default)]
struct StratumHandshakeState {
    subscribed: bool,
    authorized: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ParsedNotify {
    job_id: String,
    prevhash: String,
    coinbase1: String,
    coinbase2: String,
    merkle_branches: Vec<String>,
    version: String,
    nbits: String,
    ntime_hex_6b: String,
    clean_jobs: bool,
    // Lotus-specific extensions
    block_height: i32,
    epoch_hash_hex: String,
    extended_metadata_hash_hex: String,
    block_size: u64,
}

fn is_valid_lotus_identity(s: &str) -> bool {
    s.parse::<LotusAddress>().is_ok()
}

fn parse_notify_params(params: &[Value]) -> Result<ParsedNotify> {
    // Standard stratum params (9) + Lotus extensions (3: height, epoch_hash, extended_metadata_hash)
    if params.len() < 9 {
        return Err(eyre::eyre!("mining.notify params must have length >= 9"));
    }
    let job_id = params[0]
        .as_str()
        .ok_or_else(|| eyre::eyre!("invalid job_id in mining.notify"))?
        .to_string();
    let prevhash = params[1]
        .as_str()
        .ok_or_else(|| eyre::eyre!("invalid prevhash in mining.notify"))?
        .to_string();
    let coinbase1 = params[2]
        .as_str()
        .ok_or_else(|| eyre::eyre!("invalid coinbase1 in mining.notify"))?
        .to_string();
    let coinbase2 = params[3]
        .as_str()
        .ok_or_else(|| eyre::eyre!("invalid coinbase2 in mining.notify"))?
        .to_string();
    let merkle_branches = params[4]
        .as_array()
        .ok_or_else(|| eyre::eyre!("invalid merkle branches in mining.notify"))?
        .iter()
        .map(|v| {
            v.as_str()
                .ok_or_else(|| eyre::eyre!("invalid merkle branch in mining.notify"))
                .map(|s| s.to_string())
        })
        .collect::<Result<Vec<_>>>()?;
    let version = params[5]
        .as_str()
        .ok_or_else(|| eyre::eyre!("invalid version in mining.notify"))?
        .to_string();
    let nbits = params[6]
        .as_str()
        .ok_or_else(|| eyre::eyre!("invalid nbits in mining.notify"))?
        .to_string();
    let ntime_hex_6b = params[7]
        .as_str()
        .ok_or_else(|| eyre::eyre!("invalid ntime in mining.notify"))?
        .to_string();
    let clean_jobs = params[8]
        .as_bool()
        .ok_or_else(|| eyre::eyre!("invalid clean_jobs in mining.notify"))?;

    // Parse Lotus-specific extensions (optional, default to 0/zero-hash for backward compat)
    let block_height = params
        .get(9)
        .and_then(|v| v.as_i64())
        .map(|v| v as i32)
        .unwrap_or(0);
    let epoch_hash_hex = params
        .get(10)
        .and_then(|v| v.as_str())
        .unwrap_or("0000000000000000000000000000000000000000000000000000000000000000")
        .to_string();
    let extended_metadata_hash_hex = params
        .get(11)
        .and_then(|v| v.as_str())
        .unwrap_or("0000000000000000000000000000000000000000000000000000000000000000")
        .to_string();
    let block_size = params.get(12).and_then(|v| v.as_u64()).unwrap_or(0);

    Ok(ParsedNotify {
        job_id,
        prevhash,
        coinbase1,
        coinbase2,
        merkle_branches,
        version,
        nbits,
        ntime_hex_6b,
        clean_jobs,
        block_height,
        epoch_hash_hex,
        extended_metadata_hash_hex,
        block_size,
    })
}

fn format_extranonce2(counter: u64, extranonce2_size: usize) -> Result<String> {
    if extranonce2_size == 0 || extranonce2_size > 8 {
        return Err(eyre::eyre!(
            "unsupported extranonce2_size {}; expected 1..=8",
            extranonce2_size
        ));
    }
    let mut bytes = [0u8; 8];
    bytes.copy_from_slice(&counter.to_be_bytes());
    Ok(hex::encode(&bytes[8 - extranonce2_size..]))
}

pub type ServerRef = Arc<Server>;

impl Server {
    pub fn from_config(config: ConfigSettings, report_hashrate_interval: Duration) -> Self {
        let mining_settings = MiningSettings {
            local_work_size: 256,
            inner_iter_size: 16,
            kernel_size: 1 << config.kernel_size,
            kernel_name: "lotus_og".to_string(),
            sleep: 0,
            gpu_indices: vec![config.gpu_index as usize],
        };
        let miner = Miner::setup(mining_settings.clone()).unwrap();

        let stratum_url = config
            .stratum_url
            .as_ref()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let stratum_worker_name = config
            .stratum_worker_name
            .as_ref()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        Server {
            miner: std::sync::Mutex::new(miner),
            client: reqwest::Client::new(),
            node_settings: Mutex::new(NodeSettings {
                bitcoind_url: config.rpc_url.clone(),
                bitcoind_user: config.rpc_user.clone(),
                bitcoind_password: config.rpc_password.clone(),
                rpc_poll_interval: config.rpc_poll_interval.try_into().unwrap(),
                miner_addr: config.mine_to_address.clone(),
            }),
            stratum_settings: Mutex::new(StratumSettings {
                stratum_url,
                stratum_worker_name,
                stratum_password: config.stratum_password.unwrap_or_else(|| "x".to_string()),
                stratum_extranonce1: "00000000".to_string(),
                stratum_extranonce2_size: 4,
                stratum_difficulty: 1.0,
            }),
            block_state: Mutex::new(BlockState {
                current_work: Work::default(),
                current_block: None,
                next_block: None,
                extra_nonce: 0,
                stratum_job: None,
            }),
            rng: Mutex::new(rand::rngs::StdRng::from_entropy()),
            metrics_timestamp: Mutex::new(SystemTime::now()),
            metrics_nonces: AtomicU64::new(0),
            log: Log::new(config.no_color),
            report_hashrate_interval,
        }
    }

    pub async fn run(self: ServerRef) -> Result<(), Box<dyn std::error::Error>> {
        let stratum_enabled = self
            .stratum_settings
            .lock()
            .await
            .stratum_url
            .as_ref()
            .is_some();
        if stratum_enabled {
            self.log().info("Starting in STRATUM mode");
            run_stratum(self).await
        } else {
            self.log().info("Starting in SOLO JSON-RPC mode");
            run_solo(self).await
        }
    }

    pub async fn node_settings<'a>(&'a self) -> MutexGuard<'a, NodeSettings> {
        self.node_settings.lock().await
    }

    pub async fn stratum_settings<'a>(&'a self) -> MutexGuard<'a, StratumSettings> {
        self.stratum_settings.lock().await
    }

    pub fn miner<'a>(&'a self) -> std::sync::MutexGuard<'a, Miner> {
        self.miner.lock().unwrap()
    }

    pub fn log(&self) -> &Log {
        &self.log
    }

    async fn stratum_worker_full_name(&self) -> Result<String> {
        let miner_addr = self.node_settings.lock().await.miner_addr.clone();
        if miner_addr.trim().is_empty() {
            return Err(eyre::eyre!("mine_to_address must be set for stratum mode"));
        }
        if !is_valid_lotus_identity(&miner_addr) {
            return Err(eyre::eyre!(
                "stratum mode requires mine_to_address in lotus_* format"
            ));
        }
        let worker_name = self
            .stratum_settings
            .lock()
            .await
            .stratum_worker_name
            .clone();
        let full = match worker_name {
            Some(worker) if !worker.is_empty() => format!("{}.{}", miner_addr, worker),
            _ => miner_addr,
        };
        Ok(full)
    }
}

async fn run_solo(server: ServerRef) -> Result<(), Box<dyn std::error::Error>> {
    let t1 = tokio::spawn({
        let server = Arc::clone(&server);
        async move {
            let log = server.log();
            loop {
                if let Err(err) = update_next_block(&server).await {
                    log.error(format!("update_next_block error: {:?}", err));
                }
                let rpc_poll_interval = server.node_settings.lock().await.rpc_poll_interval;
                tokio::time::sleep(Duration::from_secs(rpc_poll_interval)).await;
            }
        }
    });
    let t2 = tokio::spawn({
        let server = Arc::clone(&server);
        async move {
            let log = server.log();
            loop {
                if let Err(err) = mine_some_nonces(Arc::clone(&server)).await {
                    log.error(format!("mine_some_nonces error: {:?}", err));
                }
            }
        }
    });
    t1.await?;
    t2.await?;
    Ok(())
}

async fn run_stratum(server: ServerRef) -> Result<(), Box<dyn std::error::Error>> {
    let mut backoff_secs: u64 = 1;
    loop {
        let stratum_url = server
            .stratum_settings
            .lock()
            .await
            .stratum_url
            .clone()
            .ok_or_else(|| eyre::eyre!("stratum_url is not set"))?;
        server
            .log()
            .status(format!("Connecting to pool: {}", stratum_url));

        match run_stratum_session(Arc::clone(&server), &stratum_url).await {
            Ok(()) => {
                backoff_secs = 1;
                server.log().warn("Pool connection lost, reconnecting");
            }
            Err(err) => {
                server
                    .log()
                    .error(format!("Session error: {}", err));
            }
        }

        // Clear stale GPU in-flight state from the previous session so
        // `is_busy()` doesn't block new work after reconnection.
        server.miner().reset();

        server
            .log()
            .status(format!("Reconnecting in {}s", backoff_secs));
        tokio::time::sleep(Duration::from_secs(backoff_secs)).await;
        backoff_secs = (backoff_secs * 2).min(60);
    }
}

async fn run_stratum_session(server: ServerRef, stratum_url: &str) -> Result<()> {
    let stream = TcpStream::connect(stratum_url).await?;
    let (reader_half, mut writer_half) = stream.into_split();
    let mut reader = BufReader::new(reader_half);
    let mut line = String::new();
    let mut req_id: u64 = 1;
    let mut pending: HashMap<u64, PendingRequestKind> = HashMap::new();
    let mut share_stats = StratumShareStats::default();
    let mut handshake = StratumHandshakeState::default();
    let mut share_timestamps: HashMap<u64, std::time::Instant> = HashMap::new();

    let worker_name = server.stratum_worker_full_name().await?;
    let stratum_password = server
        .stratum_settings
        .lock()
        .await
        .stratum_password
        .clone();

    let subscribe_id = req_id;
    req_id += 1;
    pending.insert(subscribe_id, PendingRequestKind::Subscribe);
    let subscribe = serde_json::json!({
        "id": subscribe_id,
        "method": "mining.subscribe",
        "params": []
    });
    writer_half
        .write_all(format!("{}\n", subscribe).as_bytes())
        .await?;
    server.log().debug("Sent mining.subscribe");

    let mut extranonce_sub_sent = false;
    let mut authorize_sent = false;
    let mut last_outbound = std::time::Instant::now();

    // Event-driven GPU completion: the Metal callback fires this Notify
    // when a GPU dispatch finishes, waking the select loop.
    let gpu_waker = Arc::new(tokio::sync::Notify::new());
    // Tracks whether the initial GPU dispatch has been submitted.
    // After the first dispatch, the Notify drives all subsequent ones.
    let mut first_work_submitted = false;

    loop {
        line.clear();
        tokio::select! {
            read = reader.read_line(&mut line) => {
                let n = read?;
                if n == 0 {
                    return Err(eyre::eyre!("stratum socket closed"));
                }
                if line.len() > 8192 {
                    return Err(eyre::eyre!("stratum line exceeds 8192 bytes"));
                }
                let trimmed = line.trim_end();
                if trimmed.is_empty() {
                    continue;
                }
                handle_stratum_line(
                    &server,
                    trimmed,
                    &mut pending,
                    &mut share_stats,
                    &mut handshake,
                    &mut share_timestamps,
                    &worker_name,
                )
                .await?;

                // When mining.notify updates the stratum job, sync the active
                // job_id into the miner so stale in-flight dispatches are discarded.
                if handshake.authorized {
                    if let Some(job) = server.block_state.lock().await.stratum_job.clone() {
                        server.miner().set_current_job_id(&job.job_id);
                    }

                    // Keep trying to submit the first GPU dispatch until it succeeds.
                    // stratum_submit_gpu_work returns Ok(false) when no stratum job
                    // is available yet (notify hasn't arrived). Only mark first_work_submitted
                    // after a dispatch is actually enqueued.
                    if !first_work_submitted {
                        let waker = gpu_waker.clone();
                        let submitted = stratum_submit_gpu_work(&server, waker).await?;
                        if submitted {
                            server.log().info("GPU mining started");
                            first_work_submitted = true;
                        }
                    }
                }

                if handshake.subscribed && !extranonce_sub_sent {
                    let extranonce_sub = serde_json::json!({
                        "id": req_id,
                        "method": "mining.extranonce.subscribe",
                        "params": []
                    });
                    req_id += 1;
                    writer_half
                        .write_all(format!("{}\n", extranonce_sub).as_bytes())
                        .await?;
                    extranonce_sub_sent = true;
                    last_outbound = std::time::Instant::now();
                    server.log().debug("Sent mining.extranonce.subscribe");
                }
                if handshake.subscribed && !authorize_sent {
                    let authorize_id = req_id;
                    req_id += 1;
                    pending.insert(authorize_id, PendingRequestKind::Authorize);
                    let authorize = serde_json::json!({
                        "id": authorize_id,
                        "method": "mining.authorize",
                        "params": [worker_name, stratum_password]
                    });
                    writer_half
                        .write_all(format!("{}\n", authorize).as_bytes())
                        .await?;
                    authorize_sent = true;
                    last_outbound = std::time::Instant::now();
                    server.log().debug("Sent mining.authorize");
                }
            }
            _ = gpu_waker.notified() => {
                if !handshake.authorized {
                    continue;
                }

                let log = server.log();

                // 1. Collect results from the completed GPU dispatch
                let share = {
                    let mut miner = server.miner.lock().unwrap();
                    let result = miner.poll_results(log)?;
                    drop(miner);
                    result
                };

                // 2. Submit valid share to pool
                if let Some(share) = share {
                    let submit_id = req_id;
                    req_id += 1;
                    let submit = serde_json::json!({
                        "id": submit_id,
                        "method": "mining.submit",
                        "params": [
                            server.stratum_worker_full_name().await?,
                            share.job_id,
                            share.extranonce2,
                            share.ntime,
                            share.nonce_hex,
                        ]
                    });
                    writer_half
                        .write_all(format!("{}\n", submit).as_bytes())
                        .await?;
                    pending.insert(submit_id, PendingRequestKind::Submit {
                        job_id: share.job_id,
                        extranonce2: share.extranonce2,
                        ntime_hex_6b: share.ntime,
                        nonce_hex_8b: share.nonce_hex,
                    });
                    share_timestamps.insert(submit_id, std::time::Instant::now());
                    share_stats.total_submitted += 1;
                    last_outbound = std::time::Instant::now();
                }

                // Prune stale pending entries after each share submission
                prune_pending(
                    &mut pending,
                    &mut share_timestamps,
                    std::time::Instant::now()
                        - std::time::Duration::from_secs(300),
                );

                // 3. Submit next GPU work (non-blocking, always keeps GPU fed)
                let waker = gpu_waker.clone();
                stratum_submit_gpu_work(&server, waker).await?;
            }
        }

        // Ping keepalive: send if no outbound activity for 30s
        if handshake.authorized && last_outbound.elapsed() >= Duration::from_secs(30) {
            let ping_id = req_id;
            req_id += 1;
            let ping = serde_json::json!({
                "id": ping_id,
                "method": "mining.ping",
                "params": []
            });
            writer_half
                .write_all(format!("{}\n", ping).as_bytes())
                .await?;
            pending.insert(ping_id, PendingRequestKind::Ping);
            last_outbound = std::time::Instant::now();
            server.log().debug(format!("Sent mining.ping id={}", ping_id));
        }
    }
}

async fn handle_stratum_line(
    server: &Server,
    line: &str,
    pending: &mut HashMap<u64, PendingRequestKind>,
    share_stats: &mut StratumShareStats,
    handshake: &mut StratumHandshakeState,
    share_timestamps: &mut HashMap<u64, std::time::Instant>,
    worker_name: &str,
) -> Result<()> {
    // Periodically prune stale pending entries to prevent unbounded
    // memory growth when share/ping responses are occasionally lost.
    prune_pending(
        pending,
        share_timestamps,
        std::time::Instant::now()
            - std::time::Duration::from_secs(300),
    );

    let v: Value = serde_json::from_str(line)?;

    if let Some(method) = v.get("method").and_then(|m| m.as_str()) {
        match method {
            "mining.set_difficulty" => {
                let diff = v
                    .get("params")
                    .and_then(|p| p.as_array())
                    .and_then(|a| a.first())
                    .and_then(|d| d.as_f64())
                    .unwrap();
                server.stratum_settings.lock().await.stratum_difficulty = diff;
                server.log().difficulty(format!("Difficulty set: {}", diff));
            }
            "mining.set_extranonce" => {
                let params = v
                    .get("params")
                    .and_then(|p| p.as_array())
                    .ok_or_else(|| eyre::eyre!("invalid mining.set_extranonce params"))?;
                if params.len() != 2 {
                    return Err(eyre::eyre!(
                        "mining.set_extranonce params must have length 2"
                    ));
                }
                let extranonce1 = params[0]
                    .as_str()
                    .ok_or_else(|| eyre::eyre!("invalid extranonce1 in mining.set_extranonce"))?
                    .to_string();
                let extranonce2_size = params[1].as_u64().ok_or_else(|| {
                    eyre::eyre!("invalid extranonce2_size in mining.set_extranonce")
                })? as usize;
                let mut settings = server.stratum_settings.lock().await;
                settings.stratum_extranonce1 = extranonce1.clone();
                settings.stratum_extranonce2_size = extranonce2_size;
                server.log().debug(format!(
                    "set_extranonce: extranonce1={} size={}",
                    extranonce1, extranonce2_size
                ));
            }
            "mining.notify" => {
                if !handshake.subscribed {
                    return Err(eyre::eyre!("received mining.notify before subscribe"));
                }
                if !handshake.authorized {
                    server.log().debug("received mining.notify before authorize; queueing");
                }
                let params = v
                    .get("params")
                    .and_then(|p| p.as_array())
                    .ok_or_else(|| eyre::eyre!("invalid mining.notify params"))?;
                let parsed = parse_notify_params(params)?;
                let settings = server.stratum_settings.lock().await;
                let extranonce1 = settings.stratum_extranonce1.clone();
                // difficulty_to_target returns big-endian, but Work expects LE
                let target_be = difficulty_to_target(settings.stratum_difficulty)?;
                let mut share_target_le = [0u8; 32];
                share_target_le.copy_from_slice(&target_be);
                share_target_le.reverse(); // Convert BE to LE for Work
                let extranonce2_size = settings.stratum_extranonce2_size;
                drop(settings);

                let extranonce2 = format_extranonce2(0, extranonce2_size)?;

                let header_vec = build_stratum_header(
                    &parsed.coinbase1,
                    &extranonce1,
                    &extranonce2,
                    &parsed.coinbase2,
                    &parsed.merkle_branches,
                    &parsed.prevhash,
                    &parsed.version,
                    &parsed.nbits,
                    &parsed.ntime_hex_6b,
                    "0000000000000000",
                    Some(parsed.block_height),
                    Some(&parsed.epoch_hash_hex),
                    Some(&parsed.extended_metadata_hash_hex),
                    Some(parsed.block_size),
                )?;
                let header_160: [u8; 160] = header_vec
                    .as_slice()
                    .try_into()
                    .map_err(|_| eyre::eyre!("invalid header length"))?;

                let mut block_state = server.block_state.lock().await;
                block_state.current_work = Work::from_header(header_160, share_target_le);
                if parsed.clean_jobs {
                    block_state.current_work.nonce_idx = 0;
                }
                let parsed_job_id = parsed.job_id.clone();
                let parsed_clean_jobs = parsed.clean_jobs;
                let parsed_block_height = parsed.block_height;
                block_state.stratum_job = Some(StratumJob {
                    job_id: parsed_job_id.clone(),
                    ntime_hex_6b: parsed.ntime_hex_6b.clone(),
                    notify: parsed.clone(),
                    share_target_le,
                    extranonce2_counter: 0,
                    extranonce2_size,
                    header_extranonce2_counter: 0,
                    header_extranonce1: String::new(),
                });
                drop(block_state);
                let clean_str = if parsed_clean_jobs { "yes" } else { "no" };
                let height_str = if parsed_block_height > 0 {
                    format!(" height:{}", parsed_block_height)
                } else {
                    String::new()
                };
                server.log().work(format!(
                    "New job #{}{} | clean: {}", parsed_job_id, height_str, clean_str
                ));
            }
            _ => {}
        }
        return Ok(());
    }

    let id = v.get("id").and_then(|id| id.as_u64()).unwrap_or(0);
    let kind = pending.remove(&id);
    let err = v.get("error");

    match kind {
        Some(PendingRequestKind::Subscribe) => {
            if err.is_some() && !err.is_none_or(|e| e.is_null()) {
                return Err(eyre::eyre!("mining.subscribe failed: {}", err.unwrap()));
            }
            let extranonce1 = v
                .get("result")
                .and_then(|r| r.as_array())
                .and_then(|a| a.get(1))
                .and_then(|s| s.as_str())
                .unwrap_or("00000000")
                .to_string();
            let extranonce2_size = v
                .get("result")
                .and_then(|r| r.as_array())
                .and_then(|a| a.get(2))
                .and_then(|n| n.as_u64())
                .unwrap_or(4) as usize;
            let mut settings = server.stratum_settings.lock().await;
            settings.stratum_extranonce1 = extranonce1;
            settings.stratum_extranonce2_size = extranonce2_size;
            handshake.subscribed = true;
            server.log().status(format!("Subscribed ✓ | extranonce2_size: {}", extranonce2_size));
        }
        Some(PendingRequestKind::Authorize) => {
            if err.is_some() && !err.is_none_or(|e| e.is_null()) {
                return Err(eyre::eyre!("mining.authorize failed: {}", err.unwrap()));
            }
            let ok = v.get("result").and_then(|r| r.as_bool()).unwrap_or(false);
            if ok {
                handshake.authorized = true;
                server.log().status(format!("Authorized ✓ | worker: {}", worker_name));
            } else {
                return Err(eyre::eyre!("mining.authorize rejected by server"));
            }
        }
        Some(PendingRequestKind::Submit {
            job_id,
            extranonce2: _,
            ntime_hex_6b: _,
            nonce_hex_8b: _,
        }) => {
            let share_num = share_stats.total_submitted;
            let latency_ms = share_timestamps
                .remove(&id)
                .map(|t| t.elapsed().as_millis() as u64)
                .unwrap_or(0);

            // Extract a human-readable reason from the stratum error field.
            // Pools return error as [code, "message", null] or sometimes just a string.
            let extract_reason = || -> String {
                let Some(err_val) = err else {
                    return "unknown".to_string();
                };
                // Try to pull the message string from [code, "message", null]
                if let Some(arr) = err_val.as_array() {
                    if arr.len() >= 2 {
                        if let Some(msg) = arr[1].as_str() {
                            return msg.to_string();
                        }
                    }
                }
                // Fallback: use the raw error string
                err_val.to_string()
            };

            let classify_rejection = |reason: &str| -> &'static str {
                let r = reason.to_lowercase();
                if r.contains("low difficulty") || r.contains("difficulty") {
                    "low_difficulty"
                } else if r.contains("stale") || r.contains("job not found") {
                    "stale_job"
                } else if r.contains("duplicate") {
                    "duplicate_share"
                } else if r.contains("invalid") || r.contains("wrong") {
                    "invalid_share"
                } else if r.contains("unauthorized") {
                    "unauthorized_worker"
                } else if r.contains("ntime") {
                    "ntime_mismatch"
                } else if r.contains("merkle") || r.contains("mrklroot") {
                    "bad_merkle_root"
                } else if r.contains("block-submit") || r.contains("high-hash") {
                    "node_rejected"
                } else if r.contains("unsupported") {
                    "unsupported"
                } else {
                    "other"
                }
            };

            // Check `result` first — it is the authoritative indicator of share status.
            // - result=true  → accepted (error is null)
            // - result=false → rejected (error contains the rejection reason)
            // - result=null  → errored (protocol/server error, no share evaluation)
            if let Some(result_bool) = v.get("result").and_then(|r| r.as_bool()) {
                if result_bool {
                    share_stats.accepted += 1;
                    let totals = format!("total: {}✓ / {}✗ / {}!",
                        share_stats.accepted, share_stats.rejected, share_stats.errored);
                    server.log().share_accepted(format!(
                        "#{} accepted | job:{} | {}ms | {}",
                        share_num, job_id, latency_ms, totals
                    ));
                } else {
                    share_stats.rejected += 1;
                    let reason = extract_reason();
                    let category = classify_rejection(&reason);
                    let totals = format!("total: {}✓ / {}✗ / {}!",
                        share_stats.accepted, share_stats.rejected, share_stats.errored);
                    server.log().share_rejected(format!(
                        "#{} rejected | job:{} | reason:{} ({}) | {}ms | {}",
                        share_num, job_id, category, reason, latency_ms, totals
                    ));
                }
            } else if err.is_some() && !err.is_none_or(|e| e.is_null()) {
                // result is null/missing and error is set → genuine protocol error
                share_stats.errored += 1;
                let totals = format!("total: {}✓ / {}✗ / {}!",
                    share_stats.accepted, share_stats.rejected, share_stats.errored);
                server.log().share_errored(format!(
                    "#{} errored | job:{} | error:{} | {}ms | {}",
                    share_num, job_id, err.unwrap(), latency_ms, totals
                ));
            } else {
                // Neither result nor error present → malformed response
                share_stats.errored += 1;
                let totals = format!("total: {}✓ / {}✗ / {}!",
                    share_stats.accepted, share_stats.rejected, share_stats.errored);
                server.log().share_errored(format!(
                    "#{} invalid_response | job:{} | {}ms | {}",
                    share_num, job_id, latency_ms, totals
                ));
            }
        }
        Some(PendingRequestKind::Ping) => {
            if err.is_some() && !err.is_none_or(|e| e.is_null()) {
                server.log().warn(format!(
                    "mining.ping error id={} error={}",
                    id,
                    err.unwrap()
                ));
            }
        }
        None => {
            if err.is_some() && !err.is_none_or(|e| e.is_null()) {
                server.log().warn(format!(
                    "Uncorrelated stratum response id={} error={}",
                    id,
                    err.unwrap()
                ));
            }
        }
    }

    Ok(())
}

// ── mine_some_nonces_stratum was removed ──
// Its functionality was split into:
//   1. stratum_submit_gpu_work() — prepares and dispatches GPU work
//      (non-blocking, event-driven via add_completed_handler)
//   2. run_stratum_session GPU branch — collects results and submits
//      shares when the gpu_waker Notify fires
//
// The old function used spawn_blocking + wait_until_completed, which
// blocked the select loop for 15-40ms per dispatch, causing 8-10%
// stale shares. The new design eliminates blocking entirely.

/// Remove stale entries from the pending/response tracking maps.
///
/// Stratum responses can occasionally be lost (pool drops a TCP segment,
/// connection reset, etc.). Over a long-running session the `pending`
/// request map and `share_timestamps` can accumulate unbounded entries.
/// This function prunes entries whose submission timestamp is older than
/// `deadline`.
///
/// Entries in `pending` without a corresponding `share_timestamps` entry
/// (e.g. subscribe, authorize, ping) are left alone since they are few and
/// their responses are nearly always received.
fn prune_pending(
    pending: &mut HashMap<u64, PendingRequestKind>,
    share_timestamps: &mut HashMap<u64, std::time::Instant>,
    deadline: std::time::Instant,
) {
    let stale: Vec<u64> = share_timestamps
        .iter()
        .filter(|(_, ts)| **ts < deadline)
        .map(|(id, _)| *id)
        .collect();
    for id in stale {
        pending.remove(&id);
        share_timestamps.remove(&id);
    }
}

/// Determine whether the stratum header needs to be rebuilt before the
/// next GPU dispatch.
///
/// Rebuild is required when either:
/// - `extranonce2_counter` has advanced since the last build (covers new nonces)
/// - The pool's current `extranonce1` differs from the one the header was
///   built with (e.g., after a `mining.set_extranonce` mid-session)
fn needs_header_rebuild(
    extranonce2_counter: u64,
    header_extranonce2_counter: u64,
    extranonce1: &str,
    header_extranonce1: &str,
) -> bool {
    extranonce2_counter != header_extranonce2_counter
        || extranonce1 != header_extranonce1
}

/// Determine whether the `extranonce2` counter should be incremented after
/// the current GPU dispatch.
///
/// Increment is needed when the nonce range for this dispatch would cross the
/// 32-bit boundary (meaning the next dispatch would overlap previously searched
/// space without a fresh extranonce2).
///
/// The old code used `next_nonce_idx.wrapping_add(1) * num_nonces`, which
/// fails when `nonce_idx` wraps around — producing `searched_after = 0` and
/// never triggering the increment. This version uses `saturating_add` on the
/// actual searched range before and after this dispatch.
fn should_increment_extranonce2(
    nonce_idx: u32,
    num_nonces: u64,
) -> bool {
    let searched_before = (nonce_idx as u64).saturating_mul(num_nonces);
    let searched_after = searched_before.saturating_add(num_nonces);
    searched_before <= u32::MAX as u64 && searched_after > u32::MAX as u64
}

/// Prepare and submit GPU work for stratum mining.
///
/// Captures the current block state, rebuilds the stratum header if
/// extranonce2 has advanced, generates a random big_nonce, and submits
/// a non-blocking GPU dispatch. The `gpu_waker` is triggered on completion.
///
/// Returns `Ok(true)` if a GPU dispatch was submitted, `Ok(false)` if skipped
/// (no stratum job available or GPU already busy).
/// This replaces the blocking `mine_some_nonces_stratum` path. The GPU
/// completion is handled event-driven in `run_stratum_session`.
async fn stratum_submit_gpu_work(
    server: &ServerRef,
    gpu_waker: Arc<tokio::sync::Notify>,
) -> Result<bool> {
    let log = server.log();

    // Don't submit if the GPU is already processing a dispatch.
    // Prevents double-submission when a TCP message arrives while GPU is busy.
    {
        let miner = server.miner.lock().unwrap();
        if miner.is_busy() {
            return Ok(false);
        }
    }

    let mut block_state = server.block_state.lock().await;
    let Some(mut job) = block_state.stratum_job.clone() else {
        return Ok(false);
    };

    let extranonce2 =
        format_extranonce2(job.extranonce2_counter, job.extranonce2_size)?;
    let settings = server.stratum_settings.lock().await;
    let extranonce1 = settings.stratum_extranonce1.clone();
    drop(settings);

    // Rebuild header only when extranonce2 advances
    // Rebuild header when extranonce2 advances or extranonce1 changes.
    // The latter happens when the pool sends mining.set_extranonce mid-session.
    let need_header_rebuild = needs_header_rebuild(
        job.extranonce2_counter,
        job.header_extranonce2_counter,
        &extranonce1,
        &job.header_extranonce1,
    );

    if need_header_rebuild {
        let header_vec = build_stratum_header(
            &job.notify.coinbase1,
            &extranonce1,
            &extranonce2,
            &job.notify.coinbase2,
            &job.notify.merkle_branches,
            &job.notify.prevhash,
            &job.notify.version,
            &job.notify.nbits,
            &job.notify.ntime_hex_6b,
            "0000000000000000",
            Some(job.notify.block_height),
            Some(&job.notify.epoch_hash_hex),
            Some(&job.notify.extended_metadata_hash_hex),
            Some(job.notify.block_size),
        )?;
        let header_160: [u8; 160] = header_vec
            .as_slice()
            .try_into()
            .map_err(|_| eyre::eyre!("invalid header length"))?;
        block_state.current_work =
            Work::from_header(header_160, job.share_target_le);
        job.header_extranonce2_counter = job.extranonce2_counter;
        job.header_extranonce1 = extranonce1.clone();
    }

    let mut work = block_state.current_work;
    let big_nonce = server.rng.lock().await.gen();
    work.set_big_nonce(big_nonce);

    let num_nonces = server.miner().num_nonces_per_search();

    // Update nonce_idx and extranonce2 for next submission
    let should_increment_extranonce2 = should_increment_extranonce2(
        block_state.current_work.nonce_idx,
        num_nonces,
    );

    if should_increment_extranonce2 {
        job.extranonce2_counter = job.extranonce2_counter.wrapping_add(1);
        block_state.current_work.nonce_idx = 0;
    } else {
        block_state.current_work.nonce_idx =
            block_state.current_work.nonce_idx.wrapping_add(1);
    }
    block_state.stratum_job = Some(job.clone());

    drop(block_state);

    // Submit non-blocking GPU dispatch
    let waker = gpu_waker.clone();
    let on_complete: Box<dyn Fn() + Send + 'static> = Box::new(move || {
        waker.notify_one();
    });

    {
        let mut miner = server.miner.lock().unwrap();
        miner.set_current_job_id(&job.job_id);
        miner.submit_work(
            &work,
            &job.job_id,
            &extranonce2,
            &job.ntime_hex_6b,
            on_complete,
        )?;
    }

    // Track hashrate metrics
    server
        .metrics_nonces
        .fetch_add(num_nonces, Ordering::AcqRel);
    update_hashrate(server.as_ref(), log).await;

    Ok(true)
}

async fn update_hashrate(server: &Server, log: &Log) {
    let mut timestamp = server.metrics_timestamp.lock().await;
    let elapsed = match SystemTime::now().duration_since(*timestamp) {
        Ok(elapsed) => elapsed,
        Err(err) => {
            log.bug(format!(
                "BUG: Elapsed time error: {}. Contact the developers.",
                err
            ));
            return;
        }
    };
    if elapsed > server.report_hashrate_interval {
        let num_nonces = server.metrics_nonces.load(Ordering::Acquire);
        let hashrate = num_nonces as f64 / elapsed.as_secs_f64();
        log.report_hashrate(hashrate);
        log.hashrate(format!("{:.2} MH/s", hashrate / 1_000_000.0));
        server.metrics_nonces.store(0, Ordering::Release);
        *timestamp = SystemTime::now();
    }
}

async fn init_request(server: &Server) -> RequestBuilder {
    let node_settings = server.node_settings.lock().await;
    server.client.post(&node_settings.bitcoind_url).basic_auth(
        &node_settings.bitcoind_user,
        Some(&node_settings.bitcoind_password),
    )
}

fn display_hash(hash: &[u8]) -> String {
    let mut hash = hash.to_vec();
    hash.reverse();
    hex::encode(&hash)
}

async fn update_next_block(server: &Server) -> Result<(), Box<dyn std::error::Error>> {
    let log = server.log();
    let response = init_request(&server)
        .await
        .body(format!(
            r#"{{"method":"getrawunsolvedblock","params":["{}"]}}"#,
            server.node_settings.lock().await.miner_addr
        ))
        .send()
        .await?;
    let status = response.status();
    let response_str = response.text().await?;
    let response: Result<GetRawUnsolvedBlockResponse, _> = serde_json::from_str(&response_str);
    let response = match response {
        Ok(response) => response,
        Err(_) => {
            log.error(format!(
                "getrawunsolvedblock failed ({}): {}",
                status, response_str
            ));
            if status == StatusCode::UNAUTHORIZED {
                log.error("It seems you specified the wrong username/password");
            }
            return Ok(());
        }
    };
    let mut block_state = server.block_state.lock().await;
    let unsolved_block = match response.result {
        Some(unsolved_block) => unsolved_block,
        None => {
            log.error(format!(
                "getrawunsolvedblock failed: {}",
                response.error.unwrap_or("unknown error".to_string())
            ));
            return Ok(());
        }
    };
    let block = create_block(&unsolved_block);
    if let Some(current_block) = &block_state.current_block {
        if current_block.prev_hash() != block.prev_hash() {
            log.info(format!(
                "Switched to new chain tip: {}",
                display_hash(&block.prev_hash())
            ));
        }
    } else {
        log.info(format!(
            "Started mining on chain tip: {}",
            display_hash(&block.prev_hash())
        ));
    }
    block_state.extra_nonce += 1;
    block_state.next_block = Some(block);
    Ok(())
}

/// SOLO MINING PATH (not stratum): Uses the original blocking `find_nonce`
/// because there is no pool to reject stale shares. The simpler synchronous
/// pattern is fine here. If solo mining also needs event-driven dispatch,
/// switch to `submit_work` + `poll_results`.
async fn mine_some_nonces(server: ServerRef) -> Result<()> {
    let log = server.log();
    let mut block_state = server.block_state.lock().await;
    if let Some(next_block) = block_state.next_block.take() {
        block_state.current_work = Work::from_header(next_block.header, next_block.target);
        block_state.current_block = Some(next_block);
    }
    if block_state.current_block.is_none() {
        return Ok(());
    }
    let mut work = block_state.current_work;
    let big_nonce = server.rng.lock().await.gen();
    work.set_big_nonce(big_nonce);
    drop(block_state);
    let (nonce, num_nonces_per_search) = tokio::task::spawn_blocking({
        let server = Arc::clone(&server);
        move || {
            let mut miner = server.miner.lock().unwrap();
            if !miner.has_nonces_left(&work) {
                return Ok((None, 0));
            }
            miner
                .find_nonce(&work, server.log())
                .map(|nonce| (nonce, miner.num_nonces_per_search()))
        }
    })
    .await
    .unwrap()?;
    let mut block_state = server.block_state.lock().await;
    if let Some(nonce) = nonce {
        work.set_big_nonce(nonce);
        log.info(format!("Block hash below target with nonce: {}", nonce));
        if let Some(mut block) = block_state.current_block.take() {
            block.header = *work.header();
            if let Err(err) = submit_block(&server, &block).await {
                log.error(format!(
                    "submit_block error: {:?}. This could be a connection issue.",
                    err
                ));
            }
        } else {
            log.bug("BUG: Found nonce but no block! Contact the developers.");
        }
    }

    // Nonce space exhausted in the lower 32-bit search window — wrap back
    // to 0 instead of stopping.  set_big_nonce at the top of the next
    // invocation randomizes the upper 32 bits of nNonce (bytes 48-51),
    // giving each wrap epoch a unique hash context for all 2³² nonces.
    if num_nonces_per_search == 0 {
        block_state.current_work.nonce_idx = 0;
        return Ok(());
    }

    block_state.current_work.nonce_idx = block_state.current_work.nonce_idx.wrapping_add(1);
    server
        .metrics_nonces
        .fetch_add(num_nonces_per_search, Ordering::AcqRel);
    update_hashrate(server.as_ref(), log).await;
    Ok(())
}

async fn submit_block(server: &Server, block: &Block) -> Result<(), Box<dyn std::error::Error>> {
    #[derive(Deserialize)]
    struct SubmitBlockResponse {
        result: Option<String>,
    }
    let log = server.log();
    let mut serialized_block = block.header.to_vec();
    serialized_block.extend_from_slice(&block.body);
    let response = init_request(server)
        .await
        .body(format!(
            r#"{{"method":"submitblock","params":[{:?}]}}"#,
            hex::encode(&serialized_block)
        ))
        .send()
        .await?;
    let response: SubmitBlockResponse = serde_json::from_str(&response.text().await?)?;
    match response.result {
        None => log.info("BLOCK ACCEPTED!"),
        Some(reason) => {
            log.error(format!("REJECTED BLOCK: {}", reason));
            if reason == "inconclusive" {
                log.warn(
                    "This is an orphan race; might be fixed by lowering rpc_poll_interval or \
                          updating to the newest lotus-gpu-miner.",
                );
            } else {
                log.error(
                    "Something is misconfigured; make sure you run the latest \
                          lotusd/Lotus-QT and lotus-gpu-miner.",
                );
            }
        }
    }
    Ok(())
}

impl Log {
    pub fn new(no_color: bool) -> Self {
        Log {
            logs: std::sync::RwLock::new(Vec::new()),
            hashrates: std::sync::RwLock::new(Vec::new()),
            no_color,
        }
    }

    pub fn log(&self, entry: impl Into<LogEntry>) {
        let mut logs = self.logs.write().unwrap();
        let entry = entry.into();
        println!("{}", entry.display(self.no_color));
        logs.push(entry);
    }

    pub fn log_str(&self, msg: impl ToString, severity: LogSeverity, style: LogStyle) {
        self.log(LogEntry {
            msg: msg.to_string(),
            severity,
            timestamp: chrono::Local::now(),
            style,
        })
    }

    pub fn info(&self, msg: impl ToString) {
        self.log_str(msg, LogSeverity::Info, LogStyle::Status)
    }

    pub fn warn(&self, msg: impl ToString) {
        self.log_str(msg, LogSeverity::Warn, LogStyle::Warn)
    }

    pub fn error(&self, msg: impl ToString) {
        self.log_str(msg, LogSeverity::Error, LogStyle::Error)
    }

    pub fn bug(&self, msg: impl ToString) {
        self.log_str(msg, LogSeverity::Bug, LogStyle::Bug)
    }

    // Styled logging methods
    pub fn status(&self, msg: impl ToString) {
        self.log_str(msg, LogSeverity::Info, LogStyle::Status)
    }

    pub fn work(&self, msg: impl ToString) {
        self.log_str(msg, LogSeverity::Info, LogStyle::Work)
    }

    pub fn difficulty(&self, msg: impl ToString) {
        self.log_str(msg, LogSeverity::Info, LogStyle::Difficulty)
    }

    pub fn share_accepted(&self, msg: impl ToString) {
        self.log_str(msg, LogSeverity::Info, LogStyle::ShareAccepted)
    }

    pub fn share_rejected(&self, msg: impl ToString) {
        self.log_str(msg, LogSeverity::Warn, LogStyle::ShareRejected)
    }

    pub fn share_errored(&self, msg: impl ToString) {
        self.log_str(msg, LogSeverity::Warn, LogStyle::ShareErrored)
    }

    pub fn hashrate(&self, msg: impl ToString) {
        self.log_str(msg, LogSeverity::Info, LogStyle::Hashrate)
    }

    pub fn block(&self, msg: impl ToString) {
        self.log_str(msg, LogSeverity::Info, LogStyle::Block)
    }

    pub fn debug(&self, msg: impl ToString) {
        self.log_str(msg, LogSeverity::Info, LogStyle::Debug)
    }

    pub fn get_logs_and_clear(&self) -> Vec<LogEntry> {
        let mut logs = self.logs.write().unwrap();
        logs.drain(..).collect()
    }

    pub fn report_hashrate(&self, hashrate: f64) {
        let mut hashrates = self.hashrates.write().unwrap();
        hashrates.push(HashrateEntry {
            hashrate,
            timestamp: chrono::Local::now(),
        });
    }

    pub fn hashrates<'a>(&'a self) -> std::sync::RwLockReadGuard<'a, Vec<HashrateEntry>> {
        self.hashrates.read().unwrap()
    }
}

impl LogEntry {
    pub fn display(&self, no_color: bool) -> String {
        let time_str = self.timestamp.format("%H:%M:%S").to_string();
        let style_str = self.style_label();
        let msg = &self.msg;

        let formatted = format!("[{}] [{}] {}", time_str, style_str, msg);

        if no_color {
            formatted
        } else {
            match self.style {
                LogStyle::Status => formatted.cyan().to_string(),
                LogStyle::Work => formatted.bright_white().to_string(),
                LogStyle::Difficulty => formatted.truecolor(255, 0, 255).to_string(),
                LogStyle::ShareAccepted => formatted.green().to_string(),
                LogStyle::ShareRejected => formatted.yellow().to_string(),
                LogStyle::ShareErrored => formatted.red().to_string(),
                LogStyle::Hashrate => formatted.blue().to_string(),
                LogStyle::Block => formatted.bright_green().bold().to_string(),
                LogStyle::Warn => formatted.yellow().to_string(),
                LogStyle::Error => formatted.red().to_string(),
                LogStyle::Bug => formatted.bright_red().bold().to_string(),
                LogStyle::Debug => formatted.truecolor(128, 128, 128).to_string(),
            }
        }
    }

    fn style_label(&self) -> &'static str {
        match self.style {
            LogStyle::Status => "STATUS",
            LogStyle::Work => "WORK",
            LogStyle::Difficulty => "DIFF",
            LogStyle::ShareAccepted => "SHARE ✓",
            LogStyle::ShareRejected => "SHARE ✗",
            LogStyle::ShareErrored => "SHARE !",
            LogStyle::Hashrate => "HASHRATE",
            LogStyle::Block => "BLOCK",
            LogStyle::Warn => "WARN",
            LogStyle::Error => "ERROR",
            LogStyle::Bug => "BUG",
            LogStyle::Debug => "DEBUG",
        }
    }
}

impl Display for LogEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.display(false))
    }
}

impl Display for HashrateEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} Hashrate {:.3} MH/s",
            self.timestamp.to_rfc3339(),
            self.hashrate / 1_000_000.0
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lotus_identity_requires_prefix_and_payload() {
        assert!(is_valid_lotus_identity(
            "lotus_16PSJNf1EDEfGvaYzaXJCJZrXH4pgiTo7kyW61iGi"
        ));
        assert!(!is_valid_lotus_identity("lotus_"));
        assert!(!is_valid_lotus_identity("ecash:q..."));
    }

    #[test]
    fn parse_notify_params_validates_shape() {
        let params = vec![
            Value::String("job-1".to_string()),
            Value::String("00".repeat(32)),
            Value::String("11".repeat(10)),
            Value::String("22".repeat(10)),
            Value::Array(vec![]),
            Value::String("01000000".to_string()),
            Value::String("ffff001d".to_string()),
            Value::String("aabbccddeeff".to_string()),
            Value::Bool(true),
        ];

        let parsed = parse_notify_params(&params).unwrap();
        assert_eq!(parsed.job_id, "job-1");
        assert_eq!(parsed.ntime_hex_6b, "aabbccddeeff");
        assert!(parsed.clean_jobs);
    }

    #[test]
    fn parse_notify_params_rejects_invalid_lengths() {
        let params = vec![
            Value::String("job-1".to_string()),
            Value::String("00".repeat(32)),
        ];
        assert!(parse_notify_params(&params).is_err());
    }

    #[test]
    fn needs_header_rebuild_detects_extranonce1_changes() {
        // Same extranonce2, same extranonce1 → no rebuild needed
        assert!(!needs_header_rebuild(1, 1, "abc", "abc"));

        // Different extranonce2, same extranonce1 → rebuild needed
        assert!(needs_header_rebuild(2, 1, "abc", "abc"));

        // Same extranonce2, different extranonce1 → rebuild needed (bug fix)
        assert!(needs_header_rebuild(1, 1, "abc", "xyz"));

        // Both different → rebuild needed
        assert!(needs_header_rebuild(2, 1, "abc", "xyz"));
    }

    #[test]
    fn prune_pending_removes_stale_entries() {
        let mut pending: HashMap<u64, PendingRequestKind> = HashMap::new();
        let mut share_timestamps: HashMap<u64, std::time::Instant> = HashMap::new();
        let now = std::time::Instant::now();

        // Fresh entry (0s old) — should survive
        pending.insert(1, PendingRequestKind::Ping);
        share_timestamps.insert(1, now);

        // Old entry — should be pruned. Use checked_sub for Windows CI
        // where Instant epoch is system boot time and uptime may be < 600s.
        let old = now
            .checked_sub(std::time::Duration::from_secs(600))
            .unwrap_or_else(|| now - std::time::Duration::from_nanos(1));
        pending.insert(2, PendingRequestKind::Ping);
        share_timestamps.insert(2, old);

        // Entry in pending but missing from share_timestamps — should survive
        pending.insert(3, PendingRequestKind::Ping);

        // Deadline just past old — prunes entry 2, keeps entry 1 (at now)
        let deadline = old + std::time::Duration::from_nanos(1);
        prune_pending(&mut pending, &mut share_timestamps, deadline);

        assert!(pending.contains_key(&1), "Fresh entry should survive");
        assert!(
            !pending.contains_key(&2),
            "Stale entry should be removed"
        );
        assert!(
            pending.contains_key(&3),
            "Entry without timestamp should survive"
        );
        assert!(
            !share_timestamps.contains_key(&2),
            "Stale timestamp should be removed"
        );

        // Verify fresh timestamp is preserved
        assert!(share_timestamps.contains_key(&1));
    }

    #[test]
    fn should_increment_extranonce2_at_wrap_boundary() {
        // Normal case: kernel_size=256, inner_iter_size=16 → N=4096
        // nonce_idx=0 → searched_before=0, never overflows
        assert!(!should_increment_extranonce2(0, 4096));

        // nonce_idx at boundary: 2^32 / 4096 = 1,048,576
        // At nonce_idx=1,048,575 → searched_before=1,048,575*4096=4,294,963,200
        //   searched_after=4,294,967,296 > 2^32-1 → increment
        assert!(should_increment_extranonce2(1_048_575, 4096));

        // nonce_idx=1,048,574 → searched_before=1,048,574*4096=4,294,959,104
        //   searched_after=4,294,963,200 still ≤ 2^32-1 → no increment
        // (Boundary is at 1,048,575 for N=4096)
        assert!(!should_increment_extranonce2(1_048_574, 4096));

        // Worst-case wrap: N=1, nonce_idx=u32::MAX
        // searched_before=4,294,967,295, searched_after=4,294,967,296
        // This would wrap in the old code (next=0, searched_after=0, no increment)
        // Fixed: detects the boundary crossing
        assert!(
            should_increment_extranonce2(u32::MAX, 1),
            "Must increment at nonce_idx=u32::MAX, N=1 "
        );

        // N=1, nonce_idx=u32::MAX-1 → before the boundary
        assert!(!should_increment_extranonce2(u32::MAX - 1, 1));
    }
}
