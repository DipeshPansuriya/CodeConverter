//! The offline guard: loopback addresses and local models only.

use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};

use serde_json::Value;

use crate::convert::LlmError;

/// Takes `http://host[:port][/path]` apart and builds it again from a loopback
/// IP address, so no name is ever looked up (not even `localhost`). A trailing
/// `/v1` is dropped.
pub(super) fn loopback_base(url: &str) -> Result<String, LlmError> {
    parse(url).ok_or_else(|| {
        // The URL is not echoed: it may hold a password.
        LlmError::Refused(
            "the LLM URL must be http://127.0.0.1, http://[::1] or http://localhost".into(),
        )
    })
}

fn parse(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_at_checked(7)?;
    if !scheme.eq_ignore_ascii_case("http://") {
        return None;
    }
    let (authority, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let plain = |c: char| c.is_ascii_alphanumeric() || "/_.-".contains(c);
    if !path.chars().all(plain) {
        return None;
    }
    let (ip, port) = if let Some(bracketed) = authority.strip_prefix('[') {
        let (host, port) = bracketed.split_once(']')?;
        (host.parse::<Ipv6Addr>().ok()?.into(), port)
    } else {
        let (host, port) = authority.split_at(authority.find(':').unwrap_or(authority.len()));
        let ip = if host.eq_ignore_ascii_case("localhost") {
            Ipv4Addr::LOCALHOST
        } else {
            host.parse::<Ipv4Addr>().ok()?
        };
        (ip.into(), port)
    };
    let port: u16 = match port {
        "" => 80,
        _ => port.strip_prefix(':')?.parse().ok().filter(|p| *p != 0)?,
    };
    let address = SocketAddr::new(ip, port);
    if !address.ip().is_loopback() {
        return None;
    }
    let path = path.trim_end_matches('/');
    let path = path.strip_suffix("/v1").unwrap_or(path);
    Some(format!("http://{address}{path}"))
}

/// What an `/api/show` answer says about where a model runs.
pub(super) enum Shown {
    Local,
    Remote,
    Unclear,
}

/// Ollama names the server a model is forwarded to in `remote_host` and
/// `remote_model` (`ShowResponse` in its `api/types.go`), and leaves both out for
/// a local one. A local one also has weights, so `details.format` is set.
pub(super) fn shown(status: u16, body: &str) -> Shown {
    let Ok(show) = serde_json::from_str::<Value>(body) else {
        return Shown::Unclear;
    };
    let set = |name: &str| !matches!(&show[name], Value::Null) && show[name] != "";
    if set("remote_host") || set("remote_model") {
        Shown::Remote
    } else if status == 200
        && show["details"]["format"]
            .as_str()
            .is_some_and(|f| !f.is_empty())
    {
        Shown::Local
    } else {
        Shown::Unclear
    }
}

/// `GET /api/version` as Ollama answers it.
pub(super) fn ollama_version(status: u16, body: &str) -> bool {
    status == 200 && serde_json::from_str::<Value>(body).is_ok_and(|v| v["version"].is_string())
}

/// `GET /` as Ollama answers it.
pub(super) fn ollama_greeting(body: &str) -> bool {
    body.trim() == "Ollama is running"
}

/// Refuses Ollama cloud models (`name:cloud`, `name:120b-cloud`): the local
/// server would send the source to a remote one.
pub(super) fn local_model(name: &str) -> Result<(), LlmError> {
    let lower = name.trim().to_ascii_lowercase();
    if lower
        .split(':')
        .any(|part| part == "cloud" || part.ends_with("-cloud"))
    {
        return Err(LlmError::Refused(format!("{name} is a cloud model")));
    }
    Ok(())
}
