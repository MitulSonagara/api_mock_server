// =============================================================================
// chaos.rs — Fault injection logic
//
// This module contains one public function: apply_chaos()
// It takes a ChaosConfig and returns what happened as a ChaosOutcome.
//
// WHY A SEPARATE FILE?
// Chaos logic has nothing to do with routing, state, or HTTP parsing.
// Keeping it isolated means:
//   - You can test it independently
//   - mock.rs stays readable — it just calls apply_chaos() and pattern matches
//   - If you want to change how chaos works, there's exactly one place to look
//
// RUST CONCEPT: The rand crate
// rand::thread_rng() gives you a random number generator local to the current
// thread. "Thread-local" means each thread has its own — no Arc, no Mutex,
// no shared state needed. It's fast and safe.
//
// gen::<f64>() produces a random f64 in the range [0.0, 1.0).
// We compare this "roll" against our probability thresholds:
//   roll < 0.3  → true 30% of the time  (error_rate = 0.3)
//   roll < 0.1  → true 10% of the time  (timeout_rate = 0.1)
// =============================================================================

use rand::Rng;
use tokio::time::{sleep, Duration};

use crate::models::ChaosConfig;

// -----------------------------------------------------------------------------
// ChaosOutcome — What chaos decided to do on this specific request
//
// LEARNING NOTE:
// This enum is returned from apply_chaos() so the caller (mock_handler)
// can decide what HTTP response to send. The handler does NOT need to know
// HOW the decision was made — just what the outcome is.
// This separation is called "encapsulation".
// -----------------------------------------------------------------------------
#[derive(Debug)]
pub enum ChaosOutcome {
    // No chaos fired — proceed with the normal mock response
    // The String inside is a human-readable reason for the log ("no chaos this time")
    PassThrough,

    // Return a random server error instead of the normal response
    // u16 = the HTTP status code that was chosen (500, 502, 503, or 504)
    InjectError(u16),

    // Simulate a timeout — we already waited timeout_ms, return 504
    SimulateTimeout,

    // Only jitter was applied — normal response still returned, but with extra delay
    // u64 = how many extra milliseconds were added
    JitterOnly(u64),
}

impl ChaosOutcome {
    // Convert to the string that gets stored in the log entry
    // This is what you'll see in GET /logs under "chaos_triggered"
    pub fn to_log_label(&self) -> Option<String> {
        match self {
            ChaosOutcome::PassThrough      => Some("none".to_string()),
            ChaosOutcome::InjectError(code) => Some(format!("error_{}", code)),
            ChaosOutcome::SimulateTimeout   => Some("timeout".to_string()),
            ChaosOutcome::JitterOnly(ms)    => Some(format!("jitter_{}ms", ms)),
        }
    }
}

// -----------------------------------------------------------------------------
// apply_chaos — The main function. Call this once per request if chaos is set.
//
// LEARNING NOTE: async fn
// This function is async because it might call sleep() to simulate delays.
// sleep() is a non-blocking async wait — other requests are still handled
// while this one is sleeping. This is the core superpower of async Rust.
//
// The function signature:
//   &ChaosConfig  → we borrow the config (read-only, no ownership transfer)
//   -> ChaosOutcome → we return an enum value telling the caller what happened
// -----------------------------------------------------------------------------
pub async fn apply_chaos(config: &ChaosConfig) -> ChaosOutcome {
    // Get a thread-local random number generator
    // LEARNING NOTE: we use a block scope here so `rng` is dropped before
    // the first .await point below. This is required because the RNG type
    // is not Send (can't cross thread boundaries), and .await points are
    // where Tokio might move execution between threads.
    let roll: f64 = {
        let mut rng = rand::thread_rng();
        rng.gen::<f64>() // random float: 0.0 <= roll < 1.0
    };

    tracing::debug!(
        roll = roll,
        error_rate = config.error_rate,
        timeout_rate = config.timeout_rate,
        jitter_ms = config.jitter_ms,
        "Chaos dice rolled"
    );

    // -------------------------------------------------------------------------
    // Decision tree — evaluated top to bottom, first match wins
    //
    // We divide [0.0, 1.0) into segments:
    //
    //   |--- error_rate ---|--- timeout_rate ---|--- remainder ---|
    //   0.0               0.3                 0.4               1.0
    //   (example: error_rate=0.3, timeout_rate=0.1)
    //
    // roll < 0.3              → inject error
    // 0.3 <= roll < 0.4       → simulate timeout
    // roll >= 0.4             → pass through (possibly with jitter)
    // -------------------------------------------------------------------------

    if roll < config.error_rate {
        // ── INJECT ERROR ──────────────────────────────────────────────────────
        // Pick a random error status code from the configured list
        let codes = config.effective_error_codes();

        // gen_range(0..len) gives a random index into the slice
        let chosen_code = {
            let mut rng = rand::thread_rng();
            let index = rng.gen_range(0..codes.len());
            codes[index]
        };

        tracing::info!(
            status_code = chosen_code,
            roll = roll,
            threshold = config.error_rate,
            "🔥 Chaos: injecting error response"
        );

        ChaosOutcome::InjectError(chosen_code)

    } else if roll < config.error_rate + config.timeout_rate {
        // ── SIMULATE TIMEOUT ──────────────────────────────────────────────────
        // Wait for the full timeout duration, then return 504.
        // The client will experience this as a real slow/hanging request.
        tracing::info!(
            timeout_ms = config.timeout_ms,
            roll = roll,
            threshold = config.error_rate + config.timeout_rate,
            "⏱️  Chaos: simulating timeout"
        );

        sleep(Duration::from_millis(config.timeout_ms)).await;

        ChaosOutcome::SimulateTimeout

    } else if config.jitter_ms > 0 {
        // ── JITTER ONLY ───────────────────────────────────────────────────────
        // No error, no timeout — just add random extra delay.
        // This simulates network variance: real APIs don't always take
        // exactly the same time. Jitter tests that your client doesn't
        // have hard-coded timing assumptions.
        let extra_delay: u64 = {
            let mut rng = rand::thread_rng();
            rng.gen_range(0..=config.jitter_ms)
        };

        if extra_delay > 0 {
            tracing::debug!(
                extra_delay_ms = extra_delay,
                "〰️  Chaos: applying jitter delay"
            );
            sleep(Duration::from_millis(extra_delay)).await;
        }

        ChaosOutcome::JitterOnly(extra_delay)

    } else {
        // ── PASS THROUGH ──────────────────────────────────────────────────────
        // Chaos was configured but none of the thresholds fired this time.
        // The normal mock response will be returned.
        tracing::debug!(roll = roll, "Chaos configured but not triggered this request");
        ChaosOutcome::PassThrough
    }
}