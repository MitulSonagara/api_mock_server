// =============================================================================
// models.rs — All data structures (structs & enums) for the mock server
//
// LEARNING NOTE:
// In Rust, "models" are just plain structs. We use #[derive(...)] macros to
// automatically generate code for serialization, cloning, and debug printing.
// serde's Serialize/Deserialize lets us convert between JSON <-> Rust for free.
// =============================================================================

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

// -----------------------------------------------------------------------------
// HttpMethod — Represents which HTTP verb a mock route responds to
//
// LEARNING NOTE:
// This is a Rust enum. Unlike enums in other languages, Rust enums are
// "algebraic types" — but here we're using them simply to represent a
// fixed set of choices. We derive PartialEq so we can compare two
// HttpMethod values with ==, and Hash so we can use them in a HashMap key.
// -----------------------------------------------------------------------------
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "UPPERCASE")] // JSON: "GET", "POST" etc (not "Get", "Post")
pub enum HttpMethod {
    Get,
    Post,
    Put,
    Patch,
    Delete,
    Head,
    Options,
}

impl HttpMethod {
    // Convert a raw &str from an incoming HTTP request → HttpMethod enum
    //
    // WHEN IS THIS USED?
    // The mock_handler fallback receives the HTTP method as a plain string
    // like "GET" from Axum. We convert it into our enum so we can:
    //   1. Validate it — reject garbage like "BLAH" or "FAKEMETHOD"
    //   2. Use it type-safely to build the HashMap lookup key
    //
    // WHY Option<Self> and not just Self?
    // Because this can FAIL — "BLAH" is not a real HTTP method.
    // Returning Option means the CALLER decides what to do on failure.
    // In mock_handler we turn None into an UnknownMethod error response.
    //
    // EXAMPLE:
    //   HttpMethod::from_str("GET")   → Some(HttpMethod::Get)
    //   HttpMethod::from_str("post")  → Some(HttpMethod::Post)  ← case-insensitive
    //   HttpMethod::from_str("BLAH")  → None
    pub fn from_str(s: &str) -> Option<Self> {
        match s.to_uppercase().as_str() {
            "GET"     => Some(HttpMethod::Get),
            "POST"    => Some(HttpMethod::Post),
            "PUT"     => Some(HttpMethod::Put),
            "PATCH"   => Some(HttpMethod::Patch),
            "DELETE"  => Some(HttpMethod::Delete),
            "HEAD"    => Some(HttpMethod::Head),
            "OPTIONS" => Some(HttpMethod::Options),
            _         => None,
        }
    }

    // Convert back to a plain string for use as a HashMap key
    pub fn as_str(&self) -> &str {
        match self {
            HttpMethod::Get     => "GET",
            HttpMethod::Post    => "POST",
            HttpMethod::Put     => "PUT",
            HttpMethod::Patch   => "PATCH",
            HttpMethod::Delete  => "DELETE",
            HttpMethod::Head    => "HEAD",
            HttpMethod::Options => "OPTIONS",
        }
    }
}

// Human-readable display: println!("{}", method) prints "GET" not "Get"
impl std::fmt::Display for HttpMethod {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.as_str())
    }
}

// -----------------------------------------------------------------------------
// ChaosConfig — Per-route fault injection settings
//
// All probabilities are f64 values between 0.0 and 1.0.
//   0.0 = never happens
//   0.5 = happens 50% of the time
//   1.0 = always happens
//
// LEARNING NOTE:
// f64 is a 64-bit floating point number. We use it here because probabilities
// are decimals (0.3 = 30%). The rand crate's gen::<f64>() also returns f64
// between 0.0 and 1.0, so comparison is direct: if roll < error_rate { fire }.
//
// #[serde(default = "...")] means: if this field is missing from the incoming
// JSON, call the named function to get the default value instead of failing.
// -----------------------------------------------------------------------------
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChaosConfig {
    // Probability of returning a random 5xx error instead of the normal response.
    // Example: 0.3 = 30% of requests fail with 500/502/503/504
    #[serde(default)]  // defaults to 0.0 (f64's Default)
    pub error_rate: f64,

    // Probability of simulating a timeout — the request hangs for timeout_ms
    // then returns 504 Gateway Timeout. Tests how your client handles timeouts.
    // Example: 0.1 = 10% of requests time out
    #[serde(default)]
    pub timeout_rate: f64,

    // How long a "timeout" waits before responding, in milliseconds.
    // Only relevant when timeout_rate > 0. Defaults to 5000ms (5 seconds).
    #[serde(default = "default_timeout_ms")]
    pub timeout_ms: u64,

    // Adds random extra delay on top of the route's delay_ms.
    // The actual extra delay is a random value between 0 and jitter_ms.
    // Example: delay_ms=100, jitter_ms=200 → actual delay = 100ms + 0..200ms
    #[serde(default)]
    pub jitter_ms: u64,

    // When chaos fires an error, which status codes can it pick from?
    // Defaults to [500, 502, 503, 504] if empty.
    #[serde(default)]
    pub error_status_codes: Vec<u16>,
}

