// =============================================================================
// handlers/mock.rs — The Mock Playback Handler
//
// Flow:
//   1. Extract method + path from the incoming request
//   2. Validate the HTTP method using HttpMethod::from_str()
//   3. Look up matching mock in the HashMap
//   4. If found:
//      a. Apply chaos (if configured) → might return early with error/timeout
//      b. Apply fixed delay (if configured)
//      c. Build and return the normal mock response
//   5. If not found: return 404
//   6. Log the request with chaos_triggered field
// =============================================================================

use std::time::Instant;

use axum::{
    body::Body,
    extract::State,
    http::{HeaderName, HeaderValue, Request, StatusCode},
    response::Response,
};
use tokio::time::{sleep, Duration};

use crate::{
    chaos::{apply_chaos, ChaosOutcome},
    errors::AppError,
    models::{HttpMethod, LogEntry},
    state::AppState,
};

pub async fn mock_handler(
    State(state): State<AppState>,
    request: Request<Body>,
) -> Response {

    let start = Instant::now();

    // -------------------------------------------------------------------------
    // Step 1: Extract method and path
    // -------------------------------------------------------------------------
    let raw_method = request.method().as_str().to_string();
    let uri = request.uri().clone();
    let path = uri.path().to_string();
    let query_string = uri.query().map(|q| q.to_string());

    // -------------------------------------------------------------------------
    // Step 2: Validate the HTTP method
    // -------------------------------------------------------------------------
    let _http_method = match HttpMethod::from_str(&raw_method) {
        Some(method) => method,
        None => {
            let err = AppError::UnknownMethod(format!(
                "'{}' is not a recognised HTTP method.",
                raw_method
            ));
            tracing::warn!(method = %raw_method, "Unknown HTTP method received");
            use axum::response::IntoResponse;
            return err.into_response();
        }
    };

    // -------------------------------------------------------------------------
    // Step 3: Look up the mock
    // -------------------------------------------------------------------------
    let mock_option = state.find_mock(&raw_method, &path).await;

    // -------------------------------------------------------------------------
    // Steps 4 & 5: Build the response
    // -------------------------------------------------------------------------
    let (response, mock_id, matched, chaos_label) = match mock_option {

        Some(mock) => {
            let mock_id = mock.id.clone();
            let key = mock.own_key();

            // -----------------------------------------------------------------
            // Step 4a: CHAOS — run BEFORE the normal delay
            //
            // LEARNING NOTE: pattern matching on an enum with data
            // Each arm of the match can destructure the data inside the variant.
            // ChaosOutcome::InjectError(code) → `code` is the u16 status code
            // ChaosOutcome::JitterOnly(ms)    → `ms` is how much jitter was added
            // -----------------------------------------------------------------
            let chaos_outcome = if let Some(ref chaos_config) = mock.chaos {
                // apply_chaos is async — we await it here
                apply_chaos(chaos_config).await
            } else {
                // No chaos configured on this route — skip entirely
                // We use a special variant to signal "nothing happened"
                // but we still need A value to put in the match below
                ChaosOutcome::PassThrough
            };

            // Convert the outcome to a log label BEFORE we consume it in the match
            // LEARNING NOTE: we call to_log_label() here because the match below
            // moves chaos_outcome, after which we can't call methods on it.
            // "move" means ownership transfers — the value is consumed.
            let chaos_log = if mock.chaos.is_some() {
                chaos_outcome.to_log_label()
            } else {
                None // No chaos configured = no chaos label in the log
            };

            // Now act on the outcome
            match chaos_outcome {

                // ── INJECT ERROR ──────────────────────────────────────────────
                // Return the error response immediately. Skip normal response.
                ChaosOutcome::InjectError(code) => {
                    state.increment_hit_count(&key).await;

                    let status = StatusCode::from_u16(code)
                        .unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);

                    let body = serde_json::json!({
                        "success": false,
                        "error": format!("Chaos mode: injected {} error", code),
                        "code": "CHAOS_ERROR",
                        "mock_id": mock_id,
                        "chaos": true
                    });

                    let response = axum::http::Response::builder()
                        .status(status)
                        .header("Content-Type", "application/json")
                        .header("X-Mock-Server", "true")
                        .header("X-Mock-Id", &mock_id)
                        .header("X-Chaos-Triggered", "error")
                        .body(Body::from(serde_json::to_string(&body).unwrap_or_default()))
                        .unwrap();

                    (response, Some(mock_id), true, chaos_log)
                }

                // ── SIMULATE TIMEOUT ──────────────────────────────────────────
                // apply_chaos already did the sleep. Just return 504 now.
                ChaosOutcome::SimulateTimeout => {
                    state.increment_hit_count(&key).await;

                    let body = serde_json::json!({
                        "success": false,
                        "error": "Chaos mode: request timed out",
                        "code": "CHAOS_TIMEOUT",
                        "mock_id": mock_id,
                        "chaos": true
                    });

                    let response = axum::http::Response::builder()
                        .status(StatusCode::GATEWAY_TIMEOUT)
                        .header("Content-Type", "application/json")
                        .header("X-Mock-Server", "true")
                        .header("X-Mock-Id", &mock_id)
                        .header("X-Chaos-Triggered", "timeout")
                        .body(Body::from(serde_json::to_string(&body).unwrap_or_default()))
                        .unwrap();

                    (response, Some(mock_id), true, chaos_log)
                }

                // ── PASS THROUGH or JITTER ONLY ───────────────────────────────
                // Either no chaos fired, or jitter was applied (sleep already done).
                // Either way: return the normal mock response.
                ChaosOutcome::PassThrough | ChaosOutcome::JitterOnly(_) => {
                    // Step 4b: Fixed delay (on top of any jitter already applied)
                    if let Some(delay_ms) = mock.delay_ms {
                        sleep(Duration::from_millis(delay_ms)).await;
                    }

                    state.increment_hit_count(&key).await;

                    // Step 4c: Build normal response
                    let status = StatusCode::from_u16(mock.status_code)
                        .unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);

                    let body_str = serde_json::to_string(&mock.response_body)
                        .unwrap_or_else(|e| {
                            tracing::error!(error = %e, "Failed to serialize response body");
                            r#"{"error":"Failed to serialize response body"}"#.to_string()
                        });

                    let mut builder = axum::http::Response::builder()
                        .status(status)
                        .header("Content-Type", "application/json")
                        .header("X-Mock-Server", "true")
                        .header("X-Mock-Id", &mock_id);

                    if let Some(custom_headers) = &mock.headers {
                        for (name, value) in custom_headers {
                            if let (Ok(hn), Ok(hv)) = (
                                HeaderName::from_bytes(name.as_bytes()),
                                HeaderValue::from_str(value),
                            ) {
                                builder = builder.header(hn, hv);
                            }
                        }
                    }

                    let response = builder
                        .body(Body::from(body_str))
                        .unwrap_or_else(|_| {
                            axum::http::Response::builder()
                                .status(StatusCode::INTERNAL_SERVER_ERROR)
                                .body(Body::from("Internal error building response"))
                                .unwrap()
                        });

                    tracing::info!(
                        method = %raw_method,
                        path = %path,
                        status = %mock.status_code,
                        mock_id = %mock_id,
                        "Mock matched and served"
                    );

                    (response, Some(mock_id), true, chaos_log)
                }
            }
        }

        // ❌ NO MATCH
        None => {
            let error_body = serde_json::json!({
                "success": false,
                "error": format!("No mock registered for {} {}", raw_method, path),
                "code": "MOCK_NOT_FOUND",
                "hint": format!(
                    "Register it with: POST /mocks {{ \"method\": \"{}\", \"path\": \"{}\" }}",
                    raw_method, path
                )
            });

            let response = axum::http::Response::builder()
                .status(StatusCode::NOT_FOUND)
                .header("Content-Type", "application/json")
                .header("X-Mock-Server", "true")
                .body(Body::from(serde_json::to_string(&error_body).unwrap_or_default()))
                .unwrap();

            tracing::info!(method = %raw_method, path = %path, "No mock matched");

            (response, None, false, None)
        }
    };

    // -------------------------------------------------------------------------
    // Step 6: Log the request — now includes chaos_triggered
    // -------------------------------------------------------------------------
    let duration_ms = start.elapsed().as_millis() as u64;
    let status_code = response.status().as_u16();

    let log_entry = LogEntry::new(
        mock_id,
        raw_method,
        path,
        query_string,
        status_code,
        duration_ms,
        matched,
        chaos_label,
    );

    state.add_log(log_entry).await;

    response
}