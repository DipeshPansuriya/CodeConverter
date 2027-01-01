//! Local LLM client, cache and offline guard: implements `convert::Llm`.

mod cache;
pub mod context;
mod guard;
mod http;
mod mask;
mod prompt;
#[cfg(test)]
mod tests;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde_json::{Value, json};
use ureq::Agent;

use crate::convert::{Llm, LlmAnswer, LlmError};
use crate::model::{Diagnostic, Hole, LLM_REPLY_SCHEMA, LlmReply, Severity};
use http::Call;
pub(crate) use mask::words;
pub use mask::{PLACEHOLDER, hide_quoted, holds_placeholder, is_hidden, is_secret, names_secret};
pub(crate) use mask::{replace_word, strings};

/// The messages a model would get for `hole`, as one text; `None` if nothing
/// would be sent.
pub fn shown_to_model(hole: &Hole, errors: &[Diagnostic]) -> Option<String> {
    let masked = mask::Masked::of(hole)?;
    let messages = prompt::messages(&masked.hole(hole), &masked.errors(errors));
    Some(Value::from(messages).to_string())
}

const SPLASH: &str = "http://127.0.0.1:8000";
const OLLAMA: &str = "http://127.0.0.1:11434";
const OLLAMA_MODEL: &str = "qwen3:8b";
const TIMEOUT: Duration = Duration::from_secs(300);
/// The model list and the questions about a model are answered at once by a
/// healthy server.
const LIST_TIMEOUT: Duration = Duration::from_secs(10);
/// Far above one function body; stops a model that never ends, before the time
/// limit does (about 150 s at 27 tokens a second).
const MAX_TOKENS: u32 = 4096;

#[derive(Debug)]
struct Server {
    /// Guarded `http://ip:port[/prefix]`.
    base: String,
    /// `None`: the first local model the server lists.
    default_model: Option<&'static str>,
    memory: Mutex<Memory>,
}

/// What a run has learnt about a server.
#[derive(Debug, Default)]
struct Memory {
    /// Set once it is not asked again.
    down: Option<Down>,
    listed: Option<String>,
    /// The model is not a remote one, or the server cannot tell.
    checked: bool,
}

#[derive(Debug, Clone)]
enum Down {
    Gone(String),
    Refused(String),
}

impl Server {
    fn new(url: &str, default_model: Option<&'static str>) -> Result<Self, LlmError> {
        Ok(Self {
            base: guard::loopback_base(url)?,
            default_model,
            memory: Mutex::default(),
        })
    }

    fn memory(&self) -> MutexGuard<'_, Memory> {
        self.memory.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Why it is not asked any more. Never [`LlmError::Timeout`], so the
    /// verify loop sees that no retry helps.
    fn down(&self) -> Option<LlmError> {
        self.memory().down.clone().map(|down| match down {
            Down::Gone(why) => LlmError::Unavailable(why),
            Down::Refused(why) => LlmError::Refused(why),
        })
    }
}

/// An OpenAI-compatible server on this machine, with a reply cache.
///
/// Make one per run: a server that timed out, refused the connection or was
/// refused is not asked again by the same value.
#[derive(Debug)]
pub struct LocalLlm {
    /// Tried in this order.
    servers: Vec<Server>,
    model: Option<String>,
    cache: PathBuf,
    timeout: Duration,
    agent: Agent,
}

/// An environment value; blank counts as unset.
fn set(value: Option<String>) -> Option<String> {
    value.map(|v| v.trim().to_owned()).filter(|v| !v.is_empty())
}

impl LocalLlm {
    /// [`LocalLlm::new`] with `CONV_LLM_URL` and `CONV_LLM_MODEL`.
    pub fn from_env(cache: impl Into<PathBuf>) -> Result<Self, LlmError> {
        let read = |name| set(std::env::var(name).ok());
        Self::new(
            read("CONV_LLM_URL").as_deref(),
            read("CONV_LLM_MODEL").as_deref(),
            cache,
        )
    }

    /// Without `url`: Splash, then Ollama. With it: that server only. `cache` is
    /// the folder for replies, created when first used. Sends nothing.
    pub fn new(
        url: Option<&str>,
        model: Option<&str>,
        cache: impl Into<PathBuf>,
    ) -> Result<Self, LlmError> {
        let servers = match url {
            Some(url) => vec![Server::new(url, None)?],
            None => vec![
                Server::new(SPLASH, None)?,
                Server::new(OLLAMA, Some(OLLAMA_MODEL))?,
            ],
        };
        if let Some(model) = model {
            guard::local_model(model)?;
        }
        // No proxy (the environment would set one) and no redirects: a request
        // goes to the guarded address or nowhere.
        let agent = Agent::config_builder()
            .proxy(None)
            .max_redirects(0)
            .http_status_as_error(false)
            .build()
            .into();
        Ok(Self {
            servers,
            model: model.map(str::to_owned),
            cache: cache.into(),
            timeout: TIMEOUT,
            agent,
        })
    }

