# 🦀 Mock Server — Rust API Mock Server

A dynamic API mock server built with Rust, Axum, and Tokio.  
Register fake HTTP endpoints at runtime — no restarts needed.  
Includes **Chaos Mode** for probabilistic fault injection per route.

---

## Quick Start

```bash
cd mock-server
cargo run
# Server starts at http://localhost:3000
```

Set log level:
```bash
RUST_LOG=debug cargo run   # verbose — shows chaos dice rolls, jitter values
RUST_LOG=info  cargo run   # default — shows matched requests and chaos events
```

---

## API Reference

### ── Admin API (control plane) ──────────────────────────────────────────────

#### Create a Mock
```
POST /mocks
```

Minimal example (no chaos):
```json
{
  "method": "GET",
  "path": "/users",
  "status_code": 200,
  "response_body": { "users": [{ "id": 1, "name": "Alice" }] },
  "delay_ms": 300,
  "description": "Returns all users"
}
```

With Chaos Mode enabled:
```json
{
  "method": "GET",
  "path": "/payments",
  "status_code": 200,
  "response_body": { "status": "paid" },
  "chaos": {
    "error_rate": 0.3,
    "timeout_rate": 0.1,
    "timeout_ms": 3000,
    "jitter_ms": 200,
    "error_status_codes": [500, 502, 503]
  }
}
```

Returns: `201 Created` with the full mock object including its `id`.

**All `POST /mocks` fields:**

| Field | Type | Required | Default | Description |
|---|---|---|---|---|
| `method` | string | ✅ | — | `GET`, `POST`, `PUT`, `PATCH`, `DELETE`, `HEAD`, `OPTIONS` |
| `path` | string | ✅ | — | URL path, e.g. `/users` or `/orders/list` |
| `status_code` | number | ❌ | `200` | HTTP status code to return |
| `response_body` | any JSON | ❌ | `{}` | The JSON body to return |
| `delay_ms` | number | ❌ | none | Fixed delay in ms before responding |
| `headers` | object | ❌ | none | Custom response headers |
| `description` | string | ❌ | none | Human-readable label |
| `chaos` | object | ❌ | none | See Chaos Mode section below |

---

#### List All Mocks
```
GET /mocks
```
Returns all registered mocks sorted by creation time.

---

#### Get a Single Mock
```
GET /mocks/:id
```

---

#### Update a Mock (partial)
```
PATCH /mocks/:id
```
Only the fields you send are changed. Omit fields to keep existing values.
```json
{
  "status_code": 503,
  "response_body": { "error": "Service unavailable" },
  "delay_ms": 2000,
  "chaos": {
    "error_rate": 0.5
  }
}
```

---

#### Delete a Mock
```
DELETE /mocks/:id
```

#### Delete ALL Mocks
```
DELETE /mocks
```

---

### ── Logs API ─────────────────────────────────────────────────────────────────

#### Get Request Logs
```
GET /logs
GET /logs?limit=50
GET /logs?matched_only=true
GET /logs?method=GET
GET /logs?path=/payments
```

Each log entry includes a `chaos_triggered` field showing what happened:

| Value | Meaning |
|---|---|
| `null` | No chaos configured on this route |
| `"none"` | Chaos configured, but didn't fire this request |
| `"error_503"` | Chaos injected a 503 error |
| `"timeout"` | Chaos simulated a timeout |
| `"jitter_142ms"` | Chaos added 142ms of random extra delay |

#### Clear Logs
```
DELETE /logs
```

---

### ── Stats & Health ───────────────────────────────────────────────────────────

```
GET /stats    → total mocks, total requests, matched vs unmatched counts
GET /health   → liveness check
```

---

## 🔥 Chaos Mode

Chaos Mode enables **per-route probabilistic fault injection**. Every time a
chaos-enabled route is called, the server rolls dice and decides whether to
serve a normal response, inject an error, simulate a timeout, or add jitter.

### How the probability works

All rates are `0.0` to `1.0` (0% to 100%). The server rolls a random float
each request and checks it against your thresholds in order:

```
roll < error_rate               → inject random error (500/502/503/504)
roll < error_rate + timeout_rate → simulate timeout (wait timeout_ms, return 504)
otherwise + jitter_ms > 0       → normal response, but with random extra delay
otherwise                       → normal response, no changes
```

Example with `error_rate: 0.3, timeout_rate: 0.1, jitter_ms: 200`:
```
0%─────────30%──────40%────────────────────────100%
  ↑ errors   ↑ timeouts  ↑ normal (with jitter)
```

### Chaos config fields

