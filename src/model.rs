//! Model backends (ADR 0004): anthropic, openai-compatible, claude-cli.
//! One entry point: stream assistant text for a system prompt + transcript.
use crate::config::{ModelConfig, Provider};
use crate::types::{Message, Role, Usage};
use anyhow::{Context, Result, anyhow, bail};
use futures_util::StreamExt;
use serde_json::{Value, json};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio_util::sync::CancellationToken;

const MAX_RETRIES: u32 = 3;
const ERR_BODY_MAX: usize = 2048;

pub struct Model {
    pub cfg: ModelConfig,
    http: reqwest::Client,
    /// claude-cli only: the session's long-lived Claude Code process.
    cli: tokio::sync::Mutex<Option<CliProc>>,
    /// Usage of the last `complete` call.
    last_usage: std::sync::Mutex<Usage>,
}

/// One parsed streaming event.
#[derive(Debug, PartialEq)]
enum Ev {
    Delta(String),
    Usage(Usage),
    Done,
    Skip,
}

/// Attempt failure: `Retry` is only used before any delta was emitted.
enum Fail {
    Retry(anyhow::Error),
    Fatal(anyhow::Error),
}

fn interrupted() -> Fail {
    Fail::Fatal(anyhow!("interrupted"))
}

impl Model {
    pub fn new(cfg: ModelConfig) -> Result<Self> {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(30))
            .build()
            .context("building http client")?;
        Ok(Self { cfg, http, cli: tokio::sync::Mutex::new(None), last_usage: Default::default() })
    }

    /// Streams text deltas to `on_delta`, returns the full text. When
    /// `on_delta` returns false the reply is cut there: generation stops and
    /// the text received so far is returned.
    /// Returns Err("interrupted") promptly when `cancel` fires.
    pub async fn complete(
        &self,
        system: &str,
        messages: &[Message],
        on_delta: &mut (dyn FnMut(&str) -> bool + Send),
        cancel: &CancellationToken,
    ) -> Result<String> {
        *self.last_usage.lock().unwrap() = Usage::default();
        if cancel.is_cancelled() {
            bail!("interrupted");
        }
        if self.cfg.provider == Provider::ClaudeCli {
            return self.complete_cli(system, messages, on_delta, cancel).await;
        }
        let mut attempt = 0;
        loop {
            let mut usage = Usage::default();
            match self.attempt_http(system, messages, on_delta, cancel, &mut usage).await {
                Ok(t) => {
                    usage.calls = 1;
                    *self.last_usage.lock().unwrap() = usage;
                    return Ok(t);
                }
                Err(Fail::Fatal(e)) => return Err(e),
                Err(Fail::Retry(e)) if attempt >= MAX_RETRIES => return Err(e),
                Err(Fail::Retry(_)) => {
                    let wait = Duration::from_millis(500 << attempt);
                    attempt += 1;
                    tokio::select! {
                        _ = cancel.cancelled() => bail!("interrupted"),
                        _ = tokio::time::sleep(wait) => {}
                    }
                }
            }
        }
    }

    /// Token usage reported for the last `complete` call (zero if none).
    pub fn last_usage(&self) -> Usage {
        *self.last_usage.lock().unwrap()
    }

    async fn attempt_http(
        &self,
        system: &str,
        messages: &[Message],
        on_delta: &mut (dyn FnMut(&str) -> bool + Send),
        cancel: &CancellationToken,
        usage: &mut Usage,
    ) -> Result<String, Fail> {
        let c = &self.cfg;
        let env = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
        let (url, body, parse, req) = match c.provider {
            Provider::Anthropic => {
                let base = c.base_url.clone().or_else(|| env("ANTHROPIC_BASE_URL"));
                let url = anthropic_url(base.as_deref());
                let mut req = self.http.post(&url).header("anthropic-version", "2023-06-01");
                let key = match &c.api_key_env {
                    Some(k) => env(k).map(|v| ("x-api-key", v)),
                    None => env("ANTHROPIC_API_KEY")
                        .map(|v| ("x-api-key", v))
                        .or_else(|| env("ANTHROPIC_AUTH_TOKEN").map(|v| ("authorization", format!("Bearer {v}")))),
                };
                if let Some((h, v)) = key {
                    req = req.header(h, v);
                }
                let body = anthropic_body(&c.model, c.max_tokens, system, messages);
                (url, body, parse_anthropic as fn(&str) -> Result<Ev>, req)
            }
            Provider::OpenAi => {
                let url = openai_url(c.base_url.as_deref());
                let mut req = self.http.post(&url);
                let key = match &c.api_key_env {
                    Some(k) => env(k),
                    None => env("OPENAI_API_KEY"),
                };
                if let Some(v) = key {
                    req = req.bearer_auth(v);
                }
                let body = openai_body(&c.model, c.max_tokens, system, messages);
                (url, body, parse_openai as fn(&str) -> Result<Ev>, req)
            }
            Provider::ClaudeCli => unreachable!(),
        };
        let send = req.header("content-type", "application/json").body(body.to_string()).send();
        let resp = tokio::select! {
            _ = cancel.cancelled() => return Err(interrupted()),
            r = send => r.map_err(|e| Fail::Retry(anyhow!("request to {url} failed: {e}")))?,
        };
        let status = resp.status();
        if !status.is_success() {
            let text = resp.text().await.unwrap_or_default();
            let e = anyhow!("{url}: HTTP {status}: {}", truncate(&text, ERR_BODY_MAX));
            return Err(if status.as_u16() == 429 || status.is_server_error() {
                Fail::Retry(e)
            } else {
                Fail::Fatal(e)
            });
        }
        read_sse(resp, parse, on_delta, cancel, usage).await
    }

    /// claude-cli: one long-lived `claude -p --input-format stream-json`
    /// process (one Claude Code session) per slop session. Reused while the
    /// transcript is what the process already saw plus one new user turn;
    /// otherwise (clear, compaction, resume, interrupt, error) it is restarted
    /// and the earlier history is sent flattened as its first message.
    async fn complete_cli(
        &self,
        system: &str,
        messages: &[Message],
        on_delta: &mut (dyn FnMut(&str) -> bool + Send),
        cancel: &CancellationToken,
    ) -> Result<String> {
        let mut slot = self.cli.lock().await;
        let reuse = slot.as_ref().is_some_and(|p| p.continues(system, messages));
        let input = if reuse {
            messages.last().map(|m| m.content.clone()).unwrap_or_default()
        } else {
            *slot = None; // Drop kills the old process group
            *slot = Some(CliProc::spawn(&self.cfg, system)?);
            match messages {
                [only] => only.content.clone(),
                _ => cli_transcript(messages),
            }
        };
        let proc = slot.as_mut().expect("process just ensured");
        let res = tokio::select! {
            _ = cancel.cancelled() => Err(anyhow!("interrupted")),
            r = proc.turn(&input, on_delta) => r,
        };
        match res {
            Ok(text) => {
                proc.known = messages.to_vec();
                proc.known.push(Message::assistant(text.clone()));
                *self.last_usage.lock().unwrap() = proc.usage;
                Ok(text)
            }
            Err(e) => {
                *slot = None;
                Err(e)
            }
        }
    }
}

