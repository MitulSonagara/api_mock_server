// =============================================================================
// handlers/admin.rs — Admin API handlers (CRUD for mock routes)
//
// These handlers power the "control plane" of the mock server:
//   POST   /mocks          → Create a new mock route
//   GET    /mocks          → List all mock routes
//   GET    /mocks/:id      → Get a single mock route
//   PATCH  /mocks/:id      → Update an existing mock route
//   DELETE /mocks/:id      → Delete a mock route
//   DELETE /mocks          → Delete ALL mock routes (reset)
//
// LEARNING NOTE:
// Axum handlers are just async functions. They can accept "extractors" as
// parameters — Axum automatically pulls data from the request and passes it in.
//
// Common extractors:
//   State(state)     → pulls AppState from the router
//   Json(body)       → parses request body as JSON into a Rust type
//   Path(id)         → pulls a path segment like :id
//   Query(params)    → pulls ?key=value query parameters
// =============================================================================

use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::Json,
};

use crate::{
    errors::{AppError, AppResult},
    models::{ApiResponse, CreateMockRequest, MockRoute, ServerStats, UpdateMockRequest},
    state::AppState,
};

// -----------------------------------------------------------------------------
// POST /mocks — Create a new mock route
//
// Request body (JSON):
// {
//   "method": "GET",
//   "path": "/users",
//   "status_code": 200,
//   "response_body": { "users": [] },
//   "delay_ms": 300,
//   "description": "Returns all users"
// }
// -----------------------------------------------------------------------------
pub async fn create_mock(
    State(state): State<AppState>,         // Axum extracts our AppState
    Json(payload): Json<CreateMockRequest>, // Axum parses request body as JSON
) -> AppResult<(StatusCode, Json<ApiResponse<MockRoute>>)> {

    // Normalize the path: ensure it always starts with /
    // LEARNING NOTE: This is a guard clause pattern — handle edge cases early
    let path = if payload.path.starts_with('/') {
        payload.path.clone()
    } else {
        format!("/{}", payload.path)
    };

    // Build the HashMap key for this mock
    let key = MockRoute::key(&payload.method, &path);

    // Acquire write lock on the mock store
    // LEARNING NOTE: .write().await gives us exclusive mutable access
    let mut mocks = state.mocks.write().await;

    // Check if a mock already exists for this method+path
    if mocks.contains_key(&key) {
        return Err(AppError::MockAlreadyExists(format!(
            "A mock for {} {} already exists. Use PATCH /mocks/:id to update it.",
            payload.method, path
        )));
    }

    // Validate chaos config if provided
    // LEARNING NOTE: if let Some(ref chaos) borrows the chaos field without
    // moving it out of payload. We need to validate BEFORE into_mock_route()
    // consumes payload (moves it). `ref` means "borrow, don't move".
    if let Some(ref chaos) = payload.chaos {
        chaos.validate().map_err(|e| AppError::UnknownMethod(e))?;
        // LEARNING NOTE: map_err transforms the Err variant of a Result.
        // chaos.validate() returns Result<(), String>.
        // We convert the String error into our AppError type so ? can propagate it.
    }

    // Convert the request into a full MockRoute (fills in id, created_at, etc.)
    let mut route = payload.into_mock_route();
    route.path = path; // use normalized path

    // Insert into the HashMap
    // LEARNING NOTE: HashMap::insert(key, value) — if key existed, returns old value
    mocks.insert(route.own_key(), route.clone());

    tracing::info!(
        method = %route.method,
        path = %route.path,
        "Mock route created"
    );

    // Return 201 Created with the new route as JSON
    Ok((StatusCode::CREATED, Json(ApiResponse::ok(route))))
}

// -----------------------------------------------------------------------------
// GET /mocks — List all mock routes
// -----------------------------------------------------------------------------
pub async fn list_mocks(
    State(state): State<AppState>,
) -> Json<ApiResponse<Vec<MockRoute>>> {

    // Acquire read lock — multiple requests can read simultaneously
    let mocks = state.mocks.read().await;

    // Collect all values into a Vec, then sort by created_at for consistent ordering
    let mut routes: Vec<MockRoute> = mocks.values().cloned().collect();

    // LEARNING NOTE: sort_by sorts in-place. We compare by created_at timestamps.
    routes.sort_by(|a, b| a.created_at.cmp(&b.created_at));

    Json(ApiResponse::ok(routes))
}

