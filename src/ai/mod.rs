//! The model boundary: one JSON request to Anthropic, OpenAI, OpenRouter or a
//! compatible server.
//! Everything built on it has a fallback that needs no model.
pub mod capture;
pub mod commentary;
pub mod consolidate;
mod context_ops;

use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

/// Board notes. Work that writes context gets longer, because reasoning models think first.
pub const FAST_TIMEOUT: Duration = Duration::from_secs(60);
pub const REASONING_TIMEOUT: Duration = Duration::from_secs(180);
pub const CAPTURE_TIMEOUT: Duration = Duration::from_secs(150);

const MAX_REPLY: u64 = 8 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Provider {
    #[default]
    Off,
    Anthropic,
    OpenAi,
    OpenRouter,
    Compatible,
}

impl Provider {
    pub const ALL: [Self; 5] = [
        Self::Off,
        Self::Anthropic,
        Self::OpenAi,
        Self::OpenRouter,
        Self::Compatible,
    ];

    pub fn needs_key(self) -> bool {
        !matches!(self, Self::Off | Self::Compatible)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Anthropic => "anthropic",
            Self::OpenAi => "openai",
            Self::OpenRouter => "openrouter",
            Self::Compatible => "openai_compatible",
        }
    }
    pub fn from_name(name: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|p| p.name() == name)
            .unwrap_or_default()
    }
}

/// Which model to use. The key is kept apart, in the system keyring.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModelSettings {
    pub provider: Provider,
    pub model: String,
    /// Only for compatible servers.
    pub base_url: String,
}

impl ModelSettings {
    pub fn check(&self) -> Result<()> {
        if self.provider == Provider::Off {
            return Ok(());
        }
        if self.model.is_empty() || self.model.chars().count() > 200 {
            bail!("Enter the model to use.")
        }
        if self.provider == Provider::Compatible {
            let host = ["http://", "https://"]
                .iter()
                .find_map(|scheme| self.base_url.strip_prefix(scheme));
            if host.is_none_or(|h| h.is_empty() || h.contains(char::is_whitespace)) {
                bail!("Enter the server's base URL, such as http://localhost:11434/v1.")
            }
        }
        Ok(())
    }

    fn base(&self) -> &str {
        match self.provider {
            Provider::Anthropic => "https://api.anthropic.com/v1",
            Provider::OpenAi => "https://api.openai.com/v1",
            Provider::OpenRouter => "https://openrouter.ai/api/v1",
            Provider::Compatible | Provider::Off => self.base_url.trim_end_matches('/'),
        }
    }

    /// What the key is filed under in the keyring. A key belongs to one server, so
    /// changing the base URL never sends it somewhere else.
    pub fn key_name(&self) -> String {
        format!("affogato:{}", self.base())
    }
}

/// A question for the model whose answer must be JSON of a given shape.
pub struct Request {
    pub name: &'static str,
    pub system: String,
    pub prompt: String,
    pub schema: Value,
    pub timeout: Duration,
}

/// Asks the model and returns its JSON. Blocks, so call it off the main thread.
pub fn generate(settings: &ModelSettings, key: Option<&str>, request: &Request) -> Result<Value> {
    if settings.provider == Provider::Off {
        bail!("No model is set up.")
    }
    settings.check()?;
    if key.is_none() && settings.provider.needs_key() {
        bail!("No API key is saved for this model.")
    }
    send(
        settings.provider,
        settings.base(),
        &settings.model,
        key,
        request,
    )
}

fn send(
    provider: Provider,
    base: &str,
    model: &str,
    key: Option<&str>,
    request: &Request,
) -> Result<Value> {
    let Request {
        name,
        system,
        prompt,
        schema,
        ..
    } = request;
    let (path, mut body) = match provider {
        Provider::Anthropic => (
            "messages",
            json!({
                "model": model,
                "max_tokens": 16_000,
                "system": system,
                "messages": [{"role": "user", "content": prompt}],
                "output_config": {"format": {"type": "json_schema", "schema": schema}},
            }),
        ),
        Provider::OpenAi => (
            "responses",
            json!({
                "model": model,
                "instructions": system,
                "input": prompt,
                "store": false,
                "text": {"format": {"type": "json_schema", "name": name, "strict": true, "schema": schema}},
            }),
        ),
        Provider::OpenRouter | Provider::Compatible | Provider::Off => (
            "chat/completions",
            json!({
                "model": model,
                "messages": [
                    {"role": "system", "content": system},
                    {"role": "user", "content": prompt},
                ],
                "response_format": {
                    "type": "json_schema",
                    "json_schema": {"name": name, "strict": true, "schema": schema},
                },
            }),
        ),
    };
    if provider == Provider::OpenRouter {
        // Otherwise it may pick a host that ignores the schema.
        body["provider"] = json!({"require_parameters": true});
    }
    let url = format!("{base}/{path}");
    let deadline = Instant::now() + request.timeout;
    let mut wait = Duration::from_secs(2);
    let mut retries = 2;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match post(provider, &url, key, &body, left) {
            Ok(reply) => return read_reply(provider, &reply),
            Err(Failure { error, retry }) => {
                if !retry || retries == 0 || Instant::now() + wait >= deadline {
                    return Err(error);
                }
                std::thread::sleep(wait);
                retries -= 1;
                wait *= 2;
            }
        }
    }
}