/// `CliProc::turn` interrupts Claude Code after each command, and Claude Code then
/// tells the model that the user did it.
const CLI_STOP_NOTE: &str = "\n# Interrupt markers\n\
`[Request interrupted by user]` before a command's result is not from the user: slop stops your reply there once \
its command is complete. Ignore it and do not mention it. Only when the result itself says \"Command was interrupted \
by the user and killed.\" was the command interrupted.\n";

struct CliProc {
    child: tokio::process::Child,
    stdin: tokio::process::ChildStdin,
    lines: tokio::io::Lines<BufReader<tokio::process::ChildStdout>>,
    stderr: std::sync::Arc<std::sync::Mutex<String>>,
    system: String,
    /// Transcript this process has seen, including its own replies.
    known: Vec<Message>,
    /// Usage of the last turn.
    usage: Usage,
    /// Session total reported by the last `result` (`modelUsage`).
    total: Usage,
}

impl CliProc {
    fn spawn(cfg: &ModelConfig, system: &str) -> Result<CliProc> {
        let mut cmd = tokio::process::Command::new(&cfg.claude_bin);
        // A user-run proxy: Claude Code's own setting, so its login is untouched.
        if let Some(u) = &cfg.base_url {
            cmd.env("ANTHROPIC_BASE_URL", u);
        }
        let mut child = cmd
            .args(cli_args(&format!("{system}{CLI_STOP_NOTE}"), &cfg.model))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .process_group(0)
            .spawn()
            .with_context(|| format!("spawning `{}`", cfg.claude_bin))?;
        let stderr = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        let mut err = child.stderr.take().expect("piped stderr");
        let buf = stderr.clone();
        tokio::spawn(async move {
            let mut chunk = [0u8; 4096];
            while let Ok(n) = err.read(&mut chunk).await {
                if n == 0 {
                    break;
                }
                let mut b = buf.lock().unwrap();
                if b.len() < 64 * 1024 {
                    b.push_str(&String::from_utf8_lossy(&chunk[..n]));
                }
            }
        });
        Ok(CliProc {
            stdin: child.stdin.take().expect("piped stdin"),
            lines: BufReader::new(child.stdout.take().expect("piped stdout")).lines(),
            child,
            stderr,
            system: system.to_string(),
            known: Vec::new(),
            usage: Usage::default(),
            total: Usage::default(),
        })
    }

