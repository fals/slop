//! Session core: the bash-only loop (ADR 0001).
use crate::config::{self, Config};
use crate::hooks::{HookCtx, HookEvent, HookOutcome, Hooks};
use crate::model::Model;
use crate::skills;
use crate::types::{Command, Event, Message};
use serde_json::{Value, json};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::AsyncReadExt;
use tokio::sync::{broadcast, mpsc};
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Default)]
pub struct SessionState {
    pub busy: bool,
    pub model: String,
    pub parent_socket: Option<String>,
    /// (child id, child socket)
    pub children: Vec<(String, String)>,
    pub socket: String,
}

#[derive(Clone)]
pub struct SessionHandle {
    pub id: String,
    pub cwd: std::path::PathBuf,
    pub cmd: mpsc::UnboundedSender<Command>,
    pub events: broadcast::Sender<Event>,
    pub state: Arc<Mutex<SessionState>>,
    /// Token of the in-flight turn; replaced at each turn start.
    pub current: Arc<Mutex<CancellationToken>>,
}

impl SessionHandle {
    pub fn send(&self, c: Command) {
        let _ = self.cmd.send(c);
    }
    pub fn interrupt(&self) {
        self.current.lock().unwrap().cancel();
    }
    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.events.subscribe()
    }
}

pub struct SessionOpts {
    pub id: String,
    /// Resume from this transcript (JSONL of Message).
    pub resume: Option<std::path::PathBuf>,
}

/// Spawn the session task. Returns immediately.
pub fn spawn(cfg: Config, opts: SessionOpts) -> SessionHandle {
    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
    let (events, _) = broadcast::channel(1024);
    let state = Arc::new(Mutex::new(SessionState {
        model: cfg.model.model.clone(),
        parent_socket: std::env::var("SLOP_SOCKET").ok().filter(|s| !s.is_empty()),
        ..Default::default()
    }));
    let current = Arc::new(Mutex::new(CancellationToken::new()));
    let handle = SessionHandle { id: opts.id.clone(), cwd: cfg.cwd.clone(), cmd: cmd_tx, events, state, current };
    let h = handle.clone();
    tokio::spawn(async move {
        let mut s = Session::new(cfg, opts, h);
        s.run(cmd_rx).await;
    });
    handle
}

pub fn new_session_id() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let t = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    format!("{:x}{:04x}", t.as_secs(), (t.subsec_nanos() ^ std::process::id()) & 0xffff)
}

// ---------------------------------------------------------------------------
// Session task
// ---------------------------------------------------------------------------

const ACK: &str = "Understood. I have the summary and will continue from here.";

struct Session {
    cfg: Config,
    h: SessionHandle,
    model: Option<Model>,
    hooks: Hooks,
    ctx: HookCtx,
    system: String,
    msgs: Vec<Message>,
    path: PathBuf,
    file: Option<std::fs::File>,
    /// SessionStart context waiting for the next user message.
    pending_ctx: Vec<String>,
    resume: Option<PathBuf>,
    usage: crate::types::Usage,
}

impl Session {
    fn new(cfg: Config, opts: SessionOpts, h: SessionHandle) -> Self {
        let path = config::data_home().join("slop/sessions").join(format!("{}.jsonl", opts.id));
        let ctx = HookCtx {
            session_id: opts.id,
            transcript_path: path.clone(),
            cwd: cfg.cwd.clone(),
            project_dir: cfg.project_dir.clone(),
        };
        Session {
            cfg,
            h,
            model: None,
            hooks: Hooks::default(),
            ctx,
            system: String::new(),
            msgs: Vec::new(),
            path,
            file: None,
            pending_ctx: Vec::new(),
            resume: opts.resume,
            usage: Default::default(),
        }
    }

    fn emit(&self, e: Event) {
        let _ = self.h.events.send(e);
    }

    fn error(&self, text: impl Into<String>) {
        self.emit(Event::Error { text: text.into() });
    }

    fn set_busy(&self, b: bool) {
        self.h.state.lock().unwrap().busy = b;
    }

    fn count_usage(&mut self, last: crate::types::Usage) {
        if last == crate::types::Usage::default() {
            return;
        }
        self.usage.add(last);
        self.emit(Event::Usage { last, total: self.usage });
    }

    /// Append to the transcript and the JSONL file.
    fn push(&mut self, m: Message) {
        // Keep roles alternating (APIs reject two user turns in a row, e.g.
        // after an interrupted model call): merge into the previous message.
        if let Some(last) = self.msgs.last_mut().filter(|l| l.role == m.role) {
            last.content.push_str("\n\n");
            last.content.push_str(&m.content);
            self.rewrite_file();
            return;
        }
        if let (Some(f), Ok(line)) = (self.file.as_mut(), serde_json::to_string(&m)) {
            let _ = writeln!(f, "{line}");
        }
        self.msgs.push(m);
    }

    /// Rewrite the whole transcript file from `self.msgs`.
    fn rewrite_file(&mut self) {
        let mut out = String::new();
        for m in &self.msgs {
            if let Ok(l) = serde_json::to_string(m) {
                out.push_str(&l);
                out.push('\n');
            }
        }
        if std::fs::write(&self.path, out).is_ok() {
            self.file = std::fs::OpenOptions::new().append(true).open(&self.path).ok();
        }
    }

