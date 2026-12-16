//! Claude Code compatible hooks (ADR 0005).
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::AsyncWriteExt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookEvent {
    SessionStart,
    UserPromptSubmit,
    PreToolUse,
    PostToolUse,
    Stop,
    SessionEnd,
    PreCompact,
}

impl HookEvent {
    pub fn name(self) -> &'static str {
        match self {
            HookEvent::SessionStart => "SessionStart",
            HookEvent::UserPromptSubmit => "UserPromptSubmit",
            HookEvent::PreToolUse => "PreToolUse",
            HookEvent::PostToolUse => "PostToolUse",
            HookEvent::Stop => "Stop",
            HookEvent::SessionEnd => "SessionEnd",
            HookEvent::PreCompact => "PreCompact",
        }
    }
}

#[derive(Debug, Clone)]
pub struct HookCtx {
    pub session_id: String,
    pub transcript_path: PathBuf,
    pub cwd: PathBuf,
    pub project_dir: PathBuf,
}

/// Merged result of every matching hook for one event.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct HookOutcome {
    /// Blocking reason (exit 2, decision:block, permissionDecision:deny).
    pub block: Option<String>,
    /// Context to add for the model (SessionStart/UserPromptSubmit stdout,
    /// additionalContext, PostToolUse additionalContext).
    pub additional_context: Vec<String>,
    /// `continue: false` -> stop the turn with this reason.
    pub stop: Option<String>,
    /// PreToolUse `updatedInput.command`.
    pub updated_command: Option<String>,
    /// Messages for the user only (non-blocking errors, systemMessage).
    pub user_messages: Vec<String>,
}

const DEFAULT_TIMEOUT_SECS: u64 = 60;

#[derive(Debug, Clone)]
struct Entry {
    matcher: Option<String>,
    commands: Vec<(String, u64)>,
}

