//! Mapping rules of docs/CONVERSION_RULES.md, and holes. PLAN.md step 7.
//!
//! Every function symbol of a file leaves [`convert`] as exactly one part:
//! converted by rule, a hole that holds its stub, or a stub. What no rule
//! covers for certain is never written as running code.

mod accounts;
// Read by no route yet: login stays closed until its security review.
#[cfg_attr(not(test), allow(dead_code))]
mod auth;
mod behaviours;
#[cfg(test)]
mod behaviours_tests;
mod body;
mod constructs;
mod context;
mod copies;
mod dispatch;
#[cfg(test)]
mod dispatch_tests;
mod errors;
#[cfg(test)]
mod errors_tests;
mod exceptions;
mod fallback;
#[cfg(test)]
mod fallback_tests;
mod fast;
#[cfg(test)]
mod filter_tests;
mod guard;
mod handlers;
pub(super) fn endpoints_open() -> bool {
    fast::opens()
}
#[cfg(test)]
mod honesty_tests;
mod inherit;
#[cfg(test)]
mod inherit_tests;
mod inputs;
#[cfg(test)]
mod inputs_tests;
mod items;
mod known;
mod literals;
#[cfg(test)]
mod model_tests;
mod path;
#[cfg(test)]
mod path_tests;
// Called by the startup acceptances; until then only its tests read it.
#[cfg(test)]
mod form_tests;
#[cfg_attr(not(test), allow(dead_code))]
mod public;
#[cfg(test)]
mod public_tests;
#[cfg(test)]
mod reach_tests;
#[cfg(test)]
mod retest_tests;
mod routes;
mod saving;
#[cfg(test)]
#[path = "rules/saving_tests.rs"]
mod saving_tests;
mod schema;
mod settle;
mod setup;
#[cfg(test)]
mod setup_tests;
mod share;
#[cfg(test)]
mod skeleton_tests;
mod startup;
#[cfg(test)]
mod startup_tests;
#[cfg(test)]
mod status_tests;
#[cfg(test)]
mod tests;
mod token;
mod translate;
pub(super) mod types;
mod validators;
#[cfg(test)]
mod validators_tests;
mod wiring;
#[cfg(test)]
mod wiring_tests;

use conv_core::model::{Draft, FileIndex, Outcome, Plan, SourceFile};

pub(super) use behaviours::pipeline;
pub(super) use copies::{COPIES, of as copies};
pub(super) use dispatch::BEHAVIOURS;
mod takeover;
pub(super) use inherit::STARTS;
pub(super) use path::token_of;
pub(super) use path::{AROUND, application, cors_any, prefix};
pub(super) use routes::{addresses, join, template};
pub(super) use settle::settle_routes;
pub(super) use share::{access_decisions, login_settings, source_literals};
pub(super) use takeover::apart;
pub(super) use token::TOKEN;
pub(super) use wiring::{WIRING, registrations};

pub(super) use types::{READY, UNREADY, qualified};

pub(super) fn convert(file: &SourceFile, index: &FileIndex, plan: &Plan) -> Outcome<Draft> {
    items::convert(file, index, plan)
}
