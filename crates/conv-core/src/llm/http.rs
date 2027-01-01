//! HTTP that the user can walk away from. A request runs on its own thread; the
//! caller waits for it and for Cancel.
//!
//! `ureq` cannot close a request from outside, so an abandoned one runs on until
//! it is answered or times out, and the model stays busy. It keeps the slot
//! until then, so no second request is sent meanwhile.

use std::io::ErrorKind;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::Duration;

use super::{Down, LocalLlm, Server};
use crate::convert::LlmError;

/// How often a waiting caller looks at Cancel.
const POLL: Duration = Duration::from_millis(50);

/// One request to a local model at a time, over all clients.
static BUSY: AtomicBool = AtomicBool::new(false);

/// Held by a call and by each request it started.
struct Slot;

impl Drop for Slot {
    fn drop(&mut self) {
        BUSY.store(false, Ordering::Release);
    }
}

/// One `complete`, with the slot.
pub(super) struct Call<'a> {
    cancel: &'a AtomicBool,
    slot: Arc<Slot>,
}

impl<'a> Call<'a> {
    /// Waits for the slot.
    pub(super) fn start(cancel: &'a AtomicBool) -> Result<Self, LlmError> {
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(LlmError::Cancelled);
            }
            if !BUSY.swap(true, Ordering::Acquire) {
                let slot = Arc::new(Slot);
                return Ok(Self { cancel, slot });
            }
            thread::sleep(POLL);
        }
    }
}

pub(super) struct Response {
    pub(super) status: u16,
    /// Empty if an error status came with a body that could not be read.
    pub(super) body: String,
}

impl Response {
    /// The body of a 2xx response. A redirect is not one.
    pub(super) fn body(self, url: &str) -> Result<String, LlmError> {
        if (200..300).contains(&self.status) {
            Ok(self.body)
        } else {
            Err(LlmError::Unavailable(format!(
                "{url}: HTTP {}",
                self.status
            )))
        }
    }
}

impl LocalLlm {
    /// A POST of `json`, or a GET without it. A timeout or a refused connection
    /// marks the server as down.
    pub(super) fn fetch(
        &self,
        server: &Server,
        call: &Call,
        url: &str,
        json: Option<String>,
        timeout: Duration,
    ) -> Result<Response, LlmError> {
        if call.cancel.load(Ordering::Relaxed) {
            return Err(LlmError::Cancelled);
        }
        let (agent, target, slot) = (self.agent.clone(), url.to_owned(), call.slot.clone());
        let (send, receive) = mpsc::channel();
        thread::spawn(move || {
            let result = request(&agent, &target, json, timeout);
            drop(slot);
            // Nobody listens after a cancel.
            let _ = send.send(result);
        });
        let result = loop {
            match receive.recv_timeout(POLL) {
                Ok(result) => break result,
                Err(RecvTimeoutError::Timeout) => {
                    if call.cancel.load(Ordering::Relaxed) {
                        return Err(LlmError::Cancelled);
                    }
                }
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(LlmError::Unavailable(format!("{url}: the request broke")));
                }
            }
        };
        result.map_err(|error| {
            let (error, gone) = match error {
                ureq::Error::Timeout(_) => (LlmError::Timeout, true),
                ureq::Error::Io(e) if e.kind() == ErrorKind::TimedOut => (LlmError::Timeout, true),
                other => {
                    let refused = matches!(other, ureq::Error::ConnectionFailed)
                        || matches!(&other, ureq::Error::Io(e) if e.kind() == ErrorKind::ConnectionRefused);
                    (LlmError::Unavailable(format!("{url}: {other}")), refused)
                }
            };
            if gone {
                let why = format!("{url}: not asked again after: {error}");
                server.memory().down = Some(Down::Gone(why));
            }
            error
        })
    }
}

fn request(
    agent: &ureq::Agent,
    url: &str,
    json: Option<String>,
    timeout: Duration,
) -> Result<Response, ureq::Error> {
    let mut response = match json {
        Some(json) => agent
            .post(url)
            .config()
            .timeout_global(Some(timeout))
            .build()
            .content_type("application/json")
            .send(json),
        None => agent
            .get(url)
            .config()
            .timeout_global(Some(timeout))
            .build()
            .call(),
    }?;
    let status = response.status().as_u16();
    let body = match response.body_mut().read_to_string() {
        Ok(body) => body,
        Err(e) if response.status().is_success() => return Err(e),
        Err(_) => String::new(),
    };
    Ok(Response { status, body })
}