| Field | Type | Default | Description |
|---|---|---|---|
| `error_rate` | float 0.0–1.0 | `0.0` | Probability of returning a random 5xx error |
| `timeout_rate` | float 0.0–1.0 | `0.0` | Probability of simulating a request timeout |
| `timeout_ms` | number | `5000` | How long a timeout waits before returning 504 |
| `jitter_ms` | number | `0` | Max random extra delay added to normal responses |
| `error_status_codes` | array | `[500,502,503,504]` | Which error codes to randomly pick from |

**Validation rules** (enforced on create and update):
- `error_rate` must be between `0.0` and `1.0`
- `timeout_rate` must be between `0.0` and `1.0`  
- `error_rate + timeout_rate` must not exceed `1.0`

### Chaos response headers

When chaos fires, the response includes extra headers so clients can detect it:
```
X-Chaos-Triggered: error     ← for error injections
X-Chaos-Triggered: timeout   ← for timeout simulations
```

Normal responses (with or without jitter) don't add this header.

### Chaos response bodies

Error injection:
```json
{
  "success": false,
  "error": "Chaos mode: injected 503 error",
  "code": "CHAOS_ERROR",
  "mock_id": "abc-123",
  "chaos": true
}
```

Timeout simulation:
```json
{
  "success": false,
  "error": "Chaos mode: request timed out",
  "code": "CHAOS_TIMEOUT",
  "mock_id": "abc-123",
  "chaos": true
}
```

---

## Example Workflows

### Basic mock (no chaos)
```bash
# 1. Register the mock
curl -X POST http://localhost:3000/mocks \
  -H "Content-Type: application/json" \
  -d '{
    "method": "GET",
    "path": "/users",
    "status_code": 200,
    "response_body": { "users": [{"id": 1, "name": "Alice"}] },
    "delay_ms": 200
  }'

# 2. Call it
curl http://localhost:3000/users
# → {"users": [{"id": 1, "name": "Alice"}]}  (after 200ms)
```

### Testing retry logic with chaos
```bash
# Register a flaky payment endpoint
curl -X POST http://localhost:3000/mocks \
  -H "Content-Type: application/json" \
  -d '{
    "method": "POST",
    "path": "/payments",
    "status_code": 200,
    "response_body": { "status": "paid", "transaction_id": "txn_001" },
    "chaos": {
      "error_rate": 0.4,
      "timeout_rate": 0.1,
      "timeout_ms": 5000,
      "jitter_ms": 300,
      "error_status_codes": [500, 503]
    }
  }'

# Hammer it — you will see a mix of 200, 500, 503, and 504 responses
for i in {1..10}; do
  curl -s -o /dev/null -w "%{http_code}\n" \
    -X POST http://localhost:3000/payments
done

# Check the chaos log — see what fired on each request
curl "http://localhost:3000/logs?path=/payments"
```

### Adding chaos to an existing mock
```bash
# First get the mock id from the list
curl http://localhost:3000/mocks

# Then patch just the chaos config — other fields stay the same
curl -X PATCH http://localhost:3000/mocks/<id> \
  -H "Content-Type: application/json" \
  -d '{
    "chaos": {
      "error_rate": 0.2,
      "jitter_ms": 500
    }
  }'
```

### Removing chaos from a mock
```bash
# Set chaos to null to disable it entirely
curl -X PATCH http://localhost:3000/mocks/<id> \
  -H "Content-Type: application/json" \
  -d '{ "chaos": null }'
```

---

## Project Structure

```
src/
├── main.rs          ← Server startup, router setup, middleware
├── models.rs        ← All data structures (MockRoute, ChaosConfig, LogEntry, etc.)
├── state.rs         ← Shared state: Arc<RwLock<HashMap>>
├── errors.rs        ← Custom error type → HTTP response conversion
├── chaos.rs         ← Fault injection logic (ChaosOutcome, apply_chaos)
└── handlers/
    ├── mod.rs       ← Module declarations
    ├── admin.rs     ← CRUD endpoints for mock management
    ├── mock.rs      ← Fallback handler: plays back mocks, runs chaos
    └── logs.rs      ← Request log endpoints
```

---

## Tech Stack

| Crate | Role |
|---|---|
| `tokio` | Async runtime — runs all async code, powers non-blocking sleep |
| `axum` | HTTP framework, routing, extractors, fallback handler |
| `serde` / `serde_json` | JSON serialization — `Value` type holds any JSON shape |
| `tower-http` | CORS + request tracing middleware |
| `tracing` | Structured logging with log levels |
| `uuid` | Generates unique IDs for mocks and log entries |
| `chrono` | Timestamps on log entries |
| `rand` | Random float generation for chaos probability sampling |

---

## HTTP Response Headers

Every response from the mock side includes:

| Header | Value | Meaning |
|---|---|---|
| `X-Mock-Server` | `true` | Identifies this as a mock server response |
| `X-Mock-Id` | `<uuid>` | Which mock route served this request |
| `X-Chaos-Triggered` | `error` or `timeout` | Only present when chaos fired |