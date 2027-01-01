//! Looks at a source folder before a run ([`preflight`], reads files only), and
//! runs its old app in a locked box ([`boxed`]), and compares it with the new
//! one ([`compare`]).

#[cfg(target_os = "macos")]
mod assets;
#[cfg(target_os = "macos")]
mod bodies;
#[cfg(target_os = "macos")]
pub mod boxed;
#[cfg(target_os = "macos")]
mod changes;
#[cfg(target_os = "macos")]
pub mod compare;
#[cfg(target_os = "macos")]
mod http;
#[cfg(target_os = "macos")]
mod judge;
#[cfg(target_os = "macos")]
mod mirror;
pub mod newapp;
#[cfg(target_os = "macos")]
pub mod oldapp;
pub mod preflight;
#[cfg(target_os = "macos")]
mod proof;
#[cfg(target_os = "macos")]
mod proven;
#[cfg(target_os = "macos")]
mod requests;
#[cfg(target_os = "macos")]
mod restore;
#[cfg(target_os = "macos")]
mod tokens;
mod users;
mod watch;

/// The switch of the locked box. Off, no box is made and nothing is signalled
/// (N15). On since the security review of the fixed proof (part 6).
pub const BOX_IS_OFF: bool = false;
/// What every way to start a box says while it is off.
pub const SWITCHED_OFF: &str = "Running the old app is switched off until a safety fault is fixed";
