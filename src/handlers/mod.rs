// =============================================================================
// handlers/mod.rs — Declares the sub-modules inside the handlers/ folder
//
// LEARNING NOTE:
// In Rust, every folder that contains code needs a mod.rs file to "register"
// it as a module. Then we declare child modules with `pub mod name`.
// Other files use `use crate::handlers::admin::create_mock` etc. to import.
// =============================================================================

pub mod admin;
pub mod logs;
pub mod mock;