//! Headless end-to-end tests: real binary, fake model server.
mod common;
use common::{Env, FakeModel};
use std::process::Stdio;

fn run(env: &Env, model: &FakeModel, prompt: &str) -> (String, String, bool) {
    let out = env.command(model).args(["-v", "-p", prompt]).stdin(Stdio::null()).output().unwrap();
    (String::from_utf8_lossy(&out.stdout).into(), String::from_utf8_lossy(&out.stderr).into(), out.status.success())
}

#[test]
fn runs_bash_block_and_returns_final_answer() {
    let env = Env::new();
    let model = FakeModel::start(&["Let me look.\n```bash\necho hello-from-bash && pwd\n```", "All good: saw hello."]);
    let (stdout, stderr, ok) = run(&env, &model, "say hi");
    assert!(ok, "stderr: {stderr}");
    assert_eq!(stdout.trim(), "All good: saw hello.");
    assert_eq!(model.count(), 2);
    let obs = model.last_user(1);
    assert!(obs.contains("hello-from-bash"), "observation: {obs}");
    assert!(obs.contains("<returncode>0</returncode>"), "observation: {obs}");
    assert!(obs.contains(&env.project().display().to_string()));
    assert!(model.last_user(0).contains("say hi"));
}

#[test]
fn nonzero_exit_code_is_reported() {
    let env = Env::new();
    let model = FakeModel::start(&["```bash\nexit 3\n```", "failed as expected"]);
    let (_, stderr, ok) = run(&env, &model, "x");
    assert!(ok, "{stderr}");
    assert!(model.last_user(1).contains("<returncode>3</returncode>"));
}

#[test]
fn system_prompt_lists_skills_and_agents_md() {
    let env = Env::new();
    env.write("project/AGENTS.md", "Always use tabs. MARKER-AGENTS");
    env.write(
        "project/.claude/skills/deploy/SKILL.md",
        "---\nname: deploy\ndescription: Deploy the app MARKER-SKILL\n---\nsteps",
    );
    let model = FakeModel::start(&["ok"]);
    let (_, stderr, ok) = run(&env, &model, "x");
    assert!(ok, "{stderr}");
    let sys = model.system(0);
    assert!(sys.contains("MARKER-AGENTS"), "{sys}");
    assert!(sys.contains("MARKER-SKILL"), "{sys}");
    assert!(sys.contains("deploy/SKILL.md"), "{sys}");
}

#[test]
fn pre_tool_use_hook_blocks_command() {
    let env = Env::new();
    env.write(
        "project/.claude/settings.json",
        r#"{"hooks":{"PreToolUse":[{"matcher":"Bash","hooks":[{"type":"command","command":"grep -q forbidden && { echo 'no forbidden things' >&2; exit 2; } || exit 0"}]}]}}"#,
    );
    let model = FakeModel::start(&["```bash\necho forbidden > marker\n```", "ok, blocked"]);
    let (_, stderr, ok) = run(&env, &model, "x");
    assert!(ok, "{stderr}");
    assert!(!env.project().join("marker").exists(), "command must not run");
    assert!(model.last_user(1).contains("no forbidden things"), "{}", model.last_user(1));
}

#[test]
fn user_prompt_submit_hook_adds_context_and_post_tool_use_runs() {
    let env = Env::new();
    let log = env.root.path().join("post.log");
    env.write(
        "project/.claude/settings.json",
        &format!(
            r#"{{"hooks":{{
                "UserPromptSubmit":[{{"hooks":[{{"type":"command","command":"echo CTX-FROM-HOOK"}}]}}],
                "PostToolUse":[{{"matcher":"Bash","hooks":[{{"type":"command","command":"cat >> {}"}}]}}]
            }}}}"#,
            log.display()
        ),
    );
    let model = FakeModel::start(&["```bash\necho ran\n```", "fin"]);
    let (_, stderr, ok) = run(&env, &model, "x");
    assert!(ok, "{stderr}");
    assert!(model.last_user(0).contains("CTX-FROM-HOOK"));
    let post = std::fs::read_to_string(&log).unwrap();
    let v: serde_json::Value = serde_json::from_str(post.lines().next().unwrap()).unwrap();
    assert_eq!(v["hook_event_name"], "PostToolUse");
    assert_eq!(v["tool_name"], "Bash");
    assert_eq!(v["tool_input"]["command"], "echo ran");
}

