mod agent;
mod config;
mod edit;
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
  slop edit FILE              apply SEARCH/REPLACE blocks from stdin to FILE
  slop ctl list               list live sessions
  slop ctl <id|socket> status|interrupt|subscribe|inject <text>

options:
  --provider <anthropic|openai|claude-cli>
  --model <name>
  --base-url <url>            Anthropic- or OpenAI-compatible endpoint/proxy
  --continue                  resume the most recent session
  --resume <id>               resume a session by id
  --bare                      no hooks, skills or AGENTS.md/CLAUDE.md
  -v, --verbose               headless: commands, output and token usage on stderr
  -h, --help | -V, --version
";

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
        let mut val = |name: &str| it.next().cloned().with_context(|| format!("{name} needs a value"));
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
            other => bail!("unknown argument `{other}` (see --help)"),
        }
    }
    Ok(a)
}

fn sessions_dir() -> PathBuf {
    config::data_home().join("slop/sessions")
}

fn resume_path(a: &Args) -> Result<Option<PathBuf>> {
    if let Some(id) = &a.resume {
        let p = sessions_dir().join(format!("{id}.jsonl"));
        if !p.exists() {
            bail!("no session {id}");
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
    if let Err(e) = run().await {
        eprintln!("slop: {e:#}");
        std::process::exit(1);
    }
}

async fn run() -> Result<()> {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    if argv.first().is_some_and(|a| a == "ctl") {
        return socket::ctl(&argv[1..]).await;
    }
    if argv.first().is_some_and(|a| a == "edit") {
        return edit::run(&argv[1..]);
    }
    let mut a = parse(&argv)?;
    let mut cfg = config::Config::load(std::env::current_dir()?)?;
    if let Some(p) = &a.provider {
        cfg.model.provider = p.parse()?;
        if std::env::var("SLOP_MODEL").is_err() {
            cfg.model.model = config::default_model(cfg.model.provider).into();
        }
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

    let id = agent::new_session_id();
    let resume = resume_path(&a)?;
    let handle = agent::spawn(cfg.clone(), agent::SessionOpts { id: id.clone(), resume });
    let sock = socket::serve(handle.clone()).await?;
    handle.state.lock().unwrap().socket = sock.display().to_string();
    socket::register_with_parent(&id, &sock.display().to_string()).await;

    let result = match a.prompt {
        Some(p) => headless(handle, p, a.verbose).await,
        None => tui::run(handle, cfg).await,
    };
    // The socket task may not get to run its cleanup before the process exits.
    let _ = std::fs::remove_file(&sock);
    result
}

/// Run one task. Final answer on stdout; progress on stderr with -v.
/// Exit code 1 if the turn ended in an error.
async fn headless(handle: agent::SessionHandle, prompt: String, verbose: bool) -> Result<()> {
    let mut rx = handle.subscribe();
    handle.send(Command::User(prompt));
    let mut err = std::io::stderr();
    let mut failed = None;
    let mut usage = types::Usage::default();
    loop {
        let ev = match rx.recv().await {
            Ok(ev) => ev,
            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
            Err(_) => bail!("session ended unexpectedly"),
        };
        match ev {
            Event::CommandStart { command } if verbose => writeln!(err, "$ {command}")?,
            Event::CommandDone { output, exit_code, .. } if verbose => {
                writeln!(err, "{output}\n[exit {exit_code}]")?
            }
            Event::Hook { hook_event, text, .. } if verbose => writeln!(err, "[{hook_event}] {text}")?,
            Event::Info { text } if verbose => writeln!(err, "{text}")?,
            Event::Error { text } => {
                writeln!(err, "error: {text}")?;
                failed = Some(text);
            }
            Event::Usage { total, .. } => usage = total,
            Event::TurnDone { final_text } => {
                println!("{final_text}");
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
    if let Some(e) = failed {
        bail!("{e}");
    }
    Ok(())
}