    fn model_for(&self, server: &Server, call: &Call) -> Result<String, LlmError> {
        if let Some(model) = self.model.as_deref().or(server.default_model) {
            return Ok(model.to_owned());
        }
        if let Some(model) = server.memory().listed.clone() {
            return Ok(model);
        }
        if let Some(down) = server.down() {
            return Err(down);
        }
        let url = format!("{}/v1/models", server.base);
        let body = self
            .fetch(server, call, &url, None, self.timeout.min(LIST_TIMEOUT))?
            .body(&url)?;
        let list: Value = serde_json::from_str(&body)
            .map_err(|_| LlmError::Unavailable(format!("{url}: not a model list")))?;
        let ids: Vec<&str> = list["data"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|m| m["id"].as_str())
            .collect();
        match ids.iter().find(|id| guard::local_model(id).is_ok()) {
            Some(id) => {
                server.memory().listed = Some((*id).to_owned());
                Ok((*id).to_owned())
            }
            None if ids.is_empty() => {
                Err(LlmError::Unavailable(format!("{url}: no model is listed")))
            }
            None => Err(LlmError::Refused(format!("{url} lists only cloud models"))),
        }
    }

    /// Ollama can hold a remote model under any name (`ollama cp`), so it is
    /// asked before it gets source code. Once per model per run.
    fn confirm_local(&self, server: &Server, call: &Call, model: &str) -> Result<(), LlmError> {
        if server.memory().checked {
            return Ok(());
        }
        let url = format!("{}/api/show", server.base);
        let ask = json!({ "model": model }).to_string();
        let show = self.fetch(
            server,
            call,
            &url,
            Some(ask),
            self.timeout.min(LIST_TIMEOUT),
        )?;
        match guard::shown(show.status, &show.body) {
            guard::Shown::Local => {}
            guard::Shown::Remote => {
                return Err(LlmError::Refused(format!("{model} is a remote model")));
            }
            guard::Shown::Unclear => {
                if self.is_ollama(server, call)? {
                    return Err(LlmError::Refused(format!(
                        "{url} (HTTP {}) does not say that {model} is local",
                        show.status
                    )));
                }
            }
        }
        server.memory().checked = true;
        Ok(())
    }

    fn is_ollama(&self, server: &Server, call: &Call) -> Result<bool, LlmError> {
        let get = |path: &str| {
            let url = format!("{}{path}", server.base);
            self.fetch(server, call, &url, None, self.timeout.min(LIST_TIMEOUT))
        };
        let version = get("/api/version")?;
        Ok(guard::ollama_version(version.status, &version.body)
            || guard::ollama_greeting(&get("/")?.body))
    }

    /// One request, retried once if the reply is not usable. The reply comes
    /// back with its placeholders, checked to be ones that can be put back.
    fn ask(
        &self,
        server: &Server,
        call: &Call,
        model: &str,
        mut messages: Vec<Value>,
        masked: &mask::Masked,
    ) -> Result<LlmReply, LlmError> {
        let once = |messages: &[Value]| {
            let reply = self.send(server, call, model, messages)?;
            masked.restore(&reply).map_err(LlmError::BadReply)?;
            Ok(reply)
        };
        match once(&messages) {
            Err(LlmError::BadReply(why)) => {
                messages.push(prompt::try_again(&why));
                // The last message of an error is kept in the report, which
                // holds no placeholder.
                once(&messages).map_err(|e| match e {
                    LlmError::BadReply(why) if mask::holds_placeholder(&why) => LlmError::BadReply(
                        "a hidden text of the source was not written as a whole literal".into(),
                    ),
                    other => other,
                })
            }
            other => other,
        }
    }

    fn send(
        &self,
        server: &Server,
        call: &Call,
        model: &str,
        messages: &[Value],
    ) -> Result<LlmReply, LlmError> {
        let url = format!("{}/v1/chat/completions", server.base);
        let schema: Value = serde_json::from_str(LLM_REPLY_SCHEMA)
            .map_err(|e| LlmError::BadReply(e.to_string()))?;
        let request = json!({
            "model": model,
            "messages": messages,
            "temperature": 0,
            "reasoning_effort": "none",
            "max_tokens": MAX_TOKENS,
            "stream": false,
            "response_format": {
                "type": "json_schema",
                "json_schema": {"name": "reply", "strict": true, "schema": schema},
            },
        });
        let response = self.fetch(server, call, &url, Some(request.to_string()), self.timeout)?;
        parse(&response.body(&url)?)
    }
}