fn default_timeout_ms() -> u64 { 5000 }

impl ChaosConfig {
    // Validate that probabilities are in range 0.0..=1.0
    // Called in the admin handler before saving a mock
    pub fn validate(&self) -> Result<(), String> {
        if !(0.0..=1.0).contains(&self.error_rate) {
            return Err(format!(
                "error_rate must be between 0.0 and 1.0, got {}",
                self.error_rate
            ));
        }
        if !(0.0..=1.0).contains(&self.timeout_rate) {
            return Err(format!(
                "timeout_rate must be between 0.0 and 1.0, got {}",
                self.timeout_rate
            ));
        }
        if self.error_rate + self.timeout_rate > 1.0 {
            return Err(format!(
                "error_rate ({}) + timeout_rate ({}) cannot exceed 1.0 — probabilities would overlap",
                self.error_rate, self.timeout_rate
            ));
        }
        Ok(())
    }

    // Returns the error status codes to use, falling back to sensible defaults
    pub fn effective_error_codes(&self) -> &[u16] {
        if self.error_status_codes.is_empty() {
            // These are the four most common server-side failure codes:
            // 500 Internal Server Error, 502 Bad Gateway,
            // 503 Service Unavailable, 504 Gateway Timeout
            &[500, 502, 503, 504]
        } else {
            &self.error_status_codes
        }
    }
}

// -----------------------------------------------------------------------------
// MockRoute — The core data structure. One of these = one mock endpoint rule.
//
// LEARNING NOTE:
// pub means "public" — usable from other files/modules.
// Option<T> means "maybe a T, maybe nothing" — Rust's null-safe alternative.
// serde_json::Value is a special type that holds ANY valid JSON value
// (object, array, string, number, bool, null) without knowing the shape ahead.
// -----------------------------------------------------------------------------
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MockRoute {
    // Auto-generated unique ID. Set by the server, not the user.
    pub id: String,

    // Which HTTP method this mock responds to (GET, POST, etc.)
    pub method: HttpMethod,

    // The URL path to match. Example: "/users" or "/products/list"
    pub path: String,

    // The HTTP status code to return. Example: 200, 201, 404, 500
    pub status_code: u16,

    // The JSON body to return. Can be any valid JSON.
    // We use serde_json::Value because we don't know the shape ahead of time.
    pub response_body: Value,

    // Optional delay in milliseconds to simulate slow APIs.
    // Option<u64> means: Some(500) = 500ms delay, None = no delay
    pub delay_ms: Option<u64>,

    // Optional custom HTTP headers to include in the response.
    // Example: {"Content-Type": "application/json", "X-Custom": "value"}
    pub headers: Option<std::collections::HashMap<String, String>>,

    // Description for documentation purposes (shown in /mocks list)
    pub description: Option<String>,

    // How many times this mock has been called (we'll increment this)
    pub hit_count: u64,

    // When was this mock created?
    pub created_at: DateTime<Utc>,

    // Optional chaos configuration — if present, fault injection is active
    // None = chaos disabled (normal behaviour)
    // Some(ChaosConfig { error_rate: 0.3, .. }) = 30% chance of chaos per request
    pub chaos: Option<ChaosConfig>,
}

impl MockRoute {
    // Build a unique HashMap key from method + path.
    // "GET" + "/users" → "GET::/users"
    // We use :: as separator so path slashes don't cause confusion.
    pub fn key(method: &HttpMethod, path: &str) -> String {
        format!("{}::{}", method.as_str(), path)
    }

    // Convenience: get this route's own key
    pub fn own_key(&self) -> String {
        MockRoute::key(&self.method, &self.path)
    }
}

