//! TUI tests: the real binary in a pseudo-terminal, screen parsed by vt100.
mod common;
use common::{Env, FakeModel};
use portable_pty::{CommandBuilder, PtySize, native_pty_system};
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const ROWS: u16 = 40;
const COLS: u16 = 120;

struct Tui {
    parser: Arc<Mutex<vt100::Parser>>,
    raw: Arc<Mutex<Vec<u8>>>,
    writer: Box<dyn Write + Send>,
    child: Box<dyn portable_pty::Child + Send + Sync>,
}

impl Tui {
    fn start(env: &Env, model: &FakeModel, extra_env: &[(&str, &str)]) -> Tui {
        Tui::start_args(env, model, extra_env, &[])
    }

    fn start_args(env: &Env, model: &FakeModel, extra_env: &[(&str, &str)], args: &[&str]) -> Tui {
        let pty =
            native_pty_system().openpty(PtySize { rows: ROWS, cols: COLS, pixel_width: 0, pixel_height: 0 }).unwrap();
        let mut cmd = CommandBuilder::new(env!("CARGO_BIN_EXE_slop"));
        cmd.args(args);
        cmd.env_clear();
        cmd.env("PATH", std::env::var("PATH").unwrap());
        for (k, v) in env.vars(model) {
            cmd.env(k, v);
        }
        for (k, v) in extra_env {
            cmd.env(k, v);
        }
        cmd.cwd(env.project());
        let child = pty.slave.spawn_command(cmd).unwrap();
        drop(pty.slave);
        let mut reader = pty.master.try_clone_reader().unwrap();
        let writer = pty.master.take_writer().unwrap();
        let parser = Arc::new(Mutex::new(vt100::Parser::new(ROWS, COLS, 0)));
        let p = parser.clone();
        let raw = Arc::new(Mutex::new(Vec::new()));
        let r = raw.clone();
        std::thread::spawn(move || {
            let _master = pty.master; // keep the pty open while reading
            let mut buf = [0u8; 8192];
            while let Ok(n) = reader.read(&mut buf) {
                if n == 0 {
                    break;
                }
                r.lock().unwrap().extend_from_slice(&buf[..n]);
                p.lock().unwrap().process(&buf[..n]);
            }
        });
        Tui { parser, raw, writer, child }
    }

    fn screen(&self) -> String {
        self.parser.lock().unwrap().screen().contents()
    }

    /// Wait until the input prompt (`>` at column 0) is drawn.
    fn wait_for_prompt(&self) {
        self.wait_until("input prompt", |s| s.lines().any(|l| l == ">" || l.starts_with("> ")));
    }

    fn wait_for(&self, needle: &str) -> String {
        self.wait_until(needle, |s| s.contains(needle))
    }

