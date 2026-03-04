// =============================================================================
// errors.rs — Custom error types
//
// LEARNING NOTE:
// In Rust, functions that can fail return Result<T, E>.
//   Ok(value)  = success, contains a T
//   Err(error) = failure, contains an E
//
// The E here is our AppError enum. By defining our own error type, we can:
//   1. Represent every possible failure mode explicitly
//   2. Convert it to an HTTP response automatically (IntoResponse trait)
//   3. Use the ? operator in handlers to propagate errors cleanly
//
// The ? operator:  some_fallible_fn()?
// Means: "if this returns Err, immediately return that Err from my function"
// It's syntactic sugar for match + early return.
// =============================================================================

use axum::{
    http::StatusCode,
    response::{IntoResponse, Json, Response},
};

use crate::models::ApiError;

// -----------------------------------------------------------------------------
// AppError — Every type of error our server can produce
//
// LEARNING NOTE:
// Each variant can optionally carry data (the error message String here).
// This is Rust enums being much more powerful than typical enums —
// they're closer to "tagged unions" from type theory.
// -----------------------------------------------------------------------------
#[derive(Debug)]
#[allow(dead_code)]
pub enum AppError {
    // The mock route was not found in the store (admin operations)
    MockNotFound(String),

    // A mock with this method+path already exists
    MockAlreadyExists(String),

    // The request body was malformed or missing required fields
    InvalidRequest(String),

    // The HTTP method string we received isn't a known method
    UnknownMethod(String),

    // Generic internal server errors (unexpected failures)
    Internal(String),
}

impl AppError {
    // Map each error variant to an HTTP status code + error code string
    fn status_and_code(&self) -> (StatusCode, &str) {
        match self {
            AppError::MockNotFound(_)      => (StatusCode::NOT_FOUND, "MOCK_NOT_FOUND"),
            AppError::MockAlreadyExists(_) => (StatusCode::CONFLICT, "MOCK_ALREADY_EXISTS"),
            AppError::InvalidRequest(_)    => (StatusCode::BAD_REQUEST, "INVALID_REQUEST"),
            AppError::UnknownMethod(_)     => (StatusCode::BAD_REQUEST, "UNKNOWN_METHOD"),
            AppError::Internal(_)          => (StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR"),
        }
    }

    // Extract the human-readable message from any variant
    fn message(&self) -> &str {
        match self {
            AppError::MockNotFound(msg)      => msg,
            AppError::MockAlreadyExists(msg) => msg,
            AppError::InvalidRequest(msg)    => msg,
            AppError::UnknownMethod(msg)     => msg,
            AppError::Internal(msg)          => msg,
        }
    }
}

// -----------------------------------------------------------------------------
// IntoResponse — Teach Axum how to turn our AppError into an HTTP response
//
// LEARNING NOTE:
// Axum requires handler return types to implement IntoResponse.
// By implementing this trait for AppError, we can return Result<_, AppError>
// from handlers and Axum knows how to convert the Err case to a response.
//
// Traits in Rust are like interfaces in other languages — they define a
// contract (set of methods) that a type must implement.
// -----------------------------------------------------------------------------
impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let (status, code) = self.status_and_code();
        let message = self.message().to_string();

        // Log the error using tracing (we set this up in main.rs)
        tracing::error!(error_code = code, message = %message, "Request error");

        // Build a JSON error body using our ApiError struct
        let body = Json(ApiError::new(message, code));

        // Axum lets us combine a status code and a body into a response with a tuple
        (status, body).into_response()
    }
}

// -----------------------------------------------------------------------------
// Convenience type alias
//
// Instead of writing Result<T, AppError> everywhere, write AppResult<T>
// -----------------------------------------------------------------------------
pub type AppResult<T> = Result<T, AppError>;