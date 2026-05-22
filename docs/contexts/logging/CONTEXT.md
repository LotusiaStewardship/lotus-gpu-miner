# Context: Logging

**Module path:** `lotus-miner-lib/src/lib.rs` (inline, in the `Server` implementation)

## Boundary

**Inside:** Log message creation, severity management, color styling, log storage, GUI retrieval.
**Outside:** All contexts consume the `Log` API through `ServerRef`; no context writes to logs directly.

## Dependencies

| Dependency | Direction | Why |
|-----------|-----------|-----|
| `colored` | External | Terminal color output |
| `chrono` | External | Timestamps on log entries |

## Module Structure

The logging subsystem lives within `lib.rs`:

```
Server (lib.rs)
├── Log                             — Log handle (cloned/Arc-shared)
│   ├── Log::new()                  — Create with capacity
│   ├── log_str()                   — Core logging method (severity + style + message)
│   ├── share_accepted()            — Colored success message
│   ├── share_rejected()            — Colored warning message
│   ├── share_errored()             — Colored error message
│   ├── hashrate()                  — Hashrate display
│   ├── block()                     — Block found notification
│   ├── debug()                     — Debug info
│   ├── error()                     — Error logging
│   ├── info()                      — Info logging
│   ├── get_logs_and_clear()        — Drain all logs (used by GUI)
│   └── report_hashrate()           — Add hashrate data point
├── LogEntry                        — Single log entry (message, severity, timestamp)
├── HashrateEntry                   — Hashrate data point (hashrate, time)
├── LogSeverity (enum)              — Info | Warn | Error
├── LogStyle                        — Display color/style definitions
```

## Key Invariants

1. **Logs are stored in-memory with bounded capacity.** Oldest entries are dropped when capacity is exceeded.
2. **GUI drains logs via `get_logs_and_clear()`.** The GUI calls this periodically to display new log entries without unbounded memory growth.
3. **Hashrate tracking is separate from logging.** `HashrateEntry` values are stored in a separate `Vec` with `SystemTime` timestamps.
4. **Not using the standard `log` crate.** This project uses a custom logging implementation rather than the Rust `log` facade.

## Key Contracts

```rust
// Log operations
impl Log {
    pub fn share_accepted(&self, msg: impl ToString);
    pub fn share_rejected(&self, msg: impl ToString);
    pub fn share_errored(&self, msg: impl ToString);
    pub fn hashrate(&self, msg: impl ToString);
    pub fn block(&self, msg: impl ToString);
    pub fn debug(&self, msg: impl ToString);
    pub fn error(&self, msg: impl ToString);
    pub fn info(&self, msg: impl ToString);
    pub fn get_logs_and_clear(&self) -> Vec<LogEntry>;
}

pub struct LogEntry {
    pub message: String,
    pub severity: LogSeverity,
    pub time: chrono::DateTime<chrono::Utc>,
}
```