struct Failure {
    error: anyhow::Error,
    retry: bool,
}

fn post(
    provider: Provider,
    url: &str,
    key: Option<&str>,
    body: &Value,
    timeout: Duration,
) -> Result<Value, Failure> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(timeout.max(Duration::from_secs(1))))
        .http_status_as_error(false)
        // Notes and keys go only to the server that was set up.
        .max_redirects(0)
        .build()
        .into();
    let mut call = agent.post(url);
    if provider == Provider::Anthropic {
        call = call.header("anthropic-version", "2026-10-21");
    }
    if let Some(key) = key {
        call = call.header("authorization", format!("Bearer {key}"));
    }
    let mut reply = call.send_json(body).map_err(|e| {
        let retry = !matches!(e, ureq::Error::Timeout(_) | ureq::Error::BadUri(_));
        let error = match e {
            ureq::Error::Timeout(_) => anyhow!("The model took too long to answer."),
            e => anyhow!("Couldn't reach the model: {e}"),
        };
        Failure { error, retry }
    })?;
    let status = reply.status().as_u16();
    let text = reply
        .body_mut()
        .with_config()
        .limit(MAX_REPLY)
        .read_to_string();
    if !(200..300).contains(&status) {
        return Err(Failure {
            error: refusal(provider, status, &text.unwrap_or_default()),
            retry: worth_retrying(status),
        });
    }
    let reply: Value = text
        .context("The model's answer was cut off.")
        .and_then(|t| serde_json::from_str(&t).context("The server didn't answer with JSON."))
        .map_err(|error| Failure {
            error,
            retry: false,
        })?;
    // OpenRouter reports what goes wrong after the model starts inside a 200 reply.
    let errors = [&reply["error"], &reply["choices"][0]["error"]];
    if provider == Provider::OpenRouter
        && let Some(error) = errors.into_iter().find(|e| !e.is_null())
    {
        let code = error["code"].as_u64().and_then(|c| u16::try_from(c).ok());
        let status = code.unwrap_or(500);
        return Err(Failure {
            error: refusal(provider, status, &json!({"error": error}).to_string()),
            retry: worth_retrying(status),
        });
    }
    Ok(reply)
}

fn worth_retrying(status: u16) -> bool {
    matches!(status, 408 | 409 | 429 | 500..)
}

/// A readable reason. Messages about keys can repeat part of the key, so those are dropped.
fn refusal(provider: Provider, status: u16, body: &str) -> anyhow::Error {
    // OpenRouter's 403 is about the request or a spending limit, not a wrong key.
    if status == 401 || (status == 403 && provider != Provider::OpenRouter) {
        return anyhow!("The model's server didn't accept the API key.");
    }
    let body: Value = serde_json::from_str(body).unwrap_or_default();
    let error = &body["error"];
    let message = error["message"].as_str().or(error.as_str());
    let message: String = message.unwrap_or_default().chars().take(200).collect();
    match (status, message.as_str()) {
        (429, "") => anyhow!("The model's server is limiting requests right now."),
        (_, "") => anyhow!("The model's server answered with error {status}."),
        (_, message) => anyhow!("The model's server answered: {message}"),
    }
}

