// =============================================================================
// state.rs — Shared application state
//
// LEARNING NOTE:
// This is the heart of concurrency in this project. We need multiple async
// tasks (one per incoming request) to share the same HashMap of mock routes.
//
// The problem: Rust's ownership rules say only ONE thing can own data at a time.
// But we need MANY request handlers to access the same data simultaneously.
//
// The solution: Arc<RwLock<T>>
//
//   Arc<T>      = "Atomically Reference Counted" — lets multiple parts of the
//                  code hold a pointer to the same data. When the last holder
//                  drops it, the data is freed. Thread-safe.
//
//   RwLock<T>   = "Read-Write Lock" — protects the inner data T.
//                  - Many readers can access simultaneously (read lock)
//                  - Only ONE writer can access at a time (write lock)
//                  - While a writer holds the lock, readers must wait
//
//   HashMap<K,V> = The actual store. Key = "GET::/users", Value = MockRoute
//
// Why RwLock over Mutex?
//   Mutex = only 1 accessor at a time (reader OR writer, doesn't matter).
//   RwLock = many readers simultaneously, 1 writer at a time.
//   Our server reads mock routes far more than it writes them → RwLock wins.
// =============================================================================

use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock; // Tokio's async-aware RwLock (not std's blocking one!)

use crate::models::{LogEntry, MockRoute};

// -----------------------------------------------------------------------------
// Type aliases — give complex types short readable names
//
// LEARNING NOTE:
// These `type` declarations don't create new types, they just give nicknames.
// Instead of writing Arc<RwLock<HashMap<String, MockRoute>>> everywhere,
// we write MockStore. Much cleaner.
// -----------------------------------------------------------------------------

// The mock route store: maps "METHOD::path" → MockRoute
pub type MockStore = Arc<RwLock<HashMap<String, MockRoute>>>;

// The request log: an ordered list of all requests received
pub type RequestLog = Arc<RwLock<Vec<LogEntry>>>;

// -----------------------------------------------------------------------------
// AppState — The single object shared across all request handlers
//
// LEARNING NOTE:
// Axum lets you attach "state" to the router, which gets cloned and passed
// to every handler. Because our state uses Arc internally, cloning it is
// cheap — it just increments a reference counter, it doesn't copy the data.
//
// #[derive(Clone)] is required by Axum. The Clone is shallow (just Arc clone).
// -----------------------------------------------------------------------------
#[derive(Clone)]
pub struct AppState {
    // All mock route definitions
    pub mocks: MockStore,

    // All request logs (capped at MAX_LOG_ENTRIES)
    pub logs: RequestLog,

    // Maximum number of log entries to keep in memory
    pub max_log_entries: usize,
}

impl AppState {
    pub fn new() -> Self {
        AppState {
            mocks: Arc::new(RwLock::new(HashMap::new())),
            logs: Arc::new(RwLock::new(Vec::new())),
            max_log_entries: 1000, // Keep last 1000 requests in memory
        }
    }

    // -------------------------------------------------------------------------
    // Helper: Add a log entry, trimming old entries if we hit the cap
    //
    // LEARNING NOTE:
    // `.write().await` acquires the write lock asynchronously.
    // This means: "wait until no one else is reading/writing, then give me
    // exclusive access." The lock is released automatically when `log` drops
    // at the end of the function (Rust's RAII pattern).
    // -------------------------------------------------------------------------
    pub async fn add_log(&self, entry: LogEntry) {
        let mut log = self.logs.write().await;

        log.push(entry);

        // If we've exceeded the cap, remove the oldest entries
        // LEARNING NOTE: drain(..n) removes and returns the first n elements
        if log.len() > self.max_log_entries {
            let excess = log.len() - self.max_log_entries;
            log.drain(..excess);
        }
    }

    // -------------------------------------------------------------------------
    // Helper: Look up a mock route by method + path
    //
    // LEARNING NOTE:
    // `.read().await` acquires the read lock — multiple tasks can hold this
    // simultaneously. We return a clone of the MockRoute so the lock can be
    // released immediately (we don't hold it while processing the request).
    //
    // Return type: Option<MockRoute>
    //   Some(route) = found it
    //   None        = no mock registered for this method+path
    // -------------------------------------------------------------------------
    pub async fn find_mock(&self, method: &str, path: &str) -> Option<MockRoute> {
        let key = format!("{}::{}", method.to_uppercase(), path);
        let mocks = self.mocks.read().await;

        // .get() returns Option<&MockRoute>, .cloned() turns it into Option<MockRoute>
        mocks.get(&key).cloned()
    }

    // -------------------------------------------------------------------------
    // Helper: Increment the hit counter on a mock route
    //
    // LEARNING NOTE:
    // This requires a write lock because we're mutating the HashMap value.
    // .get_mut() returns Option<&mut MockRoute> — a mutable reference to the
    // value inside the HashMap, if it exists.
    // -------------------------------------------------------------------------
    pub async fn increment_hit_count(&self, key: &str) {
        let mut mocks = self.mocks.write().await;
        if let Some(mock) = mocks.get_mut(key) {
            mock.hit_count += 1;
        }
    }
}

impl Default for AppState {
    fn default() -> Self {
        Self::new()
    }
}