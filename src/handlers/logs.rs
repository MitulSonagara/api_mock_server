// =============================================================================
// handlers/logs.rs — Request log endpoints
//
// GET /logs          → Return request history (with optional filters)
// DELETE /logs       → Clear the request log
// =============================================================================

use axum::{
    extract::{Query, State},
    response::Json,
};
use serde::Deserialize;

use crate::{
    models::{ApiResponse, LogEntry},
    state::AppState,
};

// -----------------------------------------------------------------------------
// LogQuery — Query parameters for GET /logs
//
// Example: GET /logs?limit=20&matched_only=true
//
// LEARNING NOTE:
// #[serde(default)] means: if the query param is missing, use the Default
// trait implementation. For Option<T>, Default is None. For bool, it's false.
// For usize, we provide a custom default function.
// -----------------------------------------------------------------------------
#[derive(Debug, Deserialize)]
pub struct LogQuery {
    // Max number of entries to return (default: 100)
    #[serde(default = "default_limit")]
    pub limit: usize,

    // If true, only return requests that matched a mock
    #[serde(default)]
    pub matched_only: bool,

    // Filter by HTTP method (e.g., method=GET)
    pub method: Option<String>,

    // Filter by path substring (e.g., path=/users)
    pub path: Option<String>,
}

fn default_limit() -> usize { 100 }

// -----------------------------------------------------------------------------
// GET /logs — Return request history
// -----------------------------------------------------------------------------
pub async fn get_logs(
    State(state): State<AppState>,
    Query(query): Query<LogQuery>, // Axum parses ?key=value into our struct
) -> Json<ApiResponse<Vec<LogEntry>>> {

    let logs = state.logs.read().await;

    // LEARNING NOTE: Iterator chaining in Rust.
    // .iter()          → borrow each element
    // .filter()        → keep only elements matching a predicate
    // .rev()           → iterate in reverse (newest first)
    // .take()          → stop after N elements
    // .cloned()        → clone each &LogEntry into LogEntry (so we can return owned data)
    // .collect()       → gather into Vec<LogEntry>
    //
    // Each .filter() step applies one condition. All conditions must pass for
    // an entry to be included. This is the functional/iterator style in Rust.
    let entries: Vec<LogEntry> = logs
        .iter()
        .rev() // Newest first
        .filter(|entry| {
            // Filter: matched_only
            if query.matched_only && !entry.matched {
                return false;
            }
            // Filter: method
            if let Some(ref method_filter) = query.method {
                if !entry.method.eq_ignore_ascii_case(method_filter) {
                    return false;
                }
            }
            // Filter: path substring match
            if let Some(ref path_filter) = query.path {
                if !entry.path.contains(path_filter.as_str()) {
                    return false;
                }
            }
            true
        })
        .take(query.limit)
        .cloned()
        .collect();

    Json(ApiResponse::ok(entries))
}

// -----------------------------------------------------------------------------
// DELETE /logs — Clear all request logs
// -----------------------------------------------------------------------------
pub async fn clear_logs(
    State(state): State<AppState>,
) -> Json<ApiResponse<String>> {

    let mut logs = state.logs.write().await;
    let count = logs.len();
    logs.clear();

    tracing::info!(count = count, "Request logs cleared");

    Json(ApiResponse::ok(format!("Cleared {} log entries", count)))
}