// -----------------------------------------------------------------------------
// GET /mocks/:id — Get a single mock route by its ID
//
// LEARNING NOTE:
// Path(id): Path<String> — Axum extracts the :id segment from the URL path.
// If the URL is /mocks/abc-123, then id = "abc-123"
// -----------------------------------------------------------------------------
pub async fn get_mock(
    State(state): State<AppState>,
    Path(id): Path<String>, // Extract :id from the URL
) -> AppResult<Json<ApiResponse<MockRoute>>> {

    let mocks = state.mocks.read().await;

    // Find the mock with this ID
    // LEARNING NOTE: .values() iterates over HashMap values (not keys).
    // .find() returns Option<&MockRoute> — Some if found, None if not.
    let route = mocks
        .values()
        .find(|r| r.id == id)
        .cloned() // clone so we can drop the lock
        .ok_or_else(|| AppError::MockNotFound(format!("No mock found with id '{}'", id)))?;
        // LEARNING NOTE: ok_or_else converts Option → Result.
        // None becomes Err(AppError::MockNotFound(...))
        // The ? then propagates that error up.

    Ok(Json(ApiResponse::ok(route)))
}

// -----------------------------------------------------------------------------
// PATCH /mocks/:id — Partially update an existing mock route
//
// Only the fields you send will be updated. Omit fields to keep them unchanged.
// -----------------------------------------------------------------------------
pub async fn update_mock(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(payload): Json<UpdateMockRequest>,
) -> AppResult<Json<ApiResponse<MockRoute>>> {

    let mut mocks = state.mocks.write().await;

    // Find the mock by ID, get a mutable reference to it
    // LEARNING NOTE: .values_mut() gives mutable references to all values.
    // We use if let to destructure the Option — if it's Some, bind to `route`.
    let route = mocks
        .values_mut()
        .find(|r| r.id == id)
        .ok_or_else(|| AppError::MockNotFound(format!("No mock found with id '{}'", id)))?;

    // Apply only the fields that were provided (Option::is_some check)
    // LEARNING NOTE: `if let Some(val) = option` is idiomatic Rust for
    // "if the option has a value, bind it to `val` and execute the block"
    if let Some(status_code) = payload.status_code {
        route.status_code = status_code;
    }
    if let Some(response_body) = payload.response_body {
        route.response_body = response_body;
    }
    if let Some(delay_ms) = payload.delay_ms {
        route.delay_ms = Some(delay_ms);
    }
    if let Some(headers) = payload.headers {
        route.headers = Some(headers);
    }
    if let Some(description) = payload.description {
        route.description = Some(description);
    }
    if let Some(chaos) = payload.chaos {
        chaos.validate().map_err(|e| AppError::UnknownMethod(e))?;
        route.chaos = Some(chaos);
    }

    let updated = route.clone();

    tracing::info!(id = %id, "Mock route updated");

    Ok(Json(ApiResponse::ok(updated)))
}

// -----------------------------------------------------------------------------
// DELETE /mocks/:id — Delete a specific mock route
// -----------------------------------------------------------------------------
pub async fn delete_mock(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> AppResult<Json<ApiResponse<String>>> {

    let mut mocks = state.mocks.write().await;

    // Find the key associated with this ID
    // We can't remove by ID directly (HashMap keys are method::path strings),
    // so we first find the key, then remove it.
    let key = mocks
        .iter()
        .find(|(_, route)| route.id == id)
        .map(|(key, _)| key.clone())
        .ok_or_else(|| AppError::MockNotFound(format!("No mock found with id '{}'", id)))?;

    mocks.remove(&key);

    tracing::info!(id = %id, "Mock route deleted");

    Ok(Json(ApiResponse::ok(format!("Mock '{}' deleted successfully", id))))
}

// -----------------------------------------------------------------------------
// DELETE /mocks — Delete ALL mock routes (nuclear reset option)
// -----------------------------------------------------------------------------
pub async fn delete_all_mocks(
    State(state): State<AppState>,
) -> Json<ApiResponse<String>> {

    let mut mocks = state.mocks.write().await;
    let count = mocks.len();
    mocks.clear();

    tracing::warn!(count = count, "All mock routes deleted");

    Json(ApiResponse::ok(format!("Deleted {} mock routes", count)))
}

// -----------------------------------------------------------------------------
// GET /stats — Quick summary of server activity
// -----------------------------------------------------------------------------
pub async fn get_stats(
    State(state): State<AppState>,
) -> Json<ApiResponse<ServerStats>> {

    let mocks = state.mocks.read().await;
    let logs = state.logs.read().await;

    let total_requests = logs.len();
    let matched_requests = logs.iter().filter(|l| l.matched).count();

    Json(ApiResponse::ok(ServerStats {
        total_mocks: mocks.len(),
        total_requests,
        matched_requests,
        unmatched_requests: total_requests - matched_requests,
    }))
}