fn read_reply(provider: Provider, reply: &Value) -> Result<Value> {
    let join = |parts: &Value, kind: &str| -> String {
        let parts = parts.as_array().into_iter().flatten();
        let text = parts.filter(|p| p["type"] == kind);
        text.filter_map(|p| p["text"].as_str()).collect()
    };
    let (stop, done, text) = match provider {
        Provider::Anthropic => (
            &reply["stop_reason"],
            "end_turn",
            join(&reply["content"], "text"),
        ),
        Provider::OpenAi => {
            let output = reply["output"].as_array().into_iter().flatten();
            let text = output.map(|o| join(&o["content"], "output_text")).collect();
            (&reply["status"], "completed", text)
        }
        Provider::OpenRouter | Provider::Compatible | Provider::Off => {
            let choice = &reply["choices"][0];
            let text = choice["message"]["content"].as_str().unwrap_or_default();
            // Local models may wrap the JSON in a code fence or think out loud first.
            let text = text.rsplit("</think>").next().unwrap_or_default();
            let json = match (text.find('{'), text.rfind('}')) {
                (Some(from), Some(to)) if from < to => &text[from..=to],
                _ => text,
            };
            (&choice["finish_reason"], "stop", json.to_string())
        }
    };
    match stop.as_str() {
        Some(stop) if stop == done => {}
        Some("max_tokens" | "length" | "incomplete") => bail!("The model's answer was cut off."),
        Some("refusal" | "content_filter") => bail!("The model declined to answer."),
        // Some compatible servers leave the reason out.
        None if provider == Provider::Compatible => {}
        _ => bail!("The model didn't finish its answer."),
    }
    serde_json::from_str(&text).context("The model's answer wasn't in the expected form.")
}

// ── schema helpers ──

/// An object whose listed fields are all required, as strict schemas ask.
fn object(properties: Value) -> Value {
    let required: Vec<_> = properties
        .as_object()
        .into_iter()
        .flat_map(|p| p.keys().cloned())
        .collect();
    json!({
        "type": "object",
        "properties": properties,
        "required": required,
        "additionalProperties": false,
    })
}
fn array(items: Value) -> Value {
    json!({"type": "array", "items": items})
}
fn text(description: &str) -> Value {
    json!({"type": "string", "description": description})
}
fn optional_text(description: &str) -> Value {
    json!({"type": ["string", "null"], "description": description})
}
fn one_of(options: &[&str], description: &str) -> Value {
    json!({"type": "string", "enum": options, "description": description})
}

/// The number in a handle such as "P2", counted from zero.
fn handle_index(handle: &str) -> Option<usize> {
    let digits: String = handle.chars().filter(char::is_ascii_digit).collect();
    digits.parse::<usize>().ok()?.checked_sub(1)
}