    fn transcript_chars(&self) -> usize {
        self.msgs.iter().map(|m| m.content.chars().count()).sum()
    }

    fn make_model(&mut self) {
        match Model::new(self.cfg.model.clone()) {
            Ok(m) => self.model = Some(m),
            Err(e) => {
                self.model = None;
                self.error(format!("model: {e:#}"));
            }
        }
    }

    /// Run a hook and surface its user-visible output as events.
    async fn hook(&self, ev: HookEvent, target: Option<&str>, extra: Value) -> HookOutcome {
        let out = self.hooks.run(ev, target, extra, &self.ctx).await;
        let name = ev.name().to_string();
        for t in &out.user_messages {
            self.emit(Event::Hook { hook_event: name.clone(), text: t.clone(), blocking: false });
        }
        for t in &out.additional_context {
            self.emit(Event::Hook { hook_event: name.clone(), text: t.clone(), blocking: false });
        }
        if let Some(b) = &out.block {
            self.emit(Event::Hook { hook_event: name.clone(), text: b.clone(), blocking: true });
        }
        if let Some(s) = &out.stop {
            self.emit(Event::Hook { hook_event: name, text: s.clone(), blocking: true });
        }
        out
    }

    async fn session_start(&mut self, source: &str) {
        let out = self.hook(HookEvent::SessionStart, Some(source), json!({ "source": source })).await;
        self.pending_ctx.extend(out.additional_context);
    }

    async fn run(&mut self, mut rx: mpsc::UnboundedReceiver<Command>) {
        self.startup().await;
        while let Some(cmd) = rx.recv().await {
            match cmd {
                Command::User(text) => self.user(text).await,
                Command::Clear => {
                    self.msgs.clear();
                    self.pending_ctx.clear();
                    self.rewrite_file();
                    self.emit(Event::Cleared);
                    self.session_start("clear").await;
                }
                Command::Compact => {
                    let _ = self.compact("manual").await;
                }
                Command::SetModel(m) => {
                    self.cfg.model.model = m.clone();
                    self.make_model();
                    self.h.state.lock().unwrap().model = m.clone();
                    self.emit(Event::ModelChanged { model: m });
                }
                Command::Shutdown => break,
            }
        }
        let out = self.hook(HookEvent::SessionEnd, None, json!({ "reason": "exit" })).await;
        let _ = out;
        self.emit(Event::SessionEnded);
    }

    async fn startup(&mut self) {
        if let Some(dir) = self.path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        // Resume: copy old transcript into the new file.
        let mut old = Vec::new();
        if let Some(p) = &self.resume {
            match std::fs::read_to_string(p) {
                Ok(s) => old = s.lines().filter_map(|l| serde_json::from_str::<Message>(l).ok()).collect(),
                Err(e) => self.error(format!("resume {}: {e}", p.display())),
            }
        }
        self.msgs = old;
        self.rewrite_file();
        if self.file.is_none() {
            self.file = std::fs::OpenOptions::new().create(true).append(true).open(&self.path).ok();
        }

        let (hooks, skills) = if self.cfg.bare {
            (Hooks::default(), Vec::new())
        } else {
            (Hooks::load(&self.cfg.project_dir), skills::discover(&self.cfg.project_dir))
        };
        self.hooks = hooks;
        self.system = build_system(&self.cfg, &skills::prompt_section(&skills));
        self.make_model();

        let socket = {
            let mut st = self.h.state.lock().unwrap();
            st.model = self.cfg.model.model.clone();
            st.socket.clone()
        };
        self.emit(Event::SessionStarted {
            id: self.h.id.clone(),
            socket,
            cwd: self.cfg.cwd.display().to_string(),
            model: self.cfg.model.model.clone(),
        });
        if !self.msgs.is_empty() {
            self.emit(Event::Resumed { messages: self.msgs.clone() });
        }
        let source = if self.resume.is_some() { "resume" } else { "startup" };
        self.session_start(source).await;
    }

    async fn user(&mut self, text: String) {
        let out = self.hook(HookEvent::UserPromptSubmit, None, json!({ "prompt": text })).await;
        if out.block.is_some() || out.stop.is_some() {
            self.emit(Event::TurnDone { final_text: String::new() });
            return;
        }
        let mut content = String::new();
        for c in self.pending_ctx.drain(..) {
            content.push_str(&reminder(&c));
            content.push('\n');
        }
        content.push_str(&text);
        for c in &out.additional_context {
            content.push('\n');
            content.push_str(&reminder(c));
        }
        self.push(Message::user(content));
        self.emit(Event::UserMessage { text });
        self.turn().await;
    }

    async fn turn(&mut self) {
        let token = CancellationToken::new();
        *self.h.current.lock().unwrap() = token.clone();
        self.set_busy(true);
        self.emit(Event::TurnStarted);
        let final_text = self.steps(&token).await;
        self.set_busy(false);
        self.emit(Event::TurnDone { final_text });
    }