    fn continues(&self, system: &str, messages: &[Message]) -> bool {
        let n = self.known.len();
        !self.known.is_empty()
            && self.system == system
            && messages.len() == n + 1
            && messages[..n] == self.known[..]
            && messages[n].role == Role::User
    }

    fn stderr(&self) -> String {
        truncate(self.stderr.lock().unwrap().trim(), ERR_BODY_MAX)
    }

    /// This turn's usage from the session's running total.
    fn turn_usage(&mut self, total: Usage) -> Usage {
        let p = std::mem::replace(&mut self.total, total);
        Usage {
            input: total.input.saturating_sub(p.input),
            cache_write: total.cache_write.saturating_sub(p.cache_write),
            cache_read: total.cache_read.saturating_sub(p.cache_read),
            output: total.output.saturating_sub(p.output),
            calls: 1,
        }
    }

    /// Send one user turn, stream the reply until its `result` event.
    async fn turn(&mut self, input: &str, on_delta: &mut (dyn FnMut(&str) -> bool + Send)) -> Result<String> {
        let line = json!({"type": "user", "message": {"role": "user", "content": input}});
        let write = async {
            self.stdin.write_all(format!("{line}\n").as_bytes()).await?;
            self.stdin.flush().await
        };
        if let Err(e) = write.await {
            bail!("writing to claude: {e} {}", self.stderr());
        }
        let mut text = String::new();
        let mut stopped = false;
        loop {
            let Some(line) = self.lines.next_line().await.context("reading claude output")? else {
                let status = self.child.wait().await.ok();
                tokio::time::sleep(Duration::from_millis(50)).await; // let stderr drain
                bail!(
                    "claude exited ({}) before replying: {}",
                    status.map(|s| s.to_string()).unwrap_or_default(),
                    self.stderr()
                );
            };
            match parse_cli_line(&line) {
                CliEv::Delta(_) if stopped => {}
                CliEv::Delta(d) => {
                    text.push_str(&d);
                    if !on_delta(&d) {
                        // End this turn but keep the process: Claude Code's
                        // stream-json interrupt; its `result` follows.
                        stopped = true;
                        let req = json!({"type": "control_request", "request_id": "slop-stop",
                                         "request": {"subtype": "interrupt"}});
                        self.stdin.write_all(format!("{req}\n").as_bytes()).await.context("interrupting claude")?;
                        self.stdin.flush().await.context("interrupting claude")?;
                    }
                }
                CliEv::Result { usage: total, .. } if stopped => {
                    self.usage = self.turn_usage(total);
                    return Ok(text);
                }
                CliEv::Result { text: t, is_error: true, .. } => bail!("claude error: {t} {}", self.stderr()),
                CliEv::Result { text: t, is_error: false, usage: total } => {
                    self.usage = self.turn_usage(total);
                    if text.is_empty() {
                        on_delta(&t);
                        text = t;
                    }
                    if text.is_empty() {
                        bail!("claude produced no output");
                    }
                    return Ok(text);
                }
                CliEv::Skip => {}
            }
        }
    }
}

impl Drop for CliProc {
    fn drop(&mut self) {
        if let Some(pid) = self.child.id() {
            // SAFETY: plain syscall on the process group we created with
            // process_group(0); no memory is touched.
            unsafe { libc::kill(-(pid as i32), libc::SIGKILL) };
        }
    }
}

// ---- SSE transport ----