fn clip(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;

    /// Answers each request in turn, and returns what was asked.
    fn serve(
        replies: Vec<(u16, Value)>,
    ) -> (String, std::thread::JoinHandle<Vec<(String, Value)>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}/v1", listener.local_addr().unwrap());
        let handle = std::thread::spawn(move || {
            let mut asked = Vec::new();
            for (status, reply) in replies {
                let (mut stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let (mut head, mut length) = (String::new(), 0);
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line.trim().is_empty() {
                        break;
                    }
                    let lower = line.to_lowercase();
                    if let Some(n) = lower.strip_prefix("content-length:") {
                        length = n.trim().parse().unwrap();
                    }
                    head += &lower;
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                asked.push((head, serde_json::from_slice(&body).unwrap()));
                let reply = reply.to_string();
                write!(
                    stream,
                    "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}",
                    reply.len()
                )
                .unwrap();
            }
            asked
        });
        (base, handle)
    }
    fn request() -> Request {
        Request {
            name: "test",
            system: "Be brief.".into(),
            prompt: "Hello".into(),
            schema: object(json!({"ok": {"type": "boolean"}})),
            timeout: Duration::from_secs(20),
        }
    }
    fn ask(provider: Provider, reply: Value) -> (Result<Value>, String, Value) {
        let (base, server) = serve(vec![(200, reply)]);
        let answer = send(provider, &base, "some-model", Some("secret"), &request());
        let (head, body) = server.join().unwrap().remove(0);
        (answer, head, body)
    }

    #[test]
    fn anthropic_requests_and_replies() {
        let (answer, head, body) = ask(
            Provider::Anthropic,
            json!({"stop_reason": "end_turn", "content": [
                {"type": "thinking", "thinking": "hm"},
                {"type": "text", "text": "{\"ok\":true}"},
            ]}),
        );
        assert_eq!(answer.unwrap(), json!({"ok": true}));
        assert!(head.starts_with("post /v1/messages "));
        assert!(head.contains("authorization: bearer secret"));
        assert!(head.contains("anthropic-version: 2026-10-21"));
        assert_eq!(body["output_config"]["format"]["schema"], request().schema);
        let (cut, ..) = ask(
            Provider::Anthropic,
            json!({"stop_reason": "max_tokens", "content": [{"type": "text", "text": "{\"ok\":true}"}]}),
        );
        assert!(cut.unwrap_err().to_string().contains("cut off"));
    }

    #[test]
    fn openai_requests_and_replies() {
        let (answer, head, body) = ask(
            Provider::OpenAi,
            json!({"status": "completed", "output": [
                {"type": "reasoning"},
                {"type": "message", "content": [{"type": "output_text", "text": "{\"ok\":true}"}]},
            ]}),
        );
        assert_eq!(answer.unwrap(), json!({"ok": true}));
        assert!(head.starts_with("post /v1/responses "));
        assert_eq!(body["store"], json!(false));
        assert_eq!(body["text"]["format"]["strict"], json!(true));
    }

    #[test]
    fn compatible_replies_may_be_untidy() {
        for text in [
            "{\"ok\":true}",
            "```json\n{\"ok\":true}\n```",
            "<think>{maybe}</think>{\"ok\":true}",
        ] {
            let (answer, head, _) = ask(
                Provider::Compatible,
                json!({"choices": [{"finish_reason": "stop", "message": {"content": text}}]}),
            );
            assert_eq!(answer.unwrap(), json!({"ok": true}));
            assert!(head.starts_with("post /v1/chat/completions "));
        }
    }

    #[test]
    fn openrouter_requires_the_schema_and_reports_errors_in_replies() {
        let choice = |extra: Value| {
            let mut choice =
                json!({"finish_reason": "stop", "message": {"content": "{\"ok\":true}"}});
            for (key, value) in extra.as_object().unwrap() {
                choice[key] = value.clone();
            }
            json!({"choices": [choice]})
        };
        let (answer, head, body) = ask(Provider::OpenRouter, choice(json!({})));
        assert_eq!(answer.unwrap(), json!({"ok": true}));
        assert!(head.starts_with("post /v1/chat/completions "));
        assert!(head.contains("authorization: bearer secret"));
        assert_eq!(body["provider"]["require_parameters"], json!(true));
        assert_eq!(body["response_format"]["type"], json!("json_schema"));

        let broke = json!({"error": {"code": 402, "message": "Insufficient credits"}});
        let partial = choice(broke.clone());
        for reply in [broke, partial] {
            let (answer, ..) = ask(Provider::OpenRouter, reply);
            let error = answer.unwrap_err().to_string();
            assert!(error.contains("Insufficient credits"), "{error}");
        }

        let busy = json!({"error": {"code": 502, "message": "Provider returned error"}});
        let (base, server) = serve(vec![(200, busy), (200, choice(json!({})))]);
        let answer = send(Provider::OpenRouter, &base, "a/b", Some("k"), &request());
        assert_eq!(answer.unwrap(), json!({"ok": true}));
        assert_eq!(server.join().unwrap().len(), 2);
    }

    #[test]
    fn errors_are_readable_and_never_repeat_a_key() {
        let error =
            |status, body: Value| refusal(Provider::OpenAi, status, &body.to_string()).to_string();
        let leaked = json!({"error": {"message": "Incorrect API key provided: sk-ab***yz"}});
        assert!(!error(401, leaked).contains("sk-ab"));
        let missing = json!({"error": {"message": "model not found"}});
        assert!(error(404, missing).contains("model not found"));
        assert!(error(502, json!("bad gateway")).contains("502"));
        let (base, server) = serve(vec![(404, json!({"error": "no such model"}))]);
        let answer = send(Provider::Compatible, &base, "m", None, &request());
        assert!(answer.unwrap_err().to_string().contains("no such model"));
        assert!(!server.join().unwrap()[0].0.contains("authorization"));
    }

    #[test]
    fn busy_servers_are_asked_again() {
        let done = json!({"stop_reason": "end_turn", "content": [{"type": "text", "text": "{}"}]});
        let (base, server) = serve(vec![(529, json!({})), (200, done)]);
        let answer = send(Provider::Anthropic, &base, "m", Some("k"), &request());
        assert_eq!(answer.unwrap(), json!({}));
        assert_eq!(server.join().unwrap().len(), 2);
    }

    #[test]
    fn settings_are_checked() {
        let settings = |provider, model: &str, base_url: &str| ModelSettings {
            provider,
            model: model.into(),
            base_url: base_url.into(),
        };
        use Provider::*;
        assert!(settings(Off, "", "").check().is_ok());
        assert!(settings(Anthropic, "", "").check().is_err());
        assert!(settings(Compatible, "llama3.1:8b", "").check().is_err());
        assert!(
            settings(Compatible, "m", "localhost:11434")
                .check()
                .is_err()
        );
        let local = settings(Compatible, "m", "http://localhost:11434/v1/");
        assert!(local.check().is_ok());
        assert_eq!(local.key_name(), "affogato:http://localhost:11434/v1");
        let no_key = generate(&settings(OpenAi, "m", ""), None, &request());
        assert!(no_key.unwrap_err().to_string().contains("No API key"));
    }
}
