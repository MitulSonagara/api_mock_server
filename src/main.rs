// =============================================================================
// main.rs — Server entry point
//
// This file does three things:
//   1. Initializes logging (tracing)
//   2. Sets up the Axum router with all routes
//   3. Starts the Tokio async runtime and binds the TCP listener
//
// LEARNING NOTE:
// #[tokio::main] is a macro that transforms your async fn main() into a
// regular fn main() that sets up the Tokio runtime and runs your async code.
// Without it, Rust doesn't know how to run async code — it needs an executor.
//
// mod declarations tell Rust that these files are part of this crate.
// use declarations bring items into scope so we don't need full paths.
// =============================================================================

// Declare all modules in this crate

mod errors;
mod handlers;
mod models;
mod state;
mod chaos;

use axum::{
    routing::{delete, get, patch, post},
    Router,
};
use tower_http::{
    cors::{Any, CorsLayer},
    trace::TraceLayer,
};
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

use handlers::{
    admin::{create_mock, delete_all_mocks, delete_mock, get_mock, get_stats, list_mocks, update_mock},
    logs::{clear_logs, get_logs},
    mock::mock_handler,
};
use state::AppState;

// -----------------------------------------------------------------------------
// main — Entry point
//
// LEARNING NOTE:
// `async fn main()` + `#[tokio::main]` = async entry point.
// Everything inside here runs on the Tokio async runtime.
// -----------------------------------------------------------------------------
#[tokio::main]
async fn main() {
    // -------------------------------------------------------------------------
    // Step 1: Initialize the tracing/logging system
    //
    // LEARNING NOTE:
    // `tracing` is Rust's structured logging library. You use macros like
    // tracing::info!(), tracing::warn!(), tracing::error!() throughout the code.
    // Here we set up WHERE those logs go (stdout) and WHAT level to show.
    //
    // RUST_LOG=debug cargo run   → shows all logs including debug
    // RUST_LOG=info cargo run    → shows info, warn, error (default)
    // -------------------------------------------------------------------------
    tracing_subscriber::registry()
        .with(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "mock_server=info,tower_http=info".into()),
        )
        .with(tracing_subscriber::fmt::layer())
        .init();

    // -------------------------------------------------------------------------
    // Step 2: Create shared application state
    //
    // LEARNING NOTE:
    // AppState::new() creates the Arc<RwLock<HashMap>> structures.
    // This single `state` object will be cloned (cheaply via Arc) and passed
    // to every request handler.
    // -------------------------------------------------------------------------
    let state = AppState::new();

    // -------------------------------------------------------------------------
    // Step 3: Build the CORS layer
    //
    // CORS = Cross-Origin Resource Sharing.
    // Without this, browser-based frontends on a different port/domain cannot
    // call our server. We allow everything for a dev tool.
    // -------------------------------------------------------------------------
    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods(Any)
        .allow_headers(Any);

    // -------------------------------------------------------------------------
    // Step 4: Build the router
    //
    // LEARNING NOTE:
    // Router::new() starts an empty router. .route(path, method_handler) adds
    // a route. Routes are matched in order of specificity.
    //
    // Admin routes are explicit paths → matched first.
    // mock_handler is registered as fallback → catches everything else.
    //
    // .with_state(state) attaches our AppState so handlers can extract it.
    // .layer(cors) wraps every request through the CORS middleware.
    // .layer(TraceLayer) automatically logs every request/response.
    // -------------------------------------------------------------------------
    let app = Router::new()
        // ── Admin API ─────────────────────────────────────────────────────────
        .route("/mocks",     post(create_mock))      // Create mock
        .route("/mocks",     get(list_mocks))         // List all mocks
        .route("/mocks",     delete(delete_all_mocks))// Delete all mocks
        .route("/mocks/:id", get(get_mock))           // Get single mock
        .route("/mocks/:id", patch(update_mock))      // Update mock
        .route("/mocks/:id", delete(delete_mock))     // Delete mock
        // ── Logs API ──────────────────────────────────────────────────────────
        .route("/logs",      get(get_logs))           // Get request log
        .route("/logs",      delete(clear_logs))      // Clear log
        // ── Stats API ─────────────────────────────────────────────────────────
        .route("/stats",     get(get_stats))          // Server stats
        // ── Health check ──────────────────────────────────────────────────────
        .route("/health",    get(health_check))
        // ── Mock playback (catches everything else) ───────────────────────────
        .fallback(mock_handler)
        // ── Middleware ────────────────────────────────────────────────────────
        .with_state(state)
        .layer(cors)
        .layer(TraceLayer::new_for_http());

    // -------------------------------------------------------------------------
    // Step 5: Bind and serve
    //
    // LEARNING NOTE:
    // tokio::net::TcpListener binds to a port and listens for connections.
    // axum::serve() takes the listener and the router and runs forever,
    // spawning a new async task for each incoming request.
    // -------------------------------------------------------------------------
    let addr = "0.0.0.0:3000";
    let listener = tokio::net::TcpListener::bind(addr).await.unwrap();

    tracing::info!("━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━");
    tracing::info!("🦀  Mock Server running on http://{}", addr);
    tracing::info!("━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━");
    tracing::info!("Admin:  POST   http://localhost:3000/mocks");
    tracing::info!("List:   GET    http://localhost:3000/mocks");
    tracing::info!("Logs:   GET    http://localhost:3000/logs");
    tracing::info!("Stats:  GET    http://localhost:3000/stats");
    tracing::info!("━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━");

    axum::serve(listener, app).await.unwrap();
}

// -----------------------------------------------------------------------------
// health_check — Simple liveness probe
//
// LEARNING NOTE:
// This is the simplest possible Axum handler — no extractors, no state.
// It just returns a static JSON string.
// impl IntoResponse means "anything that implements the IntoResponse trait".
// Axum knows how to convert (&str, StatusCode), Json<T>, String, etc.
// -----------------------------------------------------------------------------
async fn health_check() -> impl axum::response::IntoResponse {
    axum::response::Json(serde_json::json!({
        "status": "ok",
        "service": "mock-server",
        "version": env!("CARGO_PKG_VERSION")
    }))
}