    /// The model/command loop. Returns the final text of the turn.
    async fn steps(&mut self, token: &CancellationToken) -> String {
        let mut stop_hook_active = false;
        for _ in 0..self.cfg.max_steps {
            if self.transcript_chars() > self.cfg.compact_at_chars {
                let _ = self.compact("auto").await;
            }
            let Some(model) = self.model.as_ref() else {
                self.error("no model backend available");
                return String::new();
            };
            let events = self.h.events.clone();
            // Stop generating once the first complete command is in: only it
            // runs, and a model without a real tool call keeps going (it
            // imagines the output and issues more calls).
            let mut acc = String::new();
            let mut on_delta = move |t: &str| {
                let _ = events.send(Event::AssistantDelta { text: t.to_string() });
                acc.push_str(t);
                !(t.contains(['`', '>']) && first_action_end(&acc).is_some())
            };
            let res = model.complete(&self.system, &self.msgs, &mut on_delta, token).await;
            let last = model.last_usage();
            self.count_usage(last);
            let text = match res {
                Ok(t) => t,
                Err(e) => {
                    if token.is_cancelled() {
                        self.emit(Event::Info { text: "interrupted".into() });
                    } else {
                        self.error(format!("{e:#}"));
                    }
                    return String::new();
                }
            };
            let text = match first_action_end(&text) {
                Some(end) => text[..end].to_string(),
                None => text,
            };
            self.push(Message::assistant(text.clone()));
            self.emit(Event::AssistantDone { text: text.clone() });

            let mut blocks = parse_bash_blocks(&text);
            let warned = self.msgs.iter().rev().nth(1).is_some_and(|m| m.content == FORMAT_ERROR);
            if blocks.is_empty() && looks_like_tool_call(&text) && !warned {
                // An attempted action in a format we do not run: say so, don't end the turn.
                self.push(Message::user(FORMAT_ERROR));
                continue;
            }
            if blocks.is_empty() {
                let out = self.hook(HookEvent::Stop, None, json!({ "stop_hook_active": stop_hook_active })).await;
                // `continue: false` wins over `decision: block`: the turn ends.
                if let Some(reason) = out.block.filter(|_| out.stop.is_none()) {
                    self.push(Message::user(reason));
                    stop_hook_active = true;
                    continue;
                }
                return text;
            }
            let extra_blocks = blocks.len() - 1;
            let mut command = blocks.swap_remove(0);

            let mut obs_notes = Vec::new();
            let pre = self
                .hook(
                    HookEvent::PreToolUse,
                    Some("Bash"),
                    json!({ "tool_name": "Bash", "tool_input": { "command": command, "description": "" } }),
                )
                .await;
            if let Some(reason) = pre.stop {
                return reason;
            }
            obs_notes.extend(pre.additional_context);
            let mut stop_after = None;
            let observation;
            if let Some(reason) = pre.block {
                observation = format!("Command blocked by hook: {reason}");
            } else {
                if let Some(c) = pre.updated_command {
                    command = c;
                }
                self.emit(Event::CommandStart { command: command.clone() });
                let r = run_command(
                    &command,
                    &self.cfg.cwd,
                    &self.exec_env(),
                    Duration::from_secs(self.cfg.command_timeout_secs),
                    token,
                )
                .await;
                let (shown, truncated) = truncate_output(&r.output, self.cfg.output_limit);
                self.emit(Event::CommandDone {
                    command: command.clone(),
                    output: shown.clone(),
                    exit_code: r.exit_code,
                    truncated,
                });
                let post = self
                    .hook(
                        HookEvent::PostToolUse,
                        Some("Bash"),
                        json!({
                            "tool_name": "Bash",
                            "tool_input": { "command": command, "description": "" },
                            "tool_response": {
                                "stdout": shown, "stderr": "", "exit_code": r.exit_code,
                                "interrupted": r.interrupted,
                            },
                        }),
                    )
                    .await;
                let mut o = format_observation(r.exit_code, &shown);
                if r.timed_out {
                    obs_notes
                        .push(format!("Command timed out after {}s and was killed.", self.cfg.command_timeout_secs));
                }
                if r.interrupted {
                    obs_notes.push("Command was interrupted by the user and killed.".into());
                }
                obs_notes.extend(post.block);
                obs_notes.extend(post.additional_context);
                stop_after = post.stop;
                observation = std::mem::take(&mut o);
                if r.interrupted {
                    let mut obs = observation;
                    append_notes(&mut obs, &obs_notes);
                    self.push(Message::user(obs));
                    self.emit(Event::Info { text: "interrupted".into() });
                    return String::new();
                }
            }
            if extra_blocks > 0 {
                obs_notes.push(format!(
                    "Your reply contained {} bash blocks; only the first was executed. Send exactly one block per reply.",
                    extra_blocks + 1
                ));
            }
            let mut obs = observation;
            append_notes(&mut obs, &obs_notes);
            self.push(Message::user(obs));
            if let Some(reason) = stop_after {
                return reason;
            }
        }
        self.error("step limit reached");
        String::new()
    }

