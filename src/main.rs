mod agent;
mod config;
mod hooks;
mod model;
mod skills;
mod socket;
mod tags;
mod tui;
mod types;

use anyhow::{Context, Result, bail};
use std::io::{IsTerminal, Read, Write};
use std::path::PathBuf;
use types::{Command, Event};

const HELP: &str = "slop - minimal bash-only coding agent

usage:
  slop [options]              interactive TUI
  slop [options] -p <prompt>  headless: run one task, print the final answer
  echo task | slop [options]  headless, prompt from stdin
  slop ctl list               list live sessions
  slop ctl <id|socket> status | interrupt | subscribe | inject <text> | clear |
                       compact | model <name> | raw <json>

options:
  --provider <anthropic|openai|claude-cli>
  --model <name>
  --base-url <url>            Anthropic- or OpenAI-compatible endpoint/proxy
  --continue                  resume the most recent session
  --resume <id>               resume a session by id
  --bare                      no hooks, skills or AGENTS.md/CLAUDE.md
  -v, --verbose               headless: commands, output and token usage on stderr
  -h, --help | -V, --version

examples:
  slop -p \"fix the failing test\"
  slop -p \"review this diff: $(git diff)\"   # with -p, stdin is not read
  echo \"summarise src/\" | slop            # without -p, stdin is the task
  slop --continue -p \"now add a test\"
  slop ctl list

environment:
  ANTHROPIC_API_KEY, OPENAI_API_KEY   pick the provider when --provider is not given
  SLOP_PROVIDER, SLOP_MODEL, SLOP_BASE_URL
  NO_COLOR                            no colors in the TUI

exit codes:
  0  done (headless: the final answer is on stdout)
  1  the task or the request failed (model error, step limit, no such session)
  2  usage: unknown or missing arguments
";

/// Wrong or missing arguments. `main` exits 2 for it, so a caller can tell a usage
/// mistake from a task that failed (1).
#[derive(Debug)]
pub struct Usage(pub String);

impl std::fmt::Display for Usage {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Usage {}

/// The error for an argument slop does not take, naming the slop way to do what a
/// guessed command (from other tools) asks for.
fn unknown_argument(a: &str) -> Usage {
    let hint = match a {
        "list" | "ls" | "ps" | "sessions" => "live sessions are listed by `slop ctl list`",
        "resume" | "continue" => "resume with `slop --continue` (latest session) or `slop --resume <id>`",
        "help" => "help is `slop --help`",
        "version" => "the version is `slop --version`",
        s if s.starts_with('-') => "see `slop --help`",
        _ => "a task is given with -p: `slop -p \"<task>\"`, or on stdin",
    };
    Usage(format!("unknown argument `{a}`: {hint}"))
}

#[derive(Default)]
struct Args {
    prompt: Option<String>,
    provider: Option<String>,
    model: Option<String>,
    base_url: Option<String>,
    resume: Option<String>,
    cont: bool,
    verbose: bool,
    bare: bool,
}

fn parse(argv: &[String]) -> Result<Args> {
    let mut a = Args::default();
    let mut it = argv.iter();
    while let Some(x) = it.next() {
        let mut val = |name: &str| it.next().cloned().ok_or_else(|| Usage(format!("{name} needs a value")));
        match x.as_str() {
            "-p" | "--print" => a.prompt = Some(val(x)?),
            "--provider" => a.provider = Some(val(x)?),
            "--model" => a.model = Some(val(x)?),
            "--base-url" => a.base_url = Some(val(x)?),
            "--resume" => a.resume = Some(val(x)?),
            "--continue" | "-c" => a.cont = true,
            "-v" | "--verbose" => a.verbose = true,
            "--bare" => a.bare = true,
            "-h" | "--help" => {
                print!("{HELP}");
                std::process::exit(0)
            }
            "-V" | "--version" => {
                println!("slop {}", env!("CARGO_PKG_VERSION"));
                std::process::exit(0)
            }
            other => return Err(unknown_argument(other).into()),
        }
    }
    Ok(a)
}

fn sessions_dir() -> PathBuf {
    config::data_home().join("slop/sessions")
}

fn resume_path(a: &Args) -> Result<Option<PathBuf>> {
    if let Some(id) = &a.resume {
        // an id, not a path: `--resume ../x` must not reach outside the sessions dir
        if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
            return Err(Usage(format!("`{id}` is not a session id")).into());
        }
        let p = sessions_dir().join(format!("{id}.jsonl"));
        if !p.exists() {
            bail!("no session {id} in {}", sessions_dir().display());
        }
        return Ok(Some(p));
    }
    if !a.cont {
        return Ok(None);
    }
    let latest = std::fs::read_dir(sessions_dir())
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "jsonl"))
        .max_by_key(|e| e.metadata().and_then(|m| m.modified()).ok());
    Ok(Some(latest.context("no previous session")?.path()))
}