    fn wait_until(&self, what: &str, ok: impl Fn(&str) -> bool) -> String {
        let start = Instant::now();
        loop {
            let s = self.screen();
            if ok(&s) {
                return s;
            }
            if start.elapsed() > Duration::from_secs(15) {
                panic!("timed out waiting for {what:?}; screen:\n{s}");
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn type_str(&mut self, s: &str) {
        for ch in s.chars() {
            let mut b = [0u8; 4];
            self.writer.write_all(ch.encode_utf8(&mut b).as_bytes()).unwrap();
            self.writer.flush().unwrap();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn key(&mut self, bytes: &[u8]) {
        self.writer.write_all(bytes).unwrap();
        self.writer.flush().unwrap();
        std::thread::sleep(Duration::from_millis(30));
    }

    /// Foreground color of the first cell where `needle` appears on screen.
    fn color_of(&self, needle: &str) -> Option<vt100::Color> {
        let p = self.parser.lock().unwrap();
        let screen = p.screen();
        for row in 0..ROWS {
            let line = screen.contents_between(row, 0, row, COLS);
            if let Some(col) = line.find(needle) {
                let col = line[..col].chars().count() as u16;
                return screen.cell(row, col).map(|c| c.fgcolor());
            }
        }
        None
    }

    fn quit(mut self) {
        self.key(b"\x03");
        self.key(b"\x03");
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(5) {
            if self.child.try_wait().unwrap().is_some() {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = self.child.kill();
        panic!("slop did not exit on double Ctrl+C");
    }
}

#[test]
fn shows_prompt_and_runs_a_turn() {
    let env = Env::new();
    let model = FakeModel::start(&["```bash\necho tui-cmd-output\n```", "Finished the job."]);
    let mut t = Tui::start(&env, &model, &[]);
    t.wait_for_prompt();
    t.type_str("hello there");
    t.key(b"\r");
    t.wait_for("Finished the job.");
    let s = t.wait_for("tui-cmd-output");
    assert!(s.contains("hello there"));
    assert_eq!(s.matches("echo tui-cmd-output").count(), 1, "the command shows once:\n{s}");
    assert_eq!(t.color_of("●"), Some(vt100::Color::Idx(2)), "green when it succeeded");
    t.quit();
}

#[test]
fn uses_only_terminal_palette_colors() {
    let env = Env::new();
    let model = FakeModel::start(&["```bash\necho palette-check\n```", "done"]);
    let mut t = Tui::start(&env, &model, &[]);
    t.wait_for_prompt();
    t.type_str("colorful");
    t.key(b"\r");
    t.wait_for("palette-check");
    t.wait_for("done");
    let p = t.parser.lock().unwrap();
    let screen = p.screen();
    for row in 0..ROWS {
        for col in 0..COLS {
            if let Some(c) = screen.cell(row, col) {
                for color in [c.fgcolor(), c.bgcolor()] {
                    match color {
                        vt100::Color::Default => {}
                        vt100::Color::Idx(i) if i < 16 => {}
                        other => panic!("non-palette color {other:?} at {row},{col}"),
                    }
                }
            }
        }
    }
    drop(p);
    // user text is colored (cyan family), not default
    assert_ne!(t.color_of("colorful"), Some(vt100::Color::Default));
    t.quit();
}

#[test]
fn no_color_disables_colors() {
    let env = Env::new();
    let model = FakeModel::start(&["plain reply"]);
    let mut t = Tui::start(&env, &model, &[("NO_COLOR", "1")]);
    t.wait_for_prompt();
    t.type_str("mono");
    t.key(b"\r");
    t.wait_for("plain reply");
    assert_eq!(t.color_of("mono"), Some(vt100::Color::Default));
    t.quit();
}

#[test]
fn at_tag_completes_and_attaches_file() {
    let env = Env::new();
    env.write("project/src/widget.rs", "fn widget() { /* TAGGED-CONTENT */ }\n");
    let model = FakeModel::start(&["got the file"]);
    let mut t = Tui::start(&env, &model, &[]);
    t.wait_for_prompt();
    t.type_str("explain @widg");
    t.wait_for("src/widget.rs"); // completion popup
    t.key(b"\t");
    t.key(b"\r"); // close popup / accept if still open
    let s = t.screen();
    if !s.contains("got the file") {
        t.key(b"\r");
    }
    t.wait_for("got the file");
    let sent = model.last_user(0);
    assert!(sent.contains("@src/widget.rs"), "{sent}");
    assert!(sent.contains("TAGGED-CONTENT"), "{sent}");
    t.quit();
}

#[test]
fn socket_inject_drives_the_session() {
    let env = Env::new();
    let model = FakeModel::start(&["injected reply ok"]);
    let t = Tui::start(&env, &model, &[]);
    t.wait_for_prompt();
    // find the session via `slop ctl list`
    let mut id = String::new();
    let start = Instant::now();
    while id.is_empty() && start.elapsed() < Duration::from_secs(10) {
        let out = env.command(&model).args(["ctl", "list"]).output().unwrap();
        id = String::from_utf8_lossy(&out.stdout).split_whitespace().next().unwrap_or_default().to_string();
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(!id.is_empty(), "no live session listed");
    let out = env.command(&model).args(["ctl", &id, "inject", "from", "the", "socket"]).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    t.wait_for("injected reply ok");
    assert!(model.last_user(0).contains("from the socket"));
    t.quit();
}

#[test]
fn background_sub_agent_reports_back_after_the_turn_ends() {
    let env = Env::new();
    // the sleep lets the parent's second request reach the scripted model first
    let launch = "```bash\n(echo '[sub-agent result: count]'; sleep 2; slop -p 'child task' 2>&1) \
                  | slop ctl \"$SLOP_SOCKET\" inject - >/dev/null 2>&1 &\n```";
    let model = FakeModel::start(&[launch, "TURN-OVER", "CHILD-ANSWER-42", "PARENT-SAW-IT"]);
    let mut t = Tui::start(&env, &model, &[]);
    t.wait_for_prompt();
    t.type_str("delegate");
    t.key(b"\r");
    let s = t.wait_until("an idle parent", |s| s.contains("TURN-OVER") && !s.contains("esc to interrupt"));
    assert!(!s.contains("CHILD-ANSWER-42"), "the parent waited for its sub-agent:\n{s}");
    let s = t.wait_for("PARENT-SAW-IT");
    assert!(s.contains("Agent result(count)") && !s.contains("agent running"), "{s}");
    assert_eq!(t.color_of("● Agent(child task)"), Some(vt100::Color::Idx(2)), "green when it succeeded");
    assert!(model.last_user(2).contains("child task"));
    let result = model.last_user(3);
    assert!(result.contains("[sub-agent result: count]\nCHILD-ANSWER-42"), "{result}");
    assert!(model.system(0).contains("[sub-agent result"));
    assert!(!model.system(2).contains("[sub-agent result"), "a headless child must not be offered it");
    t.quit();
}

#[test]
fn dragging_the_mouse_copies_to_the_clipboard() {
    let env = Env::new();
    let model = FakeModel::start(&["Finished the job."]);
    let mut t = Tui::start(&env, &model, &[]);
    t.wait_for_prompt();
    t.type_str("go");
    t.key(b"\r");
    let s = t.wait_for("Finished the job.");
    let row = s.lines().position(|l| l.starts_with("Finished the job.")).unwrap() + 1;
    // SGR mouse reports (1-based): press on "the", drag to the final ".", release
    t.key(format!("\x1b[<0;10;{row}M").as_bytes());
    t.key(format!("\x1b[<32;17;{row}M").as_bytes());
    t.key(format!("\x1b[<0;17;{row}m").as_bytes());
    t.wait_for("copied 8 characters");
    let raw = String::from_utf8_lossy(&t.raw.lock().unwrap()).into_owned();
    assert!(raw.contains("\x1b]52;c;dGhlIGpvYi4=\x07"), "no OSC 52 with \"the job.\"");
    t.quit();
}

/// Press and release the left button on the first cell of `needle`.
fn click(t: &mut Tui, needle: &str) {
    let s = t.wait_for(needle);
    let (row, l) = s.lines().enumerate().find(|(_, l)| l.contains(needle)).unwrap();
    let (row, col) = (row + 1, l[..l.find(needle).unwrap()].chars().count() + 1);
    t.key(format!("\x1b[<0;{col};{row}M").as_bytes());
    t.key(format!("\x1b[<0;{col};{row}m").as_bytes());
}

#[test]
fn clicking_a_command_unfolds_and_folds_it() {
    let env = Env::new();
    let model = FakeModel::start(&["```bash\necho first-cmd\necho second-cmd >/dev/null\n```", "Finished the job."]);
    let mut t = Tui::start(&env, &model, &[]);
    t.wait_for_prompt();
    t.type_str("go");
    t.key(b"\r");
    let s = t.wait_for("Finished the job.");
    assert!(s.contains("Bash(echo first-cmd … +1 lines)") && !s.contains("second-cmd"), "{s}");
    click(&mut t, "Bash(echo first-cmd");
    t.wait_for("second-cmd");
    click(&mut t, "echo second-cmd");
    t.wait_until("folded again", |s| !s.contains("second-cmd"));
    t.key(b"\x0f"); // Ctrl+O
    t.wait_for("second-cmd");
    t.quit();
}

#[test]
fn running_command_blinks_and_turns_red_when_interrupted() {
    let env = Env::new();
    let model = FakeModel::start(&["```bash\nsleep 30\n```"]);
    let mut t = Tui::start(&env, &model, &[]);
    t.wait_for_prompt();
    t.type_str("go");
    t.key(b"\r");
    t.wait_for("● Bash(sleep 30)");
    t.wait_until("the dot to blink off", |s| s.contains("Bash(sleep 30)") && !s.contains('●'));
    t.wait_for("● Bash(sleep 30)");
    t.key(b"\x1b");
    t.wait_for("[exit ");
    assert_eq!(t.color_of("●"), Some(vt100::Color::Idx(1)));
    t.quit();
}

#[test]
fn clicking_a_url_opens_the_browser() {
    use std::os::unix::fs::PermissionsExt;
    let env = Env::new();
    let bin = env.home().join("fake-bin");
    std::fs::create_dir_all(&bin).unwrap();
    let opened = env.home().join("opened");
    for name in ["xdg-open", "open"] {
        let p = bin.join(name);
        std::fs::write(&p, format!("#!/bin/sh\nprintf '%s' \"$*\" > '{}'\n", opened.display())).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());
    let model = FakeModel::start(&["See [it](https://example.com/a?b=1&c=$(id))."]);
    let mut t = Tui::start(&env, &model, &[("PATH", &path)]);
    t.wait_for_prompt();
    t.type_str("go");
    t.key(b"\r");
    click(&mut t, "example.com");
    t.wait_for("opening https://example.com/a");
    t.wait_until("the opener to run", |_| {
        std::fs::read_to_string(&opened).is_ok_and(|s| s == "https://example.com/a?b=1&c=$(id)")
    });
    t.quit();
}

#[test]
fn slash_opens_a_menu_and_enter_runs_the_selection() {
    let env = Env::new();
    let model = FakeModel::start(&[]);
    let mut t = Tui::start(&env, &model, &[]);
    t.wait_for_prompt();
    t.type_str("/");
    let s = t.wait_for("Show or switch the model");
    assert!(s.contains("/compact") && s.contains("/quit"), "{s}");
    t.type_str("st");
    t.wait_until("the filtered menu", |s| s.contains("/status") && !s.contains("/compact"));
    t.key(b"\r");
    t.wait_for("busy false");
    assert_eq!(model.count(), 0);
    t.quit();
}

#[test]
fn slash_help_lists_commands() {
    let env = Env::new();
    let model = FakeModel::start(&[]);
    let mut t = Tui::start(&env, &model, &[]);
    t.wait_for_prompt();
    t.type_str("/help");
    t.key(b"\r");
    let s = t.wait_for("/compact");
    assert!(s.contains("/clear"));
    assert_eq!(model.count(), 0, "slash commands must not hit the model");
    t.quit();
}

#[test]
fn continue_shows_the_earlier_conversation() {
    let env = Env::new();
    let model = FakeModel::start(&["```bash\necho earlier-output\n```", "Earlier answer."]);
    let out = env.command(&model).args(["-p", "earlier question"]).stdin(std::process::Stdio::null()).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let t = Tui::start_args(&env, &model, &[], &["--continue"]);
    t.wait_for_prompt();
    let s = t.wait_for("resumed session");
    for want in ["earlier question", "echo earlier-output", "Earlier answer."] {
        assert!(s.contains(want), "missing {want:?}:\n{s}");
    }
    let s = t.wait_for("earlier-output\n");
    assert!(!s.contains("<returncode>"), "observations render as command output:\n{s}");
    t.quit();
}