/// Reads `content` only; reasoning fields are ignored.
fn parse(body: &str) -> Result<LlmReply, LlmError> {
    let bad = |why: &str| LlmError::BadReply(why.to_owned());
    let body: Value = serde_json::from_str(body).map_err(|_| bad("the response is not JSON"))?;
    if let Some(model) = body["model"].as_str() {
        guard::local_model(model)?;
    }
    let choice = &body["choices"][0];
    match choice["finish_reason"].as_str() {
        None | Some("stop") => {}
        Some("length") => return Err(bad("cut off by the token limit")),
        Some(_) => return Err(bad("the model did not finish its answer")),
    }
    let content = choice["message"]["content"]
        .as_str()
        .ok_or_else(|| bad("there is no content"))?;
    let reply: Value = serde_json::from_str(content).map_err(|_| bad("content is not JSON"))?;
    // `map` was asked for once. A reply that still has one is read, and the
    // map is not looked at.
    reply
        .as_object()
        .filter(|fields| fields.keys().all(|k| k == "code" || k == "map"))
        .and_then(|fields| {
            Some(LlmReply {
                code: fields.get("code")?.as_str()?.to_owned(),
            })
        })
        .ok_or_else(|| bad(r#"content is not {"code": string}"#))
}

/// The error to report when no server gave a reply.
fn worst(mut failures: Vec<LlmError>) -> LlmError {
    if let Some(i) = failures
        .iter()
        .position(|e| matches!(e, LlmError::Timeout))
        .or_else(|| {
            failures
                .iter()
                .position(|e| matches!(e, LlmError::Refused(_)))
        })
    {
        return failures.swap_remove(i);
    }
    let reasons: Vec<String> = failures
        .into_iter()
        .map(|e| match e {
            LlmError::Unavailable(why) => why,
            other => other.to_string(),
        })
        .collect();
    LlmError::Unavailable(reasons.join("; "))
}

impl Llm for LocalLlm {
    fn complete(
        &self,
        hole: &Hole,
        errors: &[Diagnostic],
        cancel: &AtomicBool,
    ) -> Result<LlmAnswer, LlmError> {
        let call = Call::start(cancel)?;
        // The literals of the source never leave, and are never saved.
        let Some(masked) = mask::Masked::of(hole) else {
            return Err(LlmError::BadReply(
                "not sent: where the literals of the source are is not known".into(),
            ));
        };
        let hole = &masked.hole(hole);
        let errors = &masked.errors(errors)[..];
        // Every prompt is kept with the run, sent or served from the cache.
        cache::save_prompt(&self.cache, &hole.symbol.0, &prompt::messages(hole, errors));
        // The key is the first-try prompt. A retry never reads it and replaces
        // what is there, so a rejected answer is not served again.
        let first = Value::from(prompt::messages(hole, &[])).to_string();
        let mut failures = Vec::new();
        for server in &self.servers {
            let model = match self.model_for(server, &call) {
                Ok(model) => model,
                Err(LlmError::Cancelled) => return Err(LlmError::Cancelled),
                Err(e) => {
                    remember_refusal(server, &e);
                    failures.push(e);
                    continue;
                }
            };
            let key = cache::key(&first, &model, env!("CARGO_PKG_VERSION"));
            if errors.is_empty()
                && let Some(reply) = cache::get(&self.cache, &key)
                && let Ok(reply) = masked.restore(&reply)
            {
                return Ok(LlmAnswer {
                    reply,
                    model,
                    cached: true,
                });
            }
            if let Some(down) = server.down() {
                failures.push(down);
                continue;
            }
            let reply = self.confirm_local(server, &call, &model).and_then(|()| {
                let messages = prompt::messages(hole, errors);
                self.ask(server, &call, &model, messages, &masked)
            });
            match reply {
                Ok(reply) => {
                    // The last look before the reply is kept.
                    if cancel.load(Ordering::Relaxed) {
                        return Err(LlmError::Cancelled);
                    }
                    // A second try after a review of an accepted body is not
                    // kept: it may be dropped again, and the next run must
                    // start from the same first reply.
                    let review = !errors.is_empty()
                        && errors.iter().all(|e| e.severity == Severity::Warning);
                    if !review {
                        cache::put(&self.cache, &key, &reply);
                    }
                    return Ok(LlmAnswer {
                        reply: masked.restore(&reply).map_err(LlmError::BadReply)?,
                        model,
                        cached: false,
                    });
                }
                // It answers, so another model is not asked.
                Err(e @ (LlmError::BadReply(_) | LlmError::Cancelled)) => return Err(e),
                Err(e) => {
                    remember_refusal(server, &e);
                    failures.push(e);
                }
            }
        }
        Err(worst(failures))
    }
}

/// A server or model that was refused once is not asked again. Timeouts and
/// refused connections are remembered where they happen.
fn remember_refusal(server: &Server, error: &LlmError) {
    if let LlmError::Refused(why) = error {
        server.memory().down = Some(Down::Refused(why.clone()));
    }
}