#[tokio::main]
async fn main() {
    match run().await {
        Ok(true) => {}
        Ok(false) => std::process::exit(1),
        Err(e) => {
            eprintln!("slop: {e:#}");
            std::process::exit(if e.downcast_ref::<Usage>().is_some() { 2 } else { 1 });
        }
    }
}

/// Ok(false): the headless task failed and said so on stderr.
async fn run() -> Result<bool> {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    if argv.first().is_some_and(|a| a == "ctl") {
        return socket::ctl(&argv[1..]).await.map(|()| true);
    }
    let mut a = parse(&argv)?;
    let mut cfg = config::Config::load(std::env::current_dir()?)?;
    if let Some(p) = &a.provider {
        cfg.set_provider(p.parse().map_err(|e: anyhow::Error| Usage(e.to_string()))?);
    }
    cfg.bare = a.bare;
    if let Some(m) = &a.model {
        cfg.model.model = m.clone();
    }
    if let Some(u) = &a.base_url {
        cfg.model.base_url = Some(u.clone());
    }
    if a.prompt.is_none() && !std::io::stdin().is_terminal() {
        let mut s = String::new();
        std::io::stdin().read_to_string(&mut s)?;
        if !s.trim().is_empty() {
            a.prompt = Some(s);
        }
    }

    cfg.headless = a.prompt.is_some();

    let id = agent::new_session_id();
    let resume = resume_path(&a)?;
    let handle = agent::spawn(cfg.clone(), agent::SessionOpts { id: id.clone(), resume });
    let sock = socket::serve(handle.clone()).await?;
    handle.state.lock().unwrap().socket = sock.display().to_string();
    let task = a.prompt.as_deref().unwrap_or_default();
    let parent = socket::register_with_parent(&id, &sock.display().to_string(), task).await;

    let result = match a.prompt {
        Some(p) => headless(handle, p, a.verbose).await,
        None => tui::run(handle, cfg).await.map(|()| true),
    };
    if let Some(p) = parent {
        p.done(matches!(result, Ok(true))).await;
    }
    // The socket task may not get to run its cleanup before the process exits.
    let _ = std::fs::remove_file(&sock);
    result
}

/// Run one task. Final answer on stdout; progress on stderr with -v.
/// Ok(false) if the turn ended in an error: the error is on stderr, and last the
/// `next:` command that resumes the kept transcript.
async fn headless(handle: agent::SessionHandle, prompt: String, verbose: bool) -> Result<bool> {
    let mut rx = handle.subscribe();
    handle.send(Command::User(prompt));
    let mut err = std::io::stderr();
    let mut failed = false;
    let mut usage = types::Usage::default();
    loop {
        let ev = match rx.recv().await {
            Ok(ev) => ev,
            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
            Err(_) => bail!("session ended unexpectedly"),
        };
        match ev {
            Event::CommandStart { command } if verbose => writeln!(err, "$ {command}")?,
            Event::CommandDone { output, exit_code, .. } if verbose => writeln!(err, "{output}\n[exit {exit_code}]")?,
            Event::Hook { hook_event, text, .. } if verbose => writeln!(err, "[{hook_event}] {text}")?,
            Event::Info { text } if verbose => writeln!(err, "{text}")?,
            Event::Error { text } => {
                writeln!(err, "error: {text}")?;
                failed = true;
            }
            Event::Usage { total, .. } => usage = total,
            Event::TurnDone { final_text } => {
                // a failed turn has no answer: stdout stays empty
                if !failed {
                    println!("{final_text}");
                }
                break;
            }
            _ => {}
        }
    }
    if verbose {
        writeln!(err, "usage: {}", serde_json::to_string(&usage)?)?;
    }
    handle.send(Command::Shutdown);
    // give the session a moment to run SessionEnd hooks and clean up
    let mut rx2 = rx;
    let _ = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while let Ok(ev) = rx2.recv().await {
            if ev == Event::SessionEnded {
                break;
            }
        }
    })
    .await;
    if failed {
        writeln!(err, "next: slop --resume {} -p \"<what to do now>\"", handle.id)?;
    }
    Ok(!failed)
}
