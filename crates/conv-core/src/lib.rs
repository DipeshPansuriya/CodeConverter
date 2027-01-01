//! Shared core of the converters.

pub mod account;
pub mod convert;
pub mod graph;
pub mod graph_view;
pub mod model;

// PLAN.md step 3.
pub mod front;
pub mod fsio;
pub mod git;
pub mod scan;
pub mod share;
pub mod stamp;
pub mod state;
pub mod stop;
// PLAN.md step 4.
pub mod llm;
// PLAN.md step 8.
pub mod verify;
// PLAN.md step 9.
pub mod pipeline;
pub mod progress;
pub mod report;
pub mod shares;

/// Display name of the app (a working name). Change it here and in the
/// `[[bin]]` entry of `conv-app`.
pub const PRODUCT_NAME: &str = "CodeConverter";