// -----------------------------------------------------------------------------
// CreateMockRequest — What the user sends when creating a new mock
//
// LEARNING NOTE:
// This is separate from MockRoute because the user should NOT provide the id,
// hit_count, or created_at — those are set by the server automatically.
// Having two structs makes this boundary explicit and safe.
// -----------------------------------------------------------------------------
#[derive(Debug, Deserialize)]
pub struct CreateMockRequest {
    pub method: HttpMethod,
    pub path: String,

    // If not provided, default to 200
    #[serde(default = "default_status_code")]
    pub status_code: u16,

    // If not provided, default to empty JSON object {}
    #[serde(default = "default_response_body")]
    pub response_body: Value,

    pub delay_ms: Option<u64>,
    pub headers: Option<std::collections::HashMap<String, String>>,
    pub description: Option<String>,

    // Optional — omit entirely to create a normal mock with no chaos
    pub chaos: Option<ChaosConfig>,
}

// These functions provide default values for serde when fields are missing
fn default_status_code() -> u16 { 200 }
fn default_response_body() -> Value { serde_json::json!({}) }

impl CreateMockRequest {
    // Convert a CreateMockRequest into a full MockRoute, filling in server fields
    pub fn into_mock_route(self) -> MockRoute {
        MockRoute {
            id: Uuid::new_v4().to_string(),
            method: self.method,
            path: self.path,
            status_code: self.status_code,
            response_body: self.response_body,
            delay_ms: self.delay_ms,
            headers: self.headers,
            description: self.description,
            chaos: self.chaos,
            hit_count: 0,
            created_at: Utc::now(),
        }
    }
}

// -----------------------------------------------------------------------------
// UpdateMockRequest — For partial updates (PATCH /mocks/:id)
//
// LEARNING NOTE:
// Every field is Option<T> here. If the user sends None (omits the field),
// we keep the existing value. This is the "partial update" pattern.
// -----------------------------------------------------------------------------
#[derive(Debug, Deserialize)]
pub struct UpdateMockRequest {
    pub status_code: Option<u16>,
    pub response_body: Option<Value>,
    pub delay_ms: Option<u64>,
    pub headers: Option<std::collections::HashMap<String, String>>,
    pub description: Option<String>,
    // Send null explicitly to REMOVE chaos from a route
    pub chaos: Option<ChaosConfig>,
}

// -----------------------------------------------------------------------------
// LogEntry — One entry in the request log
// -----------------------------------------------------------------------------
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogEntry {
    pub id: String,
    pub mock_id: Option<String>,
    pub method: String,
    pub path: String,
    pub query_string: Option<String>,
    pub status_code: u16,
    pub duration_ms: u64,
    pub matched: bool,

    // Was chaos triggered on this request?
    // None  = no chaos configured on this route
    // Some("error")   = random error was injected
    // Some("timeout") = timeout was simulated
    // Some("jitter")  = only jitter was applied (normal response still returned)
    // Some("none")    = chaos was configured but the dice roll said "no chaos this time"
    pub chaos_triggered: Option<String>,

    pub timestamp: DateTime<Utc>,
}

impl LogEntry {
    pub fn new(
        mock_id: Option<String>,
        method: String,
        path: String,
        query_string: Option<String>,
        status_code: u16,
        duration_ms: u64,
        matched: bool,
        chaos_triggered: Option<String>,
    ) -> Self {
        LogEntry {
            id: Uuid::new_v4().to_string(),
            mock_id,
            method,
            path,
            query_string,
            status_code,
            duration_ms,
            matched,
            chaos_triggered,
            timestamp: Utc::now(),
        }
    }
}

// -----------------------------------------------------------------------------
// API Response wrappers — consistent shape for all our API responses
// -----------------------------------------------------------------------------

// Generic success response wrapping any data T
#[derive(Serialize)]
pub struct ApiResponse<T: Serialize> {
    pub success: bool,
    pub data: T,
}

impl<T: Serialize> ApiResponse<T> {
    pub fn ok(data: T) -> Self {
        ApiResponse { success: true, data }
    }
}

// Error response shape
#[derive(Serialize)]
pub struct ApiError {
    pub success: bool,
    pub error: String,
    pub code: String,
}

impl ApiError {
    pub fn new(error: impl Into<String>, code: impl Into<String>) -> Self {
        ApiError {
            success: false,
            error: error.into(),
            code: code.into(),
        }
    }
}

// Summary stats returned by GET /stats
#[derive(Serialize)]
pub struct ServerStats {
    pub total_mocks: usize,
    pub total_requests: usize,
    pub matched_requests: usize,
    pub unmatched_requests: usize,
}