impl Entry {
    fn matches(&self, target: Option<&str>) -> bool {
        let (Some(m), Some(t)) = (self.matcher.as_deref(), target) else { return true };
        if m.is_empty() || m == "*" {
            return true;
        }
        match regex::Regex::new(&format!("^(?:{m})$")) {
            Ok(re) => re.is_match(t),
            Err(_) => m == t,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Hooks {
    by_event: HashMap<String, Vec<Entry>>,
}

/// Raw result of one hook command.
struct Ran {
    command: String,
    code: Option<i32>,
    stdout: String,
    stderr: String,
    err: Option<String>,
}

impl Hooks {
    /// Load from ~/.claude/settings.json, ~/.config/slop/settings.json,
    /// <project>/.claude/settings.json, <project>/.claude/settings.local.json.
    pub fn load(project_dir: &Path) -> Hooks {
        Self::load_from(&[
            crate::config::home().join(".claude/settings.json"),
            crate::config::config_home().join("slop/settings.json"),
            project_dir.join(".claude/settings.json"),
            project_dir.join(".claude/settings.local.json"),
        ])
    }

    /// Merge the `hooks` of each settings file (missing/invalid files skipped).
    pub fn load_from(paths: &[PathBuf]) -> Hooks {
        let mut h = Hooks::default();
        for p in paths {
            let Ok(text) = std::fs::read_to_string(p) else { continue };
            let Ok(v) = serde_json::from_str::<Value>(&text) else { continue };
            let Some(events) = v.get("hooks").and_then(Value::as_object) else { continue };
            for (name, entries) in events {
                for e in entries.as_array().into_iter().flatten() {
                    let commands: Vec<(String, u64)> = e
                        .get("hooks")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter(|c| c.get("type").and_then(Value::as_str) == Some("command"))
                        .filter_map(|c| {
                            let cmd = c.get("command")?.as_str()?.to_string();
                            let t = c.get("timeout").and_then(Value::as_u64).unwrap_or(DEFAULT_TIMEOUT_SECS);
                            Some((cmd, t))
                        })
                        .collect();
                    if commands.is_empty() {
                        continue;
                    }
                    let matcher = e.get("matcher").and_then(Value::as_str).map(str::to_string);
                    h.by_event.entry(name.clone()).or_default().push(Entry { matcher, commands });
                }
            }
        }
        h
    }

    /// Run every hook matching `event` (and `matcher_target`, e.g. tool name
    /// "Bash", SessionStart source, PreCompact trigger). `extra` holds the
    /// event-specific input fields merged into the common stdin JSON.
    pub async fn run(
        &self,
        event: HookEvent,
        matcher_target: Option<&str>,
        extra: Value,
        ctx: &HookCtx,
    ) -> HookOutcome {
        let mut cmds: Vec<(&str, u64)> = Vec::new();
        for e in self.by_event.get(event.name()).into_iter().flatten().filter(|e| e.matches(matcher_target)) {
            for (c, t) in &e.commands {
                if !cmds.iter().any(|(x, _)| x == c) {
                    cmds.push((c, *t));
                }
            }
        }
        let mut input = json!({
            "session_id": ctx.session_id,
            "transcript_path": ctx.transcript_path,
            "cwd": ctx.cwd,
            "hook_event_name": event.name(),
        });
        if let (Some(i), Some(x)) = (input.as_object_mut(), extra.as_object()) {
            i.extend(x.clone());
        }
        let input = input.to_string();
        let results = futures_util::future::join_all(cmds.iter().map(|(c, t)| run_one(c, *t, &input, ctx))).await;

        let mut out = HookOutcome::default();
        let mut blocks: Vec<String> = Vec::new();
        for r in results {
            fold(event, r, &mut out, &mut blocks);
        }
        if !blocks.is_empty() {
            out.block = Some(blocks.join("\n"));
        }
        out
    }
}

async fn run_one(command: &str, timeout_secs: u64, input: &str, ctx: &HookCtx) -> Ran {
    let mut r =
        Ran { command: command.to_string(), code: None, stdout: String::new(), stderr: String::new(), err: None };
    let child = tokio::process::Command::new("bash")
        .arg("-c")
        .arg(command)
        .current_dir(&ctx.cwd)
        .env("CLAUDE_PROJECT_DIR", &ctx.project_dir)
        .env("SLOP_SESSION_ID", &ctx.session_id)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .kill_on_drop(true)
        .spawn();
    let mut child = match child {
        Ok(c) => c,
        Err(e) => {
            r.err = Some(format!("failed to spawn: {e}"));
            return r;
        }
    };
    if let Some(mut stdin) = child.stdin.take() {
        let data = input.to_string();
        // Hooks may exit without reading stdin; a broken pipe is fine.
        tokio::spawn(async move {
            let _ = stdin.write_all(data.as_bytes()).await;
        });
    }
    let pid = child.id();
    match tokio::time::timeout(Duration::from_secs(timeout_secs), child.wait_with_output()).await {
        Ok(Ok(o)) => {
            r.code = o.status.code();
            r.stdout = String::from_utf8_lossy(&o.stdout).into_owned();
            r.stderr = String::from_utf8_lossy(&o.stderr).into_owned();
        }
        Ok(Err(e)) => r.err = Some(format!("failed: {e}")),
        Err(_) => {
            // kill the hook's whole process group, not only bash
            if let Some(pid) = pid {
                unsafe { libc::kill(-(pid as i32), libc::SIGKILL) };
            }
            r.err = Some(format!("timed out after {timeout_secs}s"))
        }
    }
    r
}

fn short(s: &str) -> String {
    let s = s.trim();
    match s.char_indices().nth(300) {
        Some((i, _)) => format!("{}...", &s[..i]),
        None => s.to_string(),
    }
}

fn fold(event: HookEvent, r: Ran, out: &mut HookOutcome, blocks: &mut Vec<String>) {
    if let Some(e) = r.err {
        out.user_messages.push(format!("{}: {e}", short(&r.command)));
        return;
    }
    match r.code {
        Some(0) => {}
        Some(2) => {
            let msg = r.stderr.trim();
            blocks.push(if msg.is_empty() {
                format!("blocked by hook: {}", short(&r.command))
            } else {
                msg.to_string()
            });
            return;
        }
        _ => {
            out.user_messages.push(format!("{}: {}", short(&r.command), short(&r.stderr)));
            return;
        }
    }
    let stdout = r.stdout.trim();
    let json = stdout.starts_with('{').then(|| serde_json::from_str::<Value>(stdout).ok()).flatten();
    let Some(v) = json else {
        if !stdout.is_empty() && matches!(event, HookEvent::SessionStart | HookEvent::UserPromptSubmit) {
            out.additional_context.push(stdout.to_string());
        }
        return;
    };
    let s = |k: &str| v.get(k).and_then(Value::as_str);
    if s("decision") == Some("block") {
        blocks.push(s("reason").unwrap_or("blocked by hook").to_string());
    }
    if v.get("continue").and_then(Value::as_bool) == Some(false) {
        out.stop = Some(s("stopReason").unwrap_or("stopped by hook").to_string());
    }
    if let Some(m) = s("systemMessage") {
        out.user_messages.push(m.to_string());
    }
    if let Some(h) = v.get("hookSpecificOutput") {
        let hs = |k: &str| h.get(k).and_then(Value::as_str);
        if let Some(c) = hs("additionalContext").filter(|c| !c.is_empty()) {
            out.additional_context.push(c.to_string());
        }
        match hs("permissionDecision") {
            Some("deny") => blocks.push(hs("permissionDecisionReason").unwrap_or("denied by hook").to_string()),
            // slop has no permission prompts: a command that needs a person's yes is not run.
            Some("ask") => blocks.push(format!(
                "a hook asked for the user's confirmation, and slop has no permission prompt, so the command was not run{}",
                hs("permissionDecisionReason").map(|r| format!(": {r}")).unwrap_or_default()
            )),
            _ => {}
        }
        if let Some(c) = h.get("updatedInput").and_then(|u| u.get("command")).and_then(Value::as_str) {
            out.updated_command = Some(c.to_string());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn ctx(d: &TempDir) -> HookCtx {
        HookCtx {
            session_id: "sid".into(),
            transcript_path: d.path().join("t.jsonl"),
            cwd: d.path().to_path_buf(),
            project_dir: d.path().to_path_buf(),
        }
    }

    fn hooks(d: &TempDir, event: &str, matcher: Option<&str>, cmd: &str, timeout: Option<u64>) -> Hooks {
        let mut e = json!({"hooks": [{"type": "command", "command": cmd}]});
        if let Some(m) = matcher {
            e["matcher"] = json!(m);
        }
        if let Some(t) = timeout {
            e["hooks"][0]["timeout"] = json!(t);
        }
        let p = d.path().join("s.json");
        std::fs::write(&p, json!({"hooks": {event: [e]}}).to_string()).unwrap();
        Hooks::load_from(&[p])
    }

    async fn run(h: &Hooks, ev: HookEvent, target: Option<&str>, d: &TempDir) -> HookOutcome {
        h.run(ev, target, json!({"tool_name": "Bash"}), &ctx(d)).await
    }

    #[tokio::test]
    async fn merges_files_and_skips_bad() {
        let d = TempDir::new().unwrap();
        let w = |n: &str, s: &str| {
            let p = d.path().join(n);
            std::fs::write(&p, s).unwrap();
            p
        };
        let a = w(
            "a.json",
            r#"{"hooks":{"Stop":[{"hooks":[{"type":"command","command":"echo '{\"systemMessage\":\"a\"}'"}]}]}}"#,
        );
        let bad = w("b.json", "{nope");
        let c = w(
            "c.json",
            r#"{"hooks":{"Stop":[{"hooks":[{"type":"command","command":"echo '{\"systemMessage\":\"c\"}'"},{"type":"prompt","command":"x"}]}]}}"#,
        );
        let h = Hooks::load_from(&[a, bad, d.path().join("missing.json"), c]);
        assert!(!h.by_event.is_empty());
        let mut m = run(&h, HookEvent::Stop, None, &d).await.user_messages;
        m.sort();
        assert_eq!(m, vec!["a", "c"]);
        assert!(Hooks::load_from(&[]).by_event.is_empty());
    }

    #[test]
    fn matcher() {
        let e = |m: Option<&str>| Entry { matcher: m.map(Into::into), commands: vec![] };
        assert!(e(None).matches(Some("Bash")));
        assert!(e(Some("")).matches(Some("Bash")));
        assert!(e(Some("*")).matches(Some("Bash")));
        assert!(e(Some("Bash|Edit")).matches(Some("Edit")));
        assert!(!e(Some("Bash")).matches(Some("BashX")));
        assert!(e(Some("Bash")).matches(None));
        assert!(e(Some("a(b")).matches(Some("a(b")));
        assert!(!e(Some("a(b")).matches(Some("a")));
    }

    #[tokio::test]
    async fn matcher_filters_run() {
        let d = TempDir::new().unwrap();
        let h = hooks(&d, "PreToolUse", Some("Edit"), "echo no >&2; exit 2", None);
        assert_eq!(run(&h, HookEvent::PreToolUse, Some("Bash"), &d).await, HookOutcome::default());
        assert_eq!(run(&h, HookEvent::PreToolUse, Some("Edit"), &d).await.block.as_deref(), Some("no"));
        assert_eq!(run(&h, HookEvent::Stop, None, &d).await, HookOutcome::default());
    }

    #[tokio::test]
    async fn exit2_blocks_with_stderr() {
        let d = TempDir::new().unwrap();
        let h = hooks(&d, "PreToolUse", None, "echo 'nope, bad' >&2; exit 2", None);
        let o = run(&h, HookEvent::PreToolUse, Some("Bash"), &d).await;
        assert_eq!(o.block.as_deref(), Some("nope, bad"));
    }

    #[tokio::test]
    async fn stdin_env_and_cwd() {
        let d = TempDir::new().unwrap();
        let h = hooks(&d, "UserPromptSubmit", None, "cat; echo; echo $CLAUDE_PROJECT_DIR; pwd", None);
        let o = run(&h, HookEvent::UserPromptSubmit, None, &d).await;
        let c = &o.additional_context[0];
        assert!(c.contains(r#""hook_event_name":"UserPromptSubmit""#), "{c}");
        assert!(c.contains(r#""session_id":"sid""#) && c.contains(r#""tool_name":"Bash""#), "{c}");
        // pwd prints the physical path: on macOS the temp dir /var/... is /private/var/...
        let (dir, real) = (d.path().to_str().unwrap(), d.path().canonicalize().unwrap());
        let real = real.to_str().unwrap();
        assert_eq!(c.lines().filter(|l| *l == dir || *l == real).count(), 2, "{c}");
    }

    #[tokio::test]
    async fn json_decisions() {
        let d = TempDir::new().unwrap();
        let go = |ev: &str, js: &str| hooks(&d, ev, None, &format!("echo '{js}'"), None);
        let h = go("PreToolUse", r#"{"decision":"block","reason":"r1"}"#);
        assert_eq!(run(&h, HookEvent::PreToolUse, None, &d).await.block.as_deref(), Some("r1"));

        let h =
            go("PreToolUse", r#"{"hookSpecificOutput":{"permissionDecision":"deny","permissionDecisionReason":"r2"}}"#);
        assert_eq!(run(&h, HookEvent::PreToolUse, None, &d).await.block.as_deref(), Some("r2"));

        let h =
            go("PreToolUse", r#"{"hookSpecificOutput":{"permissionDecision":"ask","permissionDecisionReason":"rm"}}"#);
        let o = run(&h, HookEvent::PreToolUse, None, &d).await;
        assert!(o.block.as_deref().is_some_and(|b| b.contains("not run") && b.ends_with(": rm")), "{o:?}");

        let h = go("PostToolUse", r#"{"hookSpecificOutput":{"additionalContext":"ctx"}}"#);
        assert_eq!(run(&h, HookEvent::PostToolUse, None, &d).await.additional_context, vec!["ctx"]);

        let h = go("PreToolUse", r#"{"hookSpecificOutput":{"updatedInput":{"command":"ls -l"}}}"#);
        assert_eq!(run(&h, HookEvent::PreToolUse, None, &d).await.updated_command.as_deref(), Some("ls -l"));

        let h = go("Stop", r#"{"continue":false,"stopReason":"enough","systemMessage":"hi"}"#);
        let o = run(&h, HookEvent::Stop, None, &d).await;
        assert_eq!((o.stop.as_deref(), o.user_messages), (Some("enough"), vec!["hi".to_string()]));

        let h = go("Stop", r#"{"continue":false}"#);
        assert_eq!(run(&h, HookEvent::Stop, None, &d).await.stop.as_deref(), Some("stopped by hook"));
    }

    #[tokio::test]
    async fn plain_stdout_only_for_context_events() {
        let d = TempDir::new().unwrap();
        let h = hooks(&d, "UserPromptSubmit", None, "echo '  hello  '", None);
        assert_eq!(run(&h, HookEvent::UserPromptSubmit, None, &d).await.additional_context, vec!["hello"]);
        let h = hooks(&d, "PostToolUse", None, "echo hello", None);
        assert_eq!(run(&h, HookEvent::PostToolUse, None, &d).await, HookOutcome::default());
    }

    #[tokio::test]
    async fn other_exit_code_is_user_message() {
        let d = TempDir::new().unwrap();
        let h = hooks(&d, "Stop", None, "echo oops >&2; exit 1", None);
        let o = run(&h, HookEvent::Stop, None, &d).await;
        assert!(o.block.is_none());
        assert_eq!(o.user_messages, vec!["echo oops >&2; exit 1: oops"]);
    }

    #[tokio::test]
    async fn timeout_kills() {
        let d = TempDir::new().unwrap();
        let h = hooks(&d, "Stop", None, "sleep 10", Some(1));
        let t = std::time::Instant::now();
        let o = run(&h, HookEvent::Stop, None, &d).await;
        assert!(t.elapsed() < Duration::from_secs(5));
        assert!(o.user_messages[0].contains("timed out after 1s"), "{:?}", o.user_messages);
    }

    #[tokio::test]
    async fn dedupes_and_joins_blocks() {
        let d = TempDir::new().unwrap();
        let hook = |c: &str| json!({"hooks": [{"type": "command", "command": c}]});
        let p = d.path().join("s.json");
        std::fs::write(
            &p,
            json!({"hooks": {"PreToolUse": [hook("echo x >> n; echo A >&2; exit 2"), hook("echo x >> n; echo A >&2; exit 2"), hook("echo B >&2; exit 2")]}}).to_string(),
        )
        .unwrap();
        let h = Hooks::load_from(&[p]);
        let o = run(&h, HookEvent::PreToolUse, None, &d).await;
        assert_eq!(o.block.as_deref(), Some("A\nB"));
        assert_eq!(std::fs::read_to_string(d.path().join("n")).unwrap().lines().count(), 1);
    }
}
