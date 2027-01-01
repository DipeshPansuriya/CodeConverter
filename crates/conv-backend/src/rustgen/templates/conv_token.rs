//! Stored password values as bytes, for the hasher of the source: it keeps the
//! value of ASP.NET Core Identity as bytes, not as its base64 text.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;

use crate::conv_auth::{Identity, Verified};

/// Hashing is slow on purpose. It hands this worker's other requests to another
/// thread first, so that many logins at once do not stall them.
fn aside<T>(work: impl FnOnce() -> T) -> T {
    use tokio::runtime::{Handle, RuntimeFlavor};
    match Handle::try_current().map(|h| h.runtime_flavor()) {
        Ok(RuntimeFlavor::MultiThread) => tokio::task::block_in_place(work),
        _ => work(),
    }
}

/// A new value with a new random salt.
pub fn hash(iterations: u32, password: &str) -> Option<Vec<u8>> {
    let value = aside(|| STANDARD.decode(Identity { iterations }.hash(password)).ok());
    value.filter(|v| !v.is_empty())
}

/// What `VerifyHashedPassword` says of a stored value.
pub fn verify(iterations: u32, kept: &[u8], password: &str) -> Verified {
    aside(|| Identity { iterations }.verify(&STANDARD.encode(kept), password))
}