    fn exec_env(&self) -> Vec<(String, String)> {
        let mut env = vec![
            ("SLOP_SESSION_ID".to_string(), self.h.id.clone()),
            ("CLAUDE_PROJECT_DIR".to_string(), self.cfg.project_dir.display().to_string()),
        ];
        let sock = self.h.state.lock().unwrap().socket.clone();
        if !sock.is_empty() {
            env.push(("SLOP_SOCKET".to_string(), sock));
        }
        // nested `slop -p` must work even when slop is not installed on PATH.
        if let Some(dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())) {
            let path = std::env::var("PATH").unwrap_or_default();
            env.push(("PATH".to_string(), format!("{}:{path}", dir.display())));
        }
        env
    }

    /// Replace the transcript with a model-written summary.
    async fn compact(&mut self, trigger: &str) -> bool {
        let out = self
            .hook(HookEvent::PreCompact, Some(trigger), json!({ "trigger": trigger, "custom_instructions": "" }))
            .await;
        if out.block.is_some() && trigger == "manual" {
            return false;
        }
        if self.msgs.is_empty() {
            self.emit(Event::Info { text: "nothing to compact".into() });
            return false;
        }
        let Some(model) = self.model.as_ref() else {
            self.error("no model backend available");
            return false;
        };
        let mut transcript = String::new();
        for m in &self.msgs {
            let who = if m.role == crate::types::Role::User { "USER" } else { "ASSISTANT" };
            let (c, _) = truncate_output(&m.content, 8000);
            transcript.push_str(&format!("[{who}]\n{c}\n\n"));
        }
        let ask = format!(
            "<transcript>\n{transcript}</transcript>\n\nWrite a dense handoff summary of the conversation above so \
             work can continue with no other context. Include: the user's task and constraints, decisions made, \
             files touched (with paths), current state (what works, what fails), and concrete next steps. \
             Keep exact paths, commands and error messages that matter. Reply with the summary only, no bash block."
        );
        let system = "You write precise handoff summaries of coding-agent sessions.";
        let token = self.h.current.lock().unwrap().clone();
        let token = if token.is_cancelled() { CancellationToken::new() } else { token };
        let mut sink = |_: &str| true;
        let res = model.complete(system, &[Message::user(ask)], &mut sink, &token).await;
        let last = model.last_usage();
        self.count_usage(last);
        let summary = match res {
            Ok(s) if !s.trim().is_empty() => s.trim().to_string(),
            Ok(_) => {
                self.error("compaction produced an empty summary");
                return false;
            }
            Err(e) => {
                self.error(format!("compaction failed: {e:#}"));
                return false;
            }
        };
        self.msgs =
            vec![Message::user(format!("Summary of the conversation so far:\n{summary}")), Message::assistant(ACK)];
        self.rewrite_file();
        self.emit(Event::Compacted { summary });
        self.session_start("compact").await;
        true
    }
}

fn reminder(s: &str) -> String {
    format!("<system-reminder>\n{s}\n</system-reminder>")
}

fn append_notes(obs: &mut String, notes: &[String]) {
    for n in notes {
        obs.push_str("\n\n");
        obs.push_str(n);
    }
}

fn format_observation(code: i32, output: &str) -> String {
    format!("<returncode>{code}</returncode>\n<output>\n{output}\n</output>")
}

// ---------------------------------------------------------------------------
// System prompt
// ---------------------------------------------------------------------------

const INSTRUCTION_CAP: usize = 20 * 1024;

fn read_capped(p: &Path) -> Option<String> {
    let s = std::fs::read_to_string(p).ok()?;
    if s.trim().is_empty() {
        return None;
    }
    if s.len() <= INSTRUCTION_CAP {
        return Some(s);
    }
    let mut end = INSTRUCTION_CAP;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    Some(format!("{}\n[... truncated ...]", &s[..end]))
}