#[test]
fn stop_hook_can_force_continuation() {
    let env = Env::new();
    // block the first stop only: the flag file records that it fired
    let flag = env.root.path().join("stopped");
    env.write(
        "project/.claude/settings.json",
        &format!(
            r#"{{"hooks":{{"Stop":[{{"hooks":[{{"type":"command","command":"test -e {f} && exit 0; touch {f}; echo 'run the tests first' >&2; exit 2"}}]}}]}}}}"#,
            f = flag.display()
        ),
    );
    let model = FakeModel::start(&["I'm done", "tests ran, now done"]);
    let (stdout, stderr, ok) = run(&env, &model, "x");
    assert!(ok, "{stderr}");
    assert_eq!(stdout.trim(), "tests ran, now done");
    assert!(model.last_user(1).contains("run the tests first"));
}

#[test]
fn file_written_by_agent_persists_and_transcript_saved() {
    let env = Env::new();
    let model = FakeModel::start(&["```bash\ncat > notes.txt <<'X'\nline one\nX\n```", "wrote it"]);
    let (_, stderr, ok) = run(&env, &model, "write");
    assert!(ok, "{stderr}");
    assert_eq!(std::fs::read_to_string(env.project().join("notes.txt")).unwrap(), "line one\n");
    let sessions = env.root.path().join("data/slop/sessions");
    let n = std::fs::read_dir(sessions).unwrap().count();
    assert_eq!(n, 1);
}

#[test]
fn socket_is_created_and_removed() {
    let env = Env::new();
    let model = FakeModel::start(&["```bash\nls \"$XDG_RUNTIME_DIR/slop\"; echo \"S=$SLOP_SOCKET\"\n```", "ok"]);
    let (_, stderr, ok) = run(&env, &model, "x");
    assert!(ok, "{stderr}");
    let obs = model.last_user(1);
    assert!(obs.contains(".sock"), "{obs}");
    assert!(obs.contains("S=") && obs.contains("/slop/"), "{obs}");
    let left: Vec<_> = std::fs::read_dir(env.runtime().join("slop")).unwrap().flatten().collect();
    assert!(left.is_empty(), "socket not cleaned up: {left:?}");
}

#[test]
fn sh_block_is_an_example_for_the_user_and_is_not_run() {
    let env = Env::new();
    let reply = "Run it yourself:\n```sh\ntouch ran-by-slop\n```\nThen tell me.";
    let model = FakeModel::start(&[reply]);
    let (stdout, stderr, ok) = run(&env, &model, "how do I run it?");
    assert!(ok, "{stderr}");
    assert_eq!(stdout.trim(), reply);
    assert_eq!(model.count(), 1, "the turn ends with the answer");
    assert!(!env.project().join("ran-by-slop").exists());
}