async fn read_sse(
    resp: reqwest::Response,
    parse: fn(&str) -> Result<Ev>,
    on_delta: &mut (dyn FnMut(&str) -> bool + Send),
    cancel: &CancellationToken,
    usage: &mut Usage,
) -> Result<String, Fail> {
    let mut stream = resp.bytes_stream();
    let mut buf: Vec<u8> = Vec::new();
    let mut text = String::new();
    let mut done = false;
    let fail = |e: anyhow::Error, text: &str| {
        if text.is_empty() && retryable_msg(&e.to_string()) { Fail::Retry(e) } else { Fail::Fatal(e) }
    };
    'outer: loop {
        let chunk = tokio::select! {
            _ = cancel.cancelled() => return Err(interrupted()),
            c = stream.next() => c,
        };
        let eof = match chunk {
            Some(Ok(b)) => {
                buf.extend_from_slice(&b);
                false
            }
            Some(Err(e)) => return Err(fail(anyhow!("stream error: {e}"), &text)),
            None => {
                if !buf.is_empty() {
                    buf.push(b'\n'); // flush an unterminated last line
                }
                true
            }
        };
        while let Some(pos) = buf.iter().position(|&b| b == b'\n') {
            let raw: Vec<u8> = buf.drain(..=pos).collect();
            let line = String::from_utf8_lossy(&raw);
            let Some(data) = sse_data(line.trim_end_matches(['\n', '\r'])) else { continue };
            match parse(data).map_err(|e| fail(e, &text))? {
                Ev::Delta(d) => {
                    text.push_str(&d);
                    if !on_delta(&d) {
                        // Dropping the response closes the stream, before the
                        // provider's final usage: estimate output (~4 chars/token).
                        if usage.output == 0 {
                            usage.output = text.chars().count().div_ceil(4) as u64;
                        }
                        return Ok(text);
                    }
                }
                Ev::Usage(u) => usage.add(u),
                Ev::Done => {
                    done = true;
                    break 'outer;
                }
                Ev::Skip => {}
            }
        }
        if eof {
            break;
        }
    }
    if !done && text.is_empty() {
        return Err(Fail::Retry(anyhow!("stream ended without any content")));
    }
    Ok(text)
}

fn retryable_msg(m: &str) -> bool {
    m.starts_with("stream error")
        || ["overloaded_error", "api_error", "rate_limit_error"].iter().any(|k| m.starts_with(k))
}

/// The payload of an SSE `data:` line, if it is one.
fn sse_data(line: &str) -> Option<&str> {
    line.strip_prefix("data:").map(str::trim_start)
}

// ---- pure builders / parsers ----

fn join_url(base: &str, default: &str, path: &str) -> String {
    let b = base.trim().trim_end_matches('/');
    let b = if b.is_empty() { default } else { b };
    match path.strip_prefix("/v1") {
        Some(rest) if b.ends_with("/v1") => format!("{b}{rest}"),
        _ => format!("{b}{path}"),
    }
}

fn anthropic_url(base: Option<&str>) -> String {
    join_url(base.unwrap_or(""), "https://api.anthropic.com", "/v1/messages")
}

fn openai_url(base: Option<&str>) -> String {
    join_url(base.unwrap_or(""), "https://api.openai.com", "/v1/chat/completions")
}

fn role_str(r: Role) -> &'static str {
    match r {
        Role::User => "user",
        Role::Assistant => "assistant",
    }
}

fn anthropic_body(model: &str, max_tokens: u32, system: &str, messages: &[Message]) -> Value {
    let cache = json!({"type": "ephemeral"});
    let last_user = messages.iter().rposition(|m| m.role == Role::User);
    let msgs: Vec<Value> = messages
        .iter()
        .enumerate()
        .map(|(i, m)| {
            let mut block = json!({"type": "text", "text": m.content});
            if Some(i) == last_user {
                block["cache_control"] = cache.clone();
            }
            json!({"role": role_str(m.role), "content": [block]})
        })
        .collect();
    json!({
        "model": model,
        "max_tokens": max_tokens,
        "system": [{"type": "text", "text": system, "cache_control": cache}],
        "messages": msgs,
        "stream": true,
    })
}

fn openai_body(model: &str, max_tokens: u32, system: &str, messages: &[Message]) -> Value {
    let mut msgs = vec![json!({"role": "system", "content": system})];
    msgs.extend(messages.iter().map(|m| json!({"role": role_str(m.role), "content": m.content})));
    json!({"model": model, "max_tokens": max_tokens, "messages": msgs, "stream": true,
           "stream_options": {"include_usage": true}})
}

/// Claude Code's `modelUsage`: running totals for the session, per model.
/// Unlike the `result` event's `usage` (zeros after an interrupt), it counts
/// every token billed, including output generated before a cut.
fn model_usage_total(m: &Value) -> Usage {
    let mut u = Usage::default();
    for v in m.as_object().into_iter().flat_map(|o| o.values()) {
        let n = |k: &str| v[k].as_u64().unwrap_or(0);
        u.add(Usage {
            input: n("inputTokens"),
            cache_write: n("cacheCreationInputTokens"),
            cache_read: n("cacheReadInputTokens"),
            output: n("outputTokens"),
            calls: 0,
        });
    }
    u
}