fn civil_date(secs: u64) -> String {
    let z = (secs / 86400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

fn git_branch(cwd: &Path) -> Option<String> {
    let o = std::process::Command::new("git")
        .args(["rev-parse", "--abbrev-ref", "HEAD"])
        .current_dir(cwd)
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    let s = String::from_utf8_lossy(&o.stdout).trim().to_string();
    (o.status.success() && !s.is_empty()).then_some(s)
}

/// Interactive sessions only: a headless parent exits when its turn ends, so a
/// result injected later would be lost.
const BACKGROUND_AGENT: &str = "- A sub-agent that may take more than a few seconds runs in the background, so the \
user is not blocked: `(echo '[sub-agent result: <label>]'; slop -p \"<task>\" 2>&1) | slop ctl \"$SLOP_SOCKET\" \
inject - >/dev/null 2>&1 &`. Then end your turn, do not wait or poll: its answer arrives as a message that starts \
with that label. It comes from the sub-agent, not from the user.\n";

/// Build the system prompt. `skills_section` comes from `skills::prompt_section`.
pub fn build_system(cfg: &Config, skills_section: &str) -> String {
    let cwd = cfg.cwd.display();
    let mut p = format!(
        "You are slop, a coding agent working in the user's terminal. Your only tool is bash.\n\
\n\
# How to act\n\
- To run a command, reply with exactly ONE fenced block: ```bash ... ```. Everything else in the reply is \
your reasoning or explanation. Never put more than one bash block in a reply; only the first is run. \
A command you only show the user goes in a ```sh block, which is never run. \
There is no tool-calling API: never write tool-call XML such as <invoke>.\n\
- You will receive the result in the next message as <returncode> and <output> (stdout and stderr merged).\n\
- Each command runs in a fresh `bash -c` in {cwd}. Nothing persists between commands: no `cd`, exports or \
shell state. Chain with `&&` or use absolute paths.\n\
- Commands must be non-interactive. Never start vim, less, top, or anything that waits for input. Look at \
files with `sed -n 'A,Bp'`, `head`, `tail`, `grep -n`, `cat`. Output over {} characters loses its middle: narrow it down, unless \
project instructions or a skill say to read a tool's output whole.\n\
- A command is killed after {} s. If a tool has its own wait limit, set it below that; run longer work in the \
background with output to a file.\n\
- Work in few, larger steps. When a change needs several edits or touches several files, write ONE \
`python3 - <<'EOF'` script that applies all of them and then runs the check (tests, the program), printing only \
what you need to see. Edit by exact replacement: `s = p.read_text(); assert s.count(old) == 1, old; \
p.write_text(s.replace(old, new))`. Never rewrite an existing file to change part of it. Create new files with \
`cat > file <<'EOF'`.\n\
- Save steps: put independent commands in one block (e.g. `cat a.py b.py; ls tests`).\n\
- Be terse: outside the bash block write at most one short sentence. Do not narrate, restate output, or explain \
code you are about to write.\n\
- Verify your work: run the tests, build, or the program itself before claiming success.\n\
- Explore before changing: use `ls`, `grep -rn`, `git status`, `git diff`.\n\
- When you are finished, or need to ask the user something, reply WITHOUT a bash block. That reply goes to \
the user: 1-3 sentences on what changed and how you verified it, no lists unless asked.\n\
\n\
# Sub-agents and control\n\
- `slop -p \"<task>\"` runs a nested agent on a task and prints its final answer on stdout. Use it for \
independent subtasks.\n\
{}- Every session has a control socket (see $SLOP_SOCKET); `slop ctl list` shows live sessions and \
`slop ctl <id|socket> status|interrupt|subscribe|inject <text>` drives one.\n\
\n\
# Environment\n\
- cwd: {cwd}\n\
- project dir: {}\n\
- os: {}\n\
- date: {}\n",
        cfg.output_limit,
        cfg.command_timeout_secs,
        if cfg.headless { "" } else { BACKGROUND_AGENT },
        cfg.project_dir.display(),
        std::env::consts::OS,
        civil_date(
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
        ),
    );
    if let Some(b) = git_branch(&cfg.cwd) {
        p.push_str(&format!("- git branch: {b}\n"));
    }
    let files = [
        (cfg.project_dir.join("AGENTS.md"), "AGENTS.md"),
        (cfg.project_dir.join("CLAUDE.md"), "CLAUDE.md"),
        (config::home().join(".claude/CLAUDE.md"), "~/.claude/CLAUDE.md"),
    ];
    for (path, label) in files.iter().filter(|_| !cfg.bare) {
        if let Some(c) = read_capped(path) {
            p.push_str(&format!("\n# Project instructions ({label})\n{c}\n"));
        }
    }
    if !skills_section.trim().is_empty() {
        p.push('\n');
        p.push_str(skills_section);
        p.push('\n');
    }
    p
}

// ---------------------------------------------------------------------------
// Parsing and truncation
// ---------------------------------------------------------------------------

const FORMAT_ERROR: &str = "Your reply contained no runnable command. Only bash runs here: there are no \
Read/Edit/other tools. Reply with exactly one fenced ```bash block, or, if you are finished, with your final \
answer and no code fence.";

/// Tool-call syntax from other harnesses, or a fence that never closed.
fn looks_like_tool_call(text: &str) -> bool {
    text.contains("<invoke")
        || text.contains("<function_calls")
        || text.contains("<parameter name=")
        || text.lines().any(|l| l.trim().strip_prefix("```").is_some_and(is_command))
}

/// Commands in a reply: ```bash fences; if there are none, Claude-style
/// `<invoke name="bash"><parameter name="command">` calls, which models
/// trained on tool use write out of habit. Rejecting them costs a whole
/// regenerated turn, so they are accepted as the same text action.
pub fn parse_bash_blocks(text: &str) -> Vec<String> {
    let fenced: Vec<String> = parse_fences(text).iter().map(|c| strip_xml_tail(c)).collect();
    if !fenced.is_empty() {
        return fenced;
    }
    // Seen in practice: `<invoke name="bash"><parameter name="command">`,
    // `<invoke><parameter name="bash">`, ... — any command-like parameter.
    static PARAM: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r#"(?s)<parameter name="(?i:command|bash|shell|cmd|script)">(.*?)</parameter>"#).unwrap()
    });
    PARAM.captures_iter(text).map(|c| c[1].trim_matches('\n').to_string()).collect()
}

/// Byte offset just past the first complete action: the closing fence of the
/// first ```bash block, or the `</parameter>` of a command-like tool call.
pub fn first_action_end(text: &str) -> Option<usize> {
    let mut fence_end = None;
    let mut in_bash = false;
    let mut pos = 0;
    for line in text.split_inclusive('\n') {
        let t = line.trim();
        let complete = line.ends_with('\n');
        if in_bash {
            if t == "```" {
                fence_end = Some(pos + line.len());
                break;
            }
        } else if let Some(lang) = t.strip_prefix("```") {
            // only a complete opener line counts (`bash` may still be streaming)
            in_bash = complete && is_command(lang);
        }
        pos += line.len();
    }
    static PARAM_END: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r#"(?s)<parameter name="(?i:command|bash|shell|cmd|script)">.*?</parameter>"#).unwrap()
    });
    let xml_end = PARAM_END.find(text).map(|m| m.end());
    match (fence_end, xml_end) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