#[test]
fn project_hook_blocks_bare_cargo_test_only() {
    use std::io::Write;
    let hook = concat!(env!("CARGO_MANIFEST_DIR"), "/.claude/hooks/no-bare-cargo-test.py");
    let exit = |command: &str| {
        let mut c = std::process::Command::new("python3")
            .arg(hook)
            .stdin(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let input = serde_json::json!({"tool_name": "Bash", "tool_input": {"command": command}});
        c.stdin.take().unwrap().write_all(input.to_string().as_bytes()).unwrap();
        c.wait().unwrap().code()
    };
    for bad in [
        "cargo test",
        "cargo fmt && cargo test -q foo 2>&1 | tail",
        "ls\nRUST_BACKTRACE=1 cargo +nightly test",
        "timeout 60 cargo nextest run",
        "cat > f <<'EOF'\nx\nEOF\ncargo t",
    ] {
        assert_eq!(exit(bad), Some(2), "{bad}");
    }
    for good in [
        "prova run default --until done",
        "cargo clippy --all-targets && cargo build --tests",
        "grep -rn 'cargo test' docs",
        "git commit -F - <<'EOF'\nDocs\n\ncargo test is blocked\nEOF",
    ] {
        assert_eq!(exit(good), Some(0), "{good}");
    }
}

#[test]
fn nested_agent_answers_through_bash() {
    let env = Env::new();
    let bin = env!("CARGO_BIN_EXE_slop");
    let first = format!("```bash\n{bin} -p 'count the files'\n```");
    let model = FakeModel::start(&[&first, "CHILD-ANSWER-42", "parent saw child"]);
    let (stdout, stderr, ok) = run(&env, &model, "delegate");
    assert!(ok, "{stderr}");
    assert_eq!(stdout.trim(), "parent saw child");
    assert!(model.last_user(1).contains("count the files"));
    assert!(model.last_user(2).contains("CHILD-ANSWER-42"), "{}", model.last_user(2));
}

#[test]
fn verbose_reports_token_usage() {
    let env = Env::new();
    let model = FakeModel::start(&["```bash\ntrue\n```", "ok"]);
    let (_, stderr, ok) = run(&env, &model, "x");
    assert!(ok, "{stderr}");
    let line = stderr.lines().find(|l| l.starts_with("usage: ")).expect(&stderr);
    let u: serde_json::Value = serde_json::from_str(&line["usage: ".len()..]).unwrap();
    assert_eq!(u["calls"], 2);
    // the first reply is cut right after "```bash\ntrue\n```" (16 chars), before the
    // provider's usage chunk: its output is estimated at ~4 chars/token, input unknown
    assert_eq!(u["input"], 60);
    assert_eq!(u["cache_read"], 40);
    assert_eq!(u["output"], 10 + 4);
    assert_eq!(model.requests.lock().unwrap()[0]["stream_options"]["include_usage"], true);
}

#[test]
fn bare_skips_hooks_skills_and_instructions() {
    let env = Env::new();
    env.write("project/AGENTS.md", "MARKER-AGENTS");
    env.write("project/.claude/skills/x/SKILL.md", "---\nname: x\ndescription: MARKER-SKILL\n---\n");
    env.write(
        "project/.claude/settings.json",
        r#"{"hooks":{"UserPromptSubmit":[{"hooks":[{"type":"command","command":"echo MARKER-HOOK"}]}]}}"#,
    );
    let model = FakeModel::start(&["ok"]);
    let out = env.command(&model).args(["--bare", "-p", "x"]).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let (sys, user) = (model.system(0), model.last_user(0));
    for m in ["MARKER-AGENTS", "MARKER-SKILL"] {
        assert!(!sys.contains(m), "{m} in system prompt");
    }
    assert!(!user.contains("MARKER-HOOK"), "hook ran: {user}");
}

#[test]
fn tool_call_xml_gets_format_feedback_not_a_final_answer() {
    let env = Env::new();
    let model = FakeModel::start(&[
        "<function_calls><invoke name=\"Read\"><parameter name=\"path\">x</parameter></invoke>",
        "```bash\necho recovered\n```",
        "finished",
    ]);
    let (stdout, stderr, ok) = run(&env, &model, "x");
    assert!(ok, "{stderr}");
    assert_eq!(stdout.trim(), "finished");
    assert!(model.last_user(1).contains("Only bash runs here"), "{}", model.last_user(1));
    assert!(model.last_user(2).contains("recovered"));
}

#[test]
fn bash_tool_call_xml_runs_without_a_format_error() {
    let env = Env::new();
    let model = FakeModel::start(&[
        "<invoke name=\"bash\">\n<parameter name=\"command\">echo via-xml</parameter>\n</invoke>",
        "ok",
    ]);
    let (stdout, stderr, ok) = run(&env, &model, "x");
    assert!(ok, "{stderr}");
    assert_eq!(stdout.trim(), "ok");
    assert!(model.last_user(1).contains("via-xml"), "{}", model.last_user(1));
}

#[test]
fn reply_is_cut_after_the_first_command() {
    let env = Env::new();
    let model = FakeModel::start(&[
        "```bash\necho first\n```\n<returncode>0</returncode> imagined\n```bash\ntouch should-not-run\n```",
        "done",
    ]);
    let (_, stderr, ok) = run(&env, &model, "x");
    assert!(ok, "{stderr}");
    assert!(!env.project().join("should-not-run").exists());
    let r = model.requests.lock().unwrap();
    let assistant = r[1]["messages"].as_array().unwrap().iter().rev().find(|m| m["role"] == "assistant").unwrap();
    assert_eq!(assistant["content"], "```bash\necho first\n```\n", "transcript keeps only the reply up to the command");
}

#[test]
fn post_tool_use_continue_false_ends_the_turn_and_hooks_get_session_id() {
    let env = Env::new();
    let ids = env.root.path().join("ids");
    env.write(
        "project/.claude/settings.json",
        &format!(
            r#"{{"hooks":{{"PostToolUse":[{{"hooks":[{{"type":"command","command":"echo $SLOP_SESSION_ID >> {}; echo '{{\"continue\":false,\"stopReason\":\"halt\"}}'"}}]}}]}}}}"#,
            ids.display()
        ),
    );
    let model = FakeModel::start(&["```bash\necho a > ran\n```", "must not be asked"]);
    let (stdout, stderr, ok) = run(&env, &model, "x");
    assert!(ok, "{stderr}");
    assert!(env.project().join("ran").exists(), "the command itself runs");
    assert_eq!(model.count(), 1, "no model call after continue:false");
    assert_eq!(stdout.trim(), "halt");
    assert!(!std::fs::read_to_string(&ids).unwrap().trim().is_empty(), "SLOP_SESSION_ID set");
}

#[test]
fn stop_hook_continue_false_wins_over_block() {
    let env = Env::new();
    env.write(
        "project/.claude/settings.json",
        r#"{"hooks":{"Stop":[{"hooks":[{"type":"command","command":"echo '{\"decision\":\"block\",\"reason\":\"more\",\"continue\":false}'"}]}]}}"#,
    );
    let model = FakeModel::start(&["done", "must not be asked"]);
    let (stdout, stderr, ok) = run(&env, &model, "x");
    assert!(ok, "{stderr}");
    assert_eq!((stdout.trim(), model.count()), ("done", 1));
}

#[test]
fn pre_tool_use_ask_does_not_run_and_context_reaches_the_model() {
    let env = Env::new();
    env.write(
        "project/.claude/settings.json",
        r#"{"hooks":{"PreToolUse":[{"hooks":[{"type":"command","command":"grep -q marker && echo '{\"hookSpecificOutput\":{\"permissionDecision\":\"ask\"}}' || echo '{\"hookSpecificOutput\":{\"additionalContext\":\"PRE-CTX\"}}'"}]}]}}"#,
    );
    let model = FakeModel::start(&["```bash\ntouch marker\n```", "```bash\necho hi\n```", "fin"]);
    let (_, stderr, ok) = run(&env, &model, "x");
    assert!(ok, "{stderr}");
    assert!(!env.project().join("marker").exists(), "ask must not run the command");
    assert!(model.last_user(1).contains("not run"), "{}", model.last_user(1));
    assert!(model.last_user(2).contains("PRE-CTX"), "{}", model.last_user(2));
}

fn exit_of(c: &mut std::process::Command) -> (i32, String, String) {
    let out = c.stdin(Stdio::null()).output().unwrap();
    let s = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    (out.status.code().unwrap(), s(&out.stdout), s(&out.stderr))
}

#[test]
fn usage_errors_exit_2_and_name_the_slop_command() {
    let env = Env::new();
    let model = FakeModel::start(&[]);
    for (args, hint) in [
        (&["fix", "the", "tests"][..], "slop -p \"<task>\""),
        (&["list"][..], "slop ctl list"),
        (&["resume"][..], "slop --continue"),
        (&["-p"][..], "-p needs a value"),
        (&["--resume", "../x"][..], "is not a session id"),
        (&["--provider", "nope", "-p", "x"][..], "unknown provider"),
        (&["ctl"][..], "usage: slop ctl list"),
        (&["ctl", "abc", "frob"][..], "unknown op `frob`"),
    ] {
        let (code, out, err) = exit_of(env.command(&model).args(args));
        assert_eq!(code, 2, "{args:?}: {err}");
        assert!(err.contains(hint), "{args:?}: {err}");
        assert!(out.is_empty(), "{args:?}: {out}");
    }
    assert_eq!(model.count(), 0);
}

#[test]
fn failed_task_exits_1_and_ends_with_the_resume_command() {
    let env = Env::new();
    let model = FakeModel::start(&[]);
    let (code, out, err) = exit_of(env.command(&model).env("SLOP_BASE_URL", "http://127.0.0.1:9").args(["-p", "hi"]));
    assert_eq!(code, 1, "{err}");
    assert!(out.is_empty(), "{out}");
    let last = err.lines().last().unwrap_or_default();
    assert!(last.starts_with("next: slop --resume ") && last.ends_with("-p \"<what to do now>\""), "{err}");
    let id = last.split_whitespace().nth(3).unwrap();
    assert!(env.root.path().join(format!("data/slop/sessions/{id}.jsonl")).exists(), "{err}");
}

#[test]
fn ctl_on_a_missing_session_points_to_ctl_list() {
    let env = Env::new();
    let model = FakeModel::start(&[]);
    let (code, _, err) = exit_of(env.command(&model).args(["ctl", "nope", "status"]));
    assert_eq!(code, 1, "{err}");
    assert!(err.contains("no live session `nope`") && err.trim_end().ends_with("next: slop ctl list"), "{err}");
    let (code, out, err) = exit_of(env.command(&model).args(["ctl", "list"]));
    assert_eq!((code, out.as_str(), err.trim()), (0, "", "no live sessions"));
}