/// Anthropic usage object.
fn anthropic_usage(u: &Value) -> Usage {
    let n = |k: &str| u[k].as_u64().unwrap_or(0);
    Usage {
        input: n("input_tokens"),
        cache_write: n("cache_creation_input_tokens"),
        cache_read: n("cache_read_input_tokens"),
        output: n("output_tokens"),
        calls: 0,
    }
}

fn parse_anthropic(data: &str) -> Result<Ev> {
    let v: Value = serde_json::from_str(data).context("bad anthropic event")?;
    Ok(match v["type"].as_str() {
        Some("content_block_delta") if v["delta"]["type"] == "text_delta" => {
            Ev::Delta(v["delta"]["text"].as_str().unwrap_or_default().to_string())
        }
        Some("message_start") => Ev::Usage(anthropic_usage(&v["message"]["usage"])),
        Some("message_delta") => {
            Ev::Usage(Usage { output: v["usage"]["output_tokens"].as_u64().unwrap_or(0), ..Default::default() })
        }
        Some("message_stop") => Ev::Done,
        Some("error") => bail!(
            "{}: {}",
            v["error"]["type"].as_str().unwrap_or("error"),
            v["error"]["message"].as_str().unwrap_or(data)
        ),
        _ => Ev::Skip,
    })
}

fn parse_openai(data: &str) -> Result<Ev> {
    if data.trim() == "[DONE]" {
        return Ok(Ev::Done);
    }
    let v: Value = serde_json::from_str(data).context("bad openai chunk")?;
    if let Some(e) = v.get("error").filter(|e| !e.is_null()) {
        bail!("{}", e["message"].as_str().map(str::to_string).unwrap_or_else(|| e.to_string()));
    }
    if let Some(u) = v.get("usage").filter(|u| u.is_object()) {
        let prompt = u["prompt_tokens"].as_u64().unwrap_or(0);
        let cached = u["prompt_tokens_details"]["cached_tokens"].as_u64().unwrap_or(0);
        return Ok(Ev::Usage(Usage {
            input: prompt.saturating_sub(cached),
            cache_read: cached,
            output: u["completion_tokens"].as_u64().unwrap_or(0),
            ..Default::default()
        }));
    }
    Ok(match v["choices"][0]["delta"]["content"].as_str() {
        Some(s) if !s.is_empty() => Ev::Delta(s.to_string()),
        _ => Ev::Skip,
    })
}

#[derive(Debug, PartialEq)]
enum CliEv {
    Delta(String),
    Result { text: String, is_error: bool, usage: Usage },
    Skip,
}

fn parse_cli_line(line: &str) -> CliEv {
    let Ok(v) = serde_json::from_str::<Value>(line) else { return CliEv::Skip };
    match v["type"].as_str() {
        Some("stream_event") => {
            let e = &v["event"];
            if e["type"] == "content_block_delta" && e["delta"]["type"] == "text_delta" {
                CliEv::Delta(e["delta"]["text"].as_str().unwrap_or_default().to_string())
            } else {
                CliEv::Skip
            }
        }
        Some("result") => CliEv::Result {
            text: v["result"].as_str().unwrap_or_default().to_string(),
            is_error: v["is_error"].as_bool().unwrap_or(false),
            usage: model_usage_total(&v["modelUsage"]),
        },
        _ => CliEv::Skip,
    }
}