/// Drop tool-call closing tags the model leaves inside a fenced command
/// (`...</parameter>` on the last line, `</invoke>` lines): bash would fail on them.
fn strip_xml_tail(cmd: &str) -> String {
    let mut lines: Vec<&str> = cmd.lines().collect();
    while let Some(last) = lines.last() {
        let t = last.trim();
        if t.is_empty() || matches!(t, "</parameter>" | "</invoke>" | "</function_calls>") {
            lines.pop();
            continue;
        }
        break;
    }
    if let Some(last) = lines.last_mut() {
        let mut t = *last;
        for tag in ["</function_calls>", "</invoke>", "</parameter>"] {
            t = t.trim_end().strip_suffix(tag).unwrap_or(t);
        }
        *last = t;
    }
    lines.join("\n")
}

/// Whether a fence with this language is a command to run. Only `bash` is: a ```sh
/// block is an example for the user, and running it would act on their behalf.
pub fn is_command(lang: &str) -> bool {
    lang.trim().eq_ignore_ascii_case("bash")
}

/// All complete ```bash blocks, in order. Blocks in other languages are skipped; an
/// unterminated fence yields nothing.
fn parse_fences(text: &str) -> Vec<String> {
    let opener = |t: &str| t.strip_prefix("```").map(is_command);
    let mut out = Vec::new();
    let mut cur: Option<(bool, Vec<&str>)> = None;
    for line in text.lines() {
        let t = line.trim();
        match &mut cur {
            None => {
                if let Some(is_bash) = opener(t) {
                    cur = Some((is_bash, Vec::new()));
                }
            }
            // A ```bash line always opens a command, even inside another fence:
            // a stray bare fence earlier in the reply must not swallow it.
            Some((false, _)) if opener(t) == Some(true) => cur = Some((true, Vec::new())),
            Some((is_bash, lines)) => {
                if t == "```" {
                    if *is_bash {
                        out.push(lines.join("\n"));
                    }
                    cur = None;
                } else {
                    lines.push(line);
                }
            }
        }
    }
    out
}

/// Keep head and tail halves of `s` when it exceeds `limit` chars.
/// Returns (text, truncated).
pub fn truncate_output(s: &str, limit: usize) -> (String, bool) {
    let n = s.chars().count();
    if n <= limit {
        return (s.to_string(), false);
    }
    let half = limit / 2;
    let head_end = s.char_indices().nth(half).map_or(s.len(), |(i, _)| i);
    let tail_start = s.char_indices().nth(n - half).map_or(s.len(), |(i, _)| i);
    let omitted = n - 2 * half;
    (
        format!(
            "{}\n[... {omitted} chars omitted; use head/tail/sed -n/grep to see specific parts ...]\n{}",
            &s[..head_end],
            &s[tail_start..]
        ),
        true,
    )
}

// ---------------------------------------------------------------------------
// Command execution
// ---------------------------------------------------------------------------

const CAPTURE_CAP: usize = 10 * 1024 * 1024;

#[derive(Debug)]
pub struct ExecResult {
    pub output: String,
    pub exit_code: i32,
    pub timed_out: bool,
    pub interrupted: bool,
}

fn kill_group(pid: u32) {
    // SAFETY: plain syscall; a negative pid targets the process group we created
    // with process_group(0). Failure (already gone) is harmless.
    unsafe {
        libc::kill(-(pid as i32), libc::SIGKILL);
    }
}

/// Run `bash -c cmd` in `cwd` with stdout and stderr merged in arrival order.
/// Kills the whole process group on timeout or cancellation.
pub async fn run_command(
    cmd: &str,
    cwd: &Path,
    env: &[(String, String)],
    timeout: Duration,
    cancel: &CancellationToken,
) -> ExecResult {
    let fail = |e: String| ExecResult { output: e, exit_code: 127, timed_out: false, interrupted: false };
    let (reader, writer) = match std::io::pipe() {
        Ok(p) => p,
        Err(e) => return fail(format!("pipe: {e}")),
    };
    let writer2 = match writer.try_clone() {
        Ok(w) => w,
        Err(e) => return fail(format!("pipe: {e}")),
    };
    let mut c = tokio::process::Command::new("bash");
    c.arg("-c")
        .arg(cmd)
        .current_dir(cwd)
        .stdin(std::process::Stdio::null())
        .stdout(writer)
        .stderr(writer2)
        .env_remove("SLOP_SOCKET")
        .env("PAGER", "cat")
        .env("GIT_PAGER", "cat")
        .env("TERM", "dumb")
        .env("NO_COLOR", "1")
        .process_group(0)
        .kill_on_drop(true);
    for (k, v) in env {
        c.env(k, v);
    }
    let mut child = match c.spawn() {
        Ok(ch) => ch,
        Err(e) => return fail(format!("failed to spawn bash: {e}")),
    };
    drop(c); // closes our copies of the write end
    let pid = child.id().unwrap_or(0);
    let mut rx = match tokio::net::unix::pipe::Receiver::from_owned_fd(reader.into()) {
        Ok(r) => r,
        Err(e) => {
            kill_group(pid);
            return fail(format!("pipe: {e}"));
        }
    };

    let mut buf: Vec<u8> = Vec::new();
    let mut chunk = vec![0u8; 16 * 1024];
    let mut eof = false;
    let (mut timed_out, mut interrupted) = (false, false);
    let sleep = tokio::time::sleep(timeout);
    tokio::pin!(sleep);
    let status = loop {
        tokio::select! {
            r = rx.read(&mut chunk), if !eof => match r {
                Ok(0) | Err(_) => eof = true,
                Ok(n) => {
                    let room = CAPTURE_CAP.saturating_sub(buf.len());
                    buf.extend_from_slice(&chunk[..n.min(room)]);
                }
            },
            st = child.wait() => break st.ok(),
            () = &mut sleep => { timed_out = true; kill_group(pid); break child.wait().await.ok(); }
            () = cancel.cancelled() => { interrupted = true; kill_group(pid); break child.wait().await.ok(); }
        }
    };
    // Drain what is left; a surviving background child may hold the pipe open,
    // so never wait for EOF for long.
    if !eof {
        let _ = tokio::time::timeout(Duration::from_millis(150), async {
            loop {
                match rx.read(&mut chunk).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        let room = CAPTURE_CAP.saturating_sub(buf.len());
                        buf.extend_from_slice(&chunk[..n.min(room)]);
                    }
                }
            }
        })
        .await;
    }
    use std::os::unix::process::ExitStatusExt;
    let exit_code = match status {
        Some(s) => s.code().or_else(|| s.signal().map(|g| 128 + g)).unwrap_or(-1),
        None => -1,
    };
    let mut output = String::from_utf8_lossy(&buf).into_owned();
    if buf.len() >= CAPTURE_CAP {
        output.push_str("\n[output capture limit reached; the rest was discarded]");
    }
    ExecResult { output, exit_code, timed_out, interrupted }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_call_xml_is_accepted_as_a_command() {
        let t = "<invoke name=\"bash\">\n<parameter name=\"command\">python3 - <<'EOF'\nprint(1)\nEOF\npytest -q</parameter>\n</invoke>";
        assert_eq!(parse_bash_blocks(t), vec!["python3 - <<'EOF'\nprint(1)\nEOF\npytest -q".to_string()]);
        let t = "<invoke>\n<parameter name=\"bash\">ls -la</parameter>\n</invoke>";
        assert_eq!(parse_bash_blocks(t), vec!["ls -la".to_string()]);
        let t = "```bash\ncat x\npython3 -m unittest -q 2>&1 | tail -15</parameter>\n</invoke>\n```";
        assert_eq!(parse_bash_blocks(t), vec!["cat x\npython3 -m unittest -q 2>&1 | tail -15".to_string()]);
        // a fence wins over XML in the same reply
        let t = "<invoke name=\"bash\"><parameter name=\"command\">echo a</parameter></invoke>\n```bash\necho b\n```";
        assert_eq!(parse_bash_blocks(t), vec!["echo b".to_string()]);
    }

    #[test]
    fn action_end_stops_after_first_command() {
        let t = "plan\n```bash\nls\n```\nimagined output\n```bash\nrm -rf x\n```";
        let end = first_action_end(t).unwrap();
        assert_eq!(&t[..end], "plan\n```bash\nls\n```\n");
        assert_eq!(first_action_end("```bash\nls\n"), None, "still streaming");
        assert_eq!(first_action_end("```bash\nls\n``"), None);
        assert_eq!(first_action_end("text only"), None);
        let x = "<invoke name=\"bash\">\n<parameter name=\"command\">ls</parameter>\n</invoke>\n<invoke name=\"bash\">";
        assert_eq!(
            &x[..first_action_end(x).unwrap()],
            "<invoke name=\"bash\">\n<parameter name=\"command\">ls</parameter>"
        );
        // a stray bare fence before the real block
        let s = "```\nnote\n```bash\necho hi\n```\nmore";
        assert_eq!(&s[..first_action_end(s).unwrap()], "```\nnote\n```bash\necho hi\n```\n");
    }

    #[test]
    fn stray_fence_does_not_swallow_bash_block() {
        let t = "<invoke name=\"bash\">x</invoke>\n```\n\nI'll run it properly:\n\n```bash\nls -la\n```\n";
        assert_eq!(parse_bash_blocks(t), vec!["ls -la".to_string()]);
        assert!(looks_like_tool_call("<invoke name=\"bash\">"));
        assert!(looks_like_tool_call("```bash\nls"));
        assert!(!looks_like_tool_call("All done, tests pass."));
    }

    fn tok() -> CancellationToken {
        CancellationToken::new()
    }

    async fn sh(cmd: &str, secs: u64) -> ExecResult {
        run_command(cmd, Path::new("/tmp"), &[], Duration::from_secs(secs), &tok()).await
    }

    #[test]
    fn parse_variants() {
        for lang in ["bash", "Bash"] {
            let t = format!("thinking\n```{lang}\nls -la\n```\ndone");
            assert_eq!(parse_bash_blocks(&t), vec!["ls -la"]);
        }
    }

    #[test]
    fn parse_first_and_count() {
        let t = "```bash\necho 1\n```\ntext\n```bash\necho 2\necho 3\n```";
        let b = parse_bash_blocks(t);
        assert_eq!(b.len(), 2);
        assert_eq!(b[0], "echo 1");
        assert_eq!(b[1], "echo 2\necho 3");
    }

    #[test]
    fn parse_none_and_unterminated_and_other_lang() {
        assert!(parse_bash_blocks("just words").is_empty());
        // examples for the user are not commands, and do not hide a real one
        for lang in ["sh", "shell", "console"] {
            let t = format!("Try:\n```{lang}\nrm -rf x\n```\n");
            assert!(parse_bash_blocks(&t).is_empty() && first_action_end(&t).is_none());
            assert!(!looks_like_tool_call(&t));
            assert_eq!(parse_bash_blocks(&format!("{t}```bash\nls\n```\n")), vec!["ls"]);
        }
        assert!(parse_bash_blocks("```bash\nrm -rf /tmp/x").is_empty());
        let t = "```python\nprint(1)\n```\n```bash\nls\n```";
        assert_eq!(parse_bash_blocks(t), vec!["ls"]);
    }

    #[test]
    fn truncation() {
        let (s, t) = truncate_output("short", 100);
        assert_eq!((s.as_str(), t), ("short", false));
        let big = "é".repeat(1000);
        let (s, t) = truncate_output(&big, 100);
        assert!(t);
        assert!(s.contains("[... 900 chars omitted;"));
        assert!(s.starts_with(&"é".repeat(50)));
        assert!(s.ends_with(&"é".repeat(50)));
    }

    #[test]
    fn date_format() {
        assert_eq!(civil_date(0), "1970-01-01");
        assert_eq!(civil_date(1_781_568_000), "2026-06-16");
    }

    #[tokio::test]
    async fn exec_exit_codes_and_merge() {
        let r = sh("echo out; echo err >&2; exit 3", 10).await;
        assert_eq!(r.exit_code, 3);
        assert_eq!(r.output, "out\nerr\n");
        assert_eq!(sh("true", 10).await.exit_code, 0);
        assert_eq!(sh("echo $TERM $NO_COLOR", 10).await.output, "dumb 1\n");
    }

    #[tokio::test]
    async fn exec_env_and_cwd() {
        let env = vec![("SLOP_SESSION_ID".to_string(), "abc".to_string())];
        let r =
            run_command("echo $SLOP_SESSION_ID; pwd", Path::new("/usr"), &env, Duration::from_secs(5), &tok()).await;
        assert_eq!(r.output, "abc\n/usr\n");
    }

    fn alive(pid: i32) -> bool {
        // SAFETY: signal 0 only checks existence.
        unsafe { libc::kill(pid, 0) == 0 }
    }

    #[tokio::test]
    async fn exec_timeout_kills_group() {
        let t = std::time::Instant::now();
        let r = sh("sleep 60 & echo $!; wait", 1).await;
        assert!(r.timed_out);
        assert!(t.elapsed() < Duration::from_secs(10));
        let pid: i32 = r.output.trim().parse().unwrap();
        tokio::time::sleep(Duration::from_millis(200)).await;
        // killed child is reaped by init/subreaper eventually; a zombie still "exists"
        // `ps` state (Linux and macOS): empty = gone, Z = zombie
        let ps = std::process::Command::new("ps").args(["-o", "stat=", "-p", &pid.to_string()]).output().unwrap();
        let stat = String::from_utf8_lossy(&ps.stdout).trim().to_string();
        assert!(!alive(pid) || stat.starts_with('Z'), "background child survived: {stat}");
    }

    #[tokio::test]
    async fn exec_cancel() {
        let c = tok();
        let c2 = c.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(300)).await;
            c2.cancel();
        });
        let t = std::time::Instant::now();
        let r = run_command("echo started; sleep 60", Path::new("/tmp"), &[], Duration::from_secs(30), &c).await;
        assert!(r.interrupted && !r.timed_out);
        assert!(t.elapsed() < Duration::from_secs(10));
        assert!(r.output.contains("started"));
    }

    #[tokio::test]
    async fn exec_background_child_does_not_hang() {
        let t = std::time::Instant::now();
        let r = sh("(sleep 5 &) ; echo hi", 20).await;
        assert_eq!(r.output, "hi\n");
        assert!(t.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn system_prompt_includes_agents_md() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("AGENTS.md"), "ALWAYS-USE-TABS-MARKER").unwrap();
        let mut cfg = Config {
            model: crate::config::ModelConfig {
                provider: crate::config::Provider::Anthropic,
                model: "m".into(),
                base_url: None,
                api_key_env: None,
                max_tokens: 1,
                claude_bin: "claude".into(),
            },
            max_steps: 1,
            command_timeout_secs: 77,
            output_limit: 4321,
            compact_at_chars: 1,
            cwd: dir.path().to_path_buf(),
            project_dir: dir.path().to_path_buf(),
            bare: false,
            headless: false,
        };
        let s = build_system(&cfg, "SKILLS-SECTION");
        assert!(s.contains("ALWAYS-USE-TABS-MARKER"));
        assert!(s.contains("SKILLS-SECTION"));
        assert!(s.contains("```bash"));
        assert!(s.contains(&dir.path().display().to_string()));
        cfg.cwd = dir.path().join("nope");
        assert!(build_system(&cfg, "").contains("slop"));
        assert!(s.contains("killed after 77 s"));
        assert!(s.contains("Output over 4321 characters"));
        // a headless parent exits with its turn: an injected result would be lost
        assert!(s.contains("[sub-agent result: <label>]"));
        cfg.headless = true;
        assert!(!build_system(&cfg, "").contains("[sub-agent result"));
    }
}