fn cli_args(system: &str, model: &str) -> Vec<String> {
    [
        "-p",
        "--output-format",
        "stream-json",
        "--verbose",
        "--include-partial-messages",
        "--input-format",
        "stream-json",
        "--tools",
        "",
        "--system-prompt",
        system,
        "--model",
        model,
        "--no-session-persistence",
        "--disable-slash-commands",
        "--strict-mcp-config",
        "--setting-sources",
        "",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

fn cli_transcript(messages: &[Message]) -> String {
    let mut s = String::new();
    for m in messages {
        let tag = role_str(m.role);
        s.push_str(&format!("<{tag}>\n{}\n</{tag}>\n\n", m.content));
    }
    s.push_str(
        "Reply as the assistant to the last user turn above. Output only your reply, without <assistant> tags.\n",
    );
    s
}

fn truncate(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_string();
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}... [truncated]", &s[..end])
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncWriteExt;
    use tokio::net::TcpListener;

    #[test]
    fn urls() {
        assert_eq!(anthropic_url(None), "https://api.anthropic.com/v1/messages");
        assert_eq!(anthropic_url(Some("http://h:1/")), "http://h:1/v1/messages");
        assert_eq!(anthropic_url(Some("http://h/v1")), "http://h/v1/messages");
        assert_eq!(openai_url(None), "https://api.openai.com/v1/chat/completions");
        assert_eq!(openai_url(Some("http://h:1")), "http://h:1/v1/chat/completions");
        assert_eq!(openai_url(Some("https://x/api/v1/")), "https://x/api/v1/chat/completions");
    }

    #[test]
    fn sse_lines() {
        assert_eq!(sse_data("data: {\"a\":1}"), Some("{\"a\":1}"));
        assert_eq!(sse_data("data:x"), Some("x"));
        assert_eq!(sse_data("event: ping"), None);
        assert_eq!(sse_data(""), None);
    }

    #[test]
    fn anthropic_events() {
        let d = r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"hi"}}"#;
        assert_eq!(parse_anthropic(d).unwrap(), Ev::Delta("hi".into()));
        let d = r#"{"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":"x"}}"#;
        assert_eq!(parse_anthropic(d).unwrap(), Ev::Skip);
        assert_eq!(parse_anthropic(r#"{"type":"ping"}"#).unwrap(), Ev::Skip);
        assert_eq!(parse_anthropic(r#"{"type":"message_stop"}"#).unwrap(), Ev::Done);
        let e = parse_anthropic(r#"{"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#)
            .unwrap_err()
            .to_string();
        assert_eq!(e, "overloaded_error: Overloaded");
        assert!(retryable_msg(&e));
        assert!(parse_anthropic("nope").is_err());
    }

    #[test]
    fn openai_chunks() {
        let d = r#"{"choices":[{"delta":{"content":"yo"}}]}"#;
        assert_eq!(parse_openai(d).unwrap(), Ev::Delta("yo".into()));
        assert_eq!(parse_openai(r#"{"choices":[{"delta":{"role":"assistant"}}]}"#).unwrap(), Ev::Skip);
        assert_eq!(parse_openai(r#"{"choices":[]}"#).unwrap(), Ev::Skip);
        assert_eq!(parse_openai("[DONE]").unwrap(), Ev::Done);
        assert!(parse_openai(r#"{"error":{"message":"bad"}}"#).is_err());
    }

    #[test]
    fn cli_lines() {
        let d = r#"{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"a"}}}"#;
        assert_eq!(parse_cli_line(d), CliEv::Delta("a".into()));
        assert_eq!(parse_cli_line(r#"{"type":"system","subtype":"init"}"#), CliEv::Skip);
        assert_eq!(parse_cli_line("garbage"), CliEv::Skip);
        assert_eq!(
            parse_cli_line(
                r#"{"type":"result","is_error":false,"result":"done","usage":{"output_tokens":0},"modelUsage":{"m1":{"inputTokens":1,"cacheCreationInputTokens":500,"cacheReadInputTokens":7,"outputTokens":4},"m2":{"inputTokens":1,"outputTokens":5}}}"#
            ),
            CliEv::Result {
                text: "done".into(),
                is_error: false,
                usage: Usage { input: 2, cache_write: 500, cache_read: 7, output: 9, calls: 0 }
            }
        );
        assert_eq!(
            parse_cli_line(r#"{"type":"result","is_error":true,"result":"x"}"#),
            CliEv::Result { text: "x".into(), is_error: true, usage: Usage::default() }
        );
    }

    #[test]
    fn bodies() {
        let msgs = vec![Message::user("a"), Message::assistant("b"), Message::user("c")];
        let b = anthropic_body("m", 10, "sys", &msgs);
        assert_eq!(b["system"][0]["cache_control"]["type"], "ephemeral");
        assert!(b["messages"][0]["content"][0].get("cache_control").is_none());
        assert_eq!(b["messages"][2]["content"][0]["cache_control"]["type"], "ephemeral");
        assert_eq!(b["stream"], true);
        let o = openai_body("m", 10, "sys", &msgs);
        assert_eq!(o["messages"][0]["role"], "system");
        assert_eq!(o["messages"][3]["content"], "c");
        let t = cli_transcript(&msgs);
        assert!(t.starts_with("<user>\na\n</user>"));
        assert!(t.contains("<assistant>\nb\n</assistant>"));
    }

    /// Serve one HTTP response with `body` (close-delimited) and return the base URL.
    async fn serve(status: &'static str, body: &'static str) -> String {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        tokio::spawn(async move {
            loop {
                let Ok((mut s, _)) = l.accept().await else { return };
                let mut buf = Vec::new();
                let mut tmp = [0u8; 4096];
                loop {
                    let n = s.read(&mut tmp).await.unwrap_or(0);
                    buf.extend_from_slice(&tmp[..n]);
                    let txt = String::from_utf8_lossy(&buf).to_string();
                    if let Some(h) = txt.find("\r\n\r\n") {
                        let cl = txt[..h]
                            .lines()
                            .find_map(|l| {
                                l.to_ascii_lowercase()
                                    .strip_prefix("content-length:")
                                    .map(|v| v.trim().parse::<usize>().unwrap())
                            })
                            .unwrap_or(0);
                        if buf.len() >= h + 4 + cl {
                            break;
                        }
                    }
                    if n == 0 {
                        break;
                    }
                }
                let head = format!("HTTP/1.1 {status}\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n");
                let _ = s.write_all(head.as_bytes()).await;
                let _ = s.write_all(body.as_bytes()).await;
                let _ = s.shutdown().await;
            }
        });
        format!("http://{addr}")
    }

    fn cfg(p: Provider, base: String) -> ModelConfig {
        ModelConfig {
            provider: p,
            model: "m".into(),
            base_url: Some(base),
            api_key_env: Some("SLOP_TEST_NO_SUCH_KEY".into()),
            max_tokens: 100,
            claude_bin: "claude".into(),
        }
    }

    async fn run(m: &Model) -> (Result<String>, Vec<String>) {
        let mut got = Vec::new();
        let mut f = |s: &str| {
            got.push(s.to_string());
            true
        };
        let r = m.complete("sys", &[Message::user("hi")], &mut f, &CancellationToken::new()).await;
        (r, got)
    }

    #[tokio::test]
    async fn anthropic_end_to_end() {
        let body = "event: message_start\ndata: {\"type\":\"message_start\"}\n\n\
event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"Hel\"}}\n\n\
data: {\"type\":\"ping\"}\n\n\
data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"lo\"}}\n\n\
data: {\"type\":\"message_stop\"}\n\n";
        let base = serve("200 OK", body).await;
        let m = Model::new(cfg(Provider::Anthropic, base)).unwrap();
        let (r, got) = run(&m).await;
        assert_eq!(r.unwrap(), "Hello");
        assert_eq!(got, ["Hel", "lo"]);
    }

    #[tokio::test]
    async fn openai_end_to_end() {
        let body = "data: {\"choices\":[{\"delta\":{\"role\":\"assistant\"}}]}\n\n\
data: {\"choices\":[{\"delta\":{\"content\":\"A\"}}]}\n\n\
data: {\"choices\":[{\"delta\":{\"content\":\"B\"}}]}\n\n\
data: [DONE]\n\n";
        let base = serve("200 OK", body).await;
        let m = Model::new(cfg(Provider::OpenAi, base)).unwrap();
        let (r, got) = run(&m).await;
        assert_eq!(r.unwrap(), "AB");
        assert_eq!(got, ["A", "B"]);
    }

    #[tokio::test]
    async fn http_error_is_reported() {
        let base = serve("400 Bad Request", "{\"error\":\"nope\"}").await;
        let m = Model::new(cfg(Provider::OpenAi, base)).unwrap();
        let (r, _) = run(&m).await;
        let e = r.unwrap_err().to_string();
        assert!(e.contains("400") && e.contains("nope"), "{e}");
    }

    #[tokio::test]
    async fn cancel_is_prompt() {
        let m = Model::new(cfg(Provider::OpenAi, "http://127.0.0.1:9".into())).unwrap();
        let c = CancellationToken::new();
        c.cancel();
        let e = m.complete("s", &[Message::user("x")], &mut |_| true, &c).await.unwrap_err();
        assert_eq!(e.to_string(), "interrupted");
    }

    /// Fake `claude`: logs each spawn and each input line, answers every
    /// stream-json user line with deltas and a result.
    fn fake_claude(dir: &std::path::Path) -> String {
        let bin = dir.join("fake-claude");
        let log = dir.join("log");
        std::fs::write(
            &bin,
            format!(
                "#!/bin/sh\necho spawn >> {log}\nn=0\nwhile read -r line; do\n n=$((n+1))\n printf '%s\\n' \"$line\" >> {log}\n\
echo '{{\"type\":\"system\"}}'\n\
echo '{{\"type\":\"stream_event\",\"event\":{{\"type\":\"content_block_delta\",\"delta\":{{\"type\":\"text_delta\",\"text\":\"o\"}}}}}}'\n\
echo \"{{\\\"type\\\":\\\"stream_event\\\",\\\"event\\\":{{\\\"type\\\":\\\"content_block_delta\\\",\\\"delta\\\":{{\\\"type\\\":\\\"text_delta\\\",\\\"text\\\":\\\"k$n\\\"}}}}}}\"\n\
echo '{{\"type\":\"result\",\"is_error\":false,\"result\":\"ignored\"}}'\ndone\n",
                log = log.display()
            ),
        )
        .unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        bin.to_string_lossy().into()
    }

    #[tokio::test]
    async fn claude_cli_gets_base_url() {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("fake-claude");
        std::fs::write(&bin, "#!/bin/sh\nread -r line\necho \"{\\\"type\\\":\\\"result\\\",\\\"is_error\\\":false,\\\"result\\\":\\\"$ANTHROPIC_BASE_URL\\\"}\"\n").unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut c = cfg(Provider::ClaudeCli, String::new());
        c.claude_bin = bin.to_string_lossy().into();
        c.base_url = Some("http://proxy.local".into());
        let m = Model::new(c).unwrap();
        let a = m.complete("s", &[Message::user("x")], &mut |_| true, &CancellationToken::new()).await.unwrap();
        assert_eq!(a, "http://proxy.local");
    }

    #[tokio::test]
    async fn claude_cli_explains_interrupt_markers() {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("fake-claude");
        let script = r#"#!/bin/sh
read -r line
case "$*" in *"[Request interrupted by user]"*) r=told ;; *) r=untold ;; esac
echo "{\"type\":\"result\",\"is_error\":false,\"result\":\"$r\"}"
"#;
        std::fs::write(&bin, script).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut c = cfg(Provider::ClaudeCli, String::new());
        c.claude_bin = bin.to_string_lossy().into();
        let m = Model::new(c).unwrap();
        let a = m.complete("s", &[Message::user("x")], &mut |_| true, &CancellationToken::new()).await.unwrap();
        assert_eq!(a, "told");
    }

    #[tokio::test]
    async fn claude_cli_reuses_one_process_per_session() {
        let dir = tempfile::tempdir().unwrap();
        let mut c = cfg(Provider::ClaudeCli, String::new());
        c.claude_bin = fake_claude(dir.path());
        let m = Model::new(c).unwrap();
        let tok = CancellationToken::new();
        let mut got = Vec::new();
        let mut msgs = vec![Message::user("first")];
        let a = m
            .complete(
                "sys",
                &msgs,
                &mut |d| {
                    got.push(d.to_string());
                    true
                },
                &tok,
            )
            .await
            .unwrap();
        assert_eq!(a, "ok1");
        assert_eq!(got, ["o", "k1"]);
        msgs.push(Message::assistant(a));
        msgs.push(Message::user("second"));
        let b = m.complete("sys", &msgs, &mut |_| true, &tok).await.unwrap();
        assert_eq!(b, "ok2", "same process answers the second turn");
        // history changed (e.g. after /clear or compaction): restart, seed flattened
        let other = vec![Message::user("summary"), Message::assistant("ack"), Message::user("third")];
        let c3 = m.complete("sys", &other, &mut |_| true, &tok).await.unwrap();
        assert_eq!(c3, "ok1", "a new process starts counting again");
        let log = std::fs::read_to_string(dir.path().join("log")).unwrap();
        assert_eq!(log.matches("spawn").count(), 2, "{log}");
        assert!(log.contains("\"content\":\"second\""), "{log}");
        assert!(log.contains("<assistant>\\nack\\n</assistant>"), "{log}");
    }

    #[tokio::test]
    async fn claude_cli_interrupt_kills_and_restarts() {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("slow-claude");
        std::fs::write(&bin, format!("#!/bin/sh\necho spawn >> {}\nsleep 30\n", dir.path().join("log").display()))
            .unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut c = cfg(Provider::ClaudeCli, String::new());
        c.claude_bin = bin.to_string_lossy().into();
        let m = Model::new(c).unwrap();
        let tok = CancellationToken::new();
        let t2 = tok.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(200)).await;
            t2.cancel();
        });
        let start = std::time::Instant::now();
        let e = m.complete("s", &[Message::user("x")], &mut |_| true, &tok).await.unwrap_err();
        assert_eq!(e.to_string(), "interrupted");
        assert!(start.elapsed() < Duration::from_secs(5));
        assert!(m.cli.lock().await.is_none(), "interrupted process is dropped");
    }
}
