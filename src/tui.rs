//! Interactive terminal UI (ADR 0006). Colors: ANSI 16 + Reset only.
use crate::agent::SessionHandle;
use crate::config::Config;
use crate::types::{Command, Event};
use crate::{skills, tags};
use anyhow::Result;
use crossterm::event::{
    self as ct, EventStream, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use futures_util::StreamExt;
use ratatui::backend::CrosstermBackend;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block as Frame_, Borders, Clear, Paragraph};
use ratatui::{Frame, Terminal};
use std::collections::{HashSet, VecDeque};
use std::time::{Duration, Instant};
use unicode_width::UnicodeWidthChar;

const OUT_LINES: usize = 12;
const MAX_INPUT_ROWS: usize = 8;
const POPUP_ROWS: usize = 8;
/// Ticks (100 ms) the dot of a running command is on, then off.
const BLINK_TICKS: usize = 5;
const SPINNER: &[char] = &['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'];
/// Name, arguments and what it does. `<...>` is required, `[...]` is optional.
const COMMANDS: &[(&str, &str, &str)] = &[
    ("help", "", "Show keys and commands"),
    ("model", "[name]", "Show or switch the model"),
    ("compact", "", "Summarise the conversation to free context"),
    ("clear", "", "Start over with an empty conversation"),
    ("skill", "<name> [text]", "Send a skill, with your text after it"),
    ("skills", "", "List the skills found"),
    ("status", "", "Show session, model, socket and sub-agents"),
    ("quit", "", "Quit slop (also /exit)"),
];
const KEYS: &[(&str, &str)] = &[
    ("Enter", "Send"),
    ("Alt+Enter, Ctrl+J", "New line"),
    ("Tab", "Complete a /command or @path"),
    ("Up / Down", "Input history"),
    ("Esc", "Interrupt, or close the menu"),
    ("Ctrl+C", "Clear the input; twice to quit"),
    ("Ctrl+O", "Fold or unfold everything"),
    ("PgUp / PgDn, wheel", "Scroll"),
    ("Click", "Fold or unfold a block, open a URL"),
    ("Drag", "Copy text"),
    ("@path", "Attach a file or directory listing"),
];

/// One row of the completion menu; accepting it replaces the input from `start`
/// to the cursor with `value`.
#[derive(Clone, PartialEq)]
struct Completion {
    start: usize,
    value: String,
    label: String,
    about: String,
    /// Enter sends it at once.
    run: bool,
}

#[derive(Clone, Copy)]
enum Role {
    User,
    Asst,
    Cmd,
    Out,
    Err,
    Hook,
    Info,
    Ok,
}

/// `<returncode>N</returncode>\n<output>\n...\n</output>` (agent::format_observation),
/// any trailing notes kept with the output.
fn parse_observation(s: &str) -> Option<(i32, String)> {
    let rest = s.strip_prefix("<returncode>")?;
    let (code, rest) = rest.split_once("</returncode>\n<output>\n")?;
    let out = rest.replacen("\n</output>", "", 1);
    Some((code.parse().ok()?, out))
}

/// What the user typed, without the hook context the agent put around it
/// (agent::reminder): it was never shown as part of the message.
fn typed(mut s: &str) -> &str {
    const OPEN: &str = "<system-reminder>\n";
    const CLOSE: &str = "\n</system-reminder>";
    while let Some((_, rest)) = s.strip_prefix(OPEN).and_then(|r| r.split_once(CLOSE)) {
        s = rest.strip_prefix('\n').unwrap_or(rest);
    }
    while s.ends_with(CLOSE) {
        let Some(at) = s.rfind(&format!("\n{OPEN}")) else { break };
        s = &s[..at];
    }
    s
}

#[derive(Clone, Copy, PartialEq)]
enum Run {
    Running,
    Ok,
    Failed,
}

/// A reply's prose and the command it runs, if any.
fn split_command(text: &str) -> (&str, Option<String>) {
    let Some(command) = crate::agent::parse_bash_blocks(text).into_iter().next() else { return (text, None) };
    let mut at = 0;
    for l in text.split_inclusive('\n') {
        if l.trim().strip_prefix("```").is_some_and(crate::agent::is_command) {
            return (text[..at].trim_end(), Some(command));
        }
        at += l.len();
    }
    // a command written as a tool call
    let at = ["<function_calls>", "<invoke", "<parameter"].iter().filter_map(|t| text.find(t)).min();
    (text[..at.unwrap_or(0)].trim_end(), Some(command))
}

/// Label and answer of a background sub-agent's message (agent::BACKGROUND_AGENT).
fn agent_result(text: &str) -> Option<(&str, &str)> {
    let (label, answer) = text.strip_prefix("[sub-agent result: ")?.split_once(']')?;
    Some((label, answer.trim()))
}

/// One unwrapped transcript line.
struct LogLine {
    style: Style,
    /// Drawn before the first row and left blank before the others; never copied.
    gutter: Vec<Span<'static>>,
    /// Columns of `gutter`.
    indent: usize,
    text: String,
    /// The block a click folds or unfolds.
    fold: Option<usize>,
}

impl LogLine {
    fn new(style: Style, gutter: Vec<Span<'static>>, text: &str, fold: Option<usize>) -> Self {
        let indent = gutter.iter().map(Span::width).sum();
        LogLine { style, gutter, indent, text: clean(text), fold }
    }
}

enum Block {
    User {
        text: String,
        attached: Vec<String>,
        queued: bool,
    },
    Assistant {
        text: String,
        done: bool,
    },
    /// `id` is the session of a sub-agent.
    Cmd {
        name: &'static str,
        id: Option<String>,
        command: String,
        state: Run,
    },
    /// Rows of two columns; a row without a second one is a heading.
    Table(Vec<(String, String)>),
    Out {
        output: String,
        code: i32,
        truncated: bool,
    },
    Hook {
        name: String,
        text: String,
        blocking: bool,
    },
    Info(String),
    Error(String),
    Ok(String),
}

impl Block {
    fn bash(command: String) -> Block {
        Block::Cmd { name: "Bash", id: None, command, state: Run::Running }
    }

    /// Belongs under the command before it.
    fn is_result(&self) -> bool {
        match self {
            Block::Out { .. } => true,
            Block::Hook { name, .. } => matches!(name.as_str(), "PreToolUse" | "PostToolUse"),
            _ => false,
        }
    }
}

pub struct App {
    handle: SessionHandle,
    cfg: Config,
    no_color: bool,
    blocks: Vec<Block>,
    pending: VecDeque<String>,
    busy: bool,
    tick: usize,
    model: String,
    usage: crate::types::Usage,
    session_id: String,
    socket: String,
    input: String,
    cur: usize,
    history: Vec<String>,
    hist_idx: Option<usize>,
    hist_draft: String,
    comp: Vec<Completion>,
    comp_sel: usize,
    comp_dismissed: bool,
    /// Rows scrolled up from the bottom (0 = follow).
    scroll: usize,
    view_h: usize,
    /// The transcript as last drawn: logical lines, wrapped rows, the screen area
    /// and the index of its first row.
    log: Vec<LogLine>,
    rows: Vec<Row>,
    view: Rect,
    top: usize,
    /// Mouse selection, start and current end, as (row index, column).
    sel: Option<((usize, usize), (usize, usize))>,
    /// Ctrl+O: whether blocks are unfolded, except the `toggled` ones.
    unfold: bool,
    toggled: HashSet<usize>,
    /// A block just clicked and the screen row its first line must stay on.
    anchor: Option<(usize, usize)>,
    /// Clicked URL for the event loop to open.
    open_url: Option<String>,
    /// Selected text for the event loop to put on the clipboard.
    copy: Option<String>,
    /// Shown in the status bar until the next key or click.
    note: String,
    last_ctrl_c: Option<Instant>,
    pub quit: bool,
    ended: bool,
}

fn clean(s: &str) -> String {
    s.chars()
        .flat_map(|c| {
            if c == '\t' {
                vec![' '; 4]
            } else if c.is_control() {
                vec![]
            } else {
                vec![c]
            }
        })
        .collect()
}

/// One row of the wrapped transcript: `text` starts at byte `start` of logical
/// line `line`.
struct Row {
    line: usize,
    start: usize,
    text: String,
}

/// `wrap` with the place of each row in `s`, so a selection copies the text
/// without the line breaks that wrapping added.
fn wrap_rows(line: usize, s: &str, width: usize) -> Vec<Row> {
    let mut pos = 0;
    wrap(s, width)
        .into_iter()
        .enumerate()
        .map(|(i, text)| {
            // wrapping at a space drops that one space
            if i > 0 && s[pos..].starts_with(' ') {
                pos += 1;
            }
            let start = pos;
            pos += text.len();
            Row { line, start, text }
        })
        .collect()
}

/// Places of the http(s) URLs in `s`, without the punctuation that follows them.
/// One cut short with `…` is not a link: it would open the wrong page.
fn urls(s: &str) -> Vec<std::ops::Range<usize>> {
    static URL: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r#"https?://[^\s<>"'`\[\]|…]+"#).unwrap());
    URL.find_iter(s)
        .filter(|m| !s[m.end()..].starts_with('…'))
        .map(|m| {
            let mut u = m.as_str();
            loop {
                let mut t = u.trim_end_matches(['.', ',', ';', ':', '!', '?', '*']);
                if t.ends_with(')') && t.matches(')').count() > t.matches('(').count() {
                    t = &t[..t.len() - 1];
                }
                if t.len() == u.len() {
                    return m.start()..m.start() + u.len();
                }
                u = t;
            }
        })
        .collect()
}

/// Bytes of `s` under the screen columns `from..=to`.
fn col_range(s: &str, from: usize, to: usize) -> std::ops::Range<usize> {
    let (mut x, mut range) = (0, None::<std::ops::Range<usize>>);
    for (i, c) in s.char_indices() {
        let w = c.width().unwrap_or(0);
        let end = i + c.len_utf8();
        match &mut range {
            Some(r) if x <= to || w == 0 => r.end = end,
            None if w > 0 && x + w > from && x <= to => range = Some(i..end),
            _ => {}
        }
        x += w;
    }
    range.unwrap_or(s.len()..s.len())
}

fn wrap(s: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let (mut rows, mut cur, mut w) = (Vec::new(), String::new(), 0usize);
    for ch in s.chars() {
        let cw = ch.width().unwrap_or(0);
        if w + cw > width && !cur.is_empty() {
            if ch == ' ' {
                rows.push(std::mem::take(&mut cur));
                w = 0;
                continue;
            }
            match cur.rfind(' ').filter(|&p| p > 0) {
                Some(p) => {
                    let rest = cur[p + 1..].to_string();
                    cur.truncate(p);
                    rows.push(std::mem::replace(&mut cur, rest));
                    w = cur.chars().map(|c| c.width().unwrap_or(0)).sum();
                }
                None => {
                    rows.push(std::mem::take(&mut cur));
                    w = 0;
                }
            }
        }
        cur.push(ch);
        w += cw;
    }
    rows.push(cur);
    rows
}

/// Hard-wrapped input rows and the cursor (row, col) within them.
fn layout_input(input: &str, cur: usize, width: usize) -> (Vec<String>, (usize, usize)) {
    let width = width.max(1);
    let (mut rows, mut row, mut col) = (Vec::new(), String::new(), 0usize);
    let mut pos = None;
    for (i, ch) in input.char_indices() {
        let cw = ch.width().unwrap_or(0);
        if ch != '\n' && col + cw > width {
            rows.push(std::mem::take(&mut row));
            col = 0;
        }
        if i == cur {
            pos = Some((rows.len(), col));
        }
        if ch == '\n' {
            rows.push(std::mem::take(&mut row));
            col = 0;
        } else {
            row.push(ch);
            col += cw;
        }
    }
    let pos = pos.unwrap_or((rows.len(), col));
    rows.push(row);
    (rows, pos)
}

fn truncate_width(s: &str, width: usize) -> String {
    let (mut out, mut w) = (String::new(), 0);
    for c in s.chars() {
        let cw = c.width().unwrap_or(0);
        if w + cw > width {
            break;
        }
        out.push(c);
        w += cw;
    }
    out
}

/// 1234 -> "1.2k", 1234567 -> "1.2M".
fn human(n: u64) -> String {
    match n {
        0..1_000 => n.to_string(),
        1_000..1_000_000 => format!("{:.1}k", n as f64 / 1e3),
        _ => format!("{:.1}M", n as f64 / 1e6),
    }
}

impl App {
    pub fn new(handle: SessionHandle, cfg: Config) -> Self {
        let (busy, model, socket) = {
            let s = handle.state.lock().unwrap();
            (s.busy, s.model.clone(), s.socket.clone())
        };
        let model = if model.is_empty() { cfg.model.model.clone() } else { model };
        Self {
            session_id: handle.id.clone(),
            no_color: std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty()),
            blocks: vec![Block::Info("slop - type / for commands, @path to attach files, /help for keys".into())],
            pending: VecDeque::new(),
            busy,
            tick: 0,
            model,
            usage: Default::default(),
            socket,
            input: String::new(),
            cur: 0,
            history: Vec::new(),
            hist_idx: None,
            hist_draft: String::new(),
            comp: Vec::new(),
            comp_sel: 0,
            comp_dismissed: false,
            scroll: 0,
            view_h: 20,
            rows: Vec::new(),
            view: Rect::default(),
            top: 0,
            sel: None,
            unfold: false,
            toggled: HashSet::new(),
            anchor: None,
            log: vec![],
            open_url: None,
            copy: None,
            note: String::new(),
            last_ctrl_c: None,
            quit: false,
            ended: false,
            handle,
            cfg,
        }
    }

    fn style(&self, role: Role) -> Style {
        let c = |c: Color| if self.no_color { Style::default() } else { Style::default().fg(c) };
        match role {
            Role::User => c(Color::Cyan),
            Role::Asst => Style::default(),
            Role::Cmd => c(Color::Yellow),
            Role::Out | Role::Info => Style::default().add_modifier(Modifier::DIM),
            Role::Err => c(Color::Red),
            Role::Hook => c(Color::Magenta),
            Role::Ok => c(Color::Green),
        }
    }

    // ---- session events -------------------------------------------------

    pub fn on_lagged(&mut self, n: u64) {
        self.add(Block::Info(format!("(missed {n} events)")));
    }

    /// Where new blocks go: above the messages still queued.
    fn end(&self) -> usize {
        self.blocks.iter().position(|b| matches!(b, Block::User { queued: true, .. })).unwrap_or(self.blocks.len())
    }

    fn add(&mut self, b: Block) {
        self.insert_block(self.end(), b);
    }

    fn insert_block(&mut self, at: usize, b: Block) {
        self.toggled = self.toggled.iter().map(|&i| if i >= at { i + 1 } else { i }).collect();
        self.blocks.insert(at, b);
    }

    /// Output or a hook of the last command: right under it, also when a
    /// sub-agent showed up since.
    fn add_result(&mut self, b: Block) {
        let Some(cmd) = self.blocks.iter().rposition(|b| matches!(b, Block::Cmd { name: "Bash", .. })) else {
            return self.add(b);
        };
        let results = self.blocks[cmd + 1..].iter().take_while(|b| b.is_result()).count();
        self.insert_block(cmd + 1 + results, b);
    }

    fn add_user(&mut self, text: &str) {
        let Some((label, answer)) = agent_result(text) else {
            return self.add(Block::User { text: text.into(), attached: vec![], queued: false });
        };
        // a failed headless run ends with this line (main::headless)
        let failed = answer.lines().last().is_some_and(|l| l.starts_with("next: slop --resume "));
        let state = if failed { Run::Failed } else { Run::Ok };
        self.add(Block::Cmd { name: "Agent result", id: None, command: label.into(), state });
        self.add(Block::Out { output: answer.into(), code: 0, truncated: false });
    }

    /// The reply now streaming in.
    fn streaming(&mut self) -> Option<&mut String> {
        let at = self.end().checked_sub(1)?;
        match &mut self.blocks[at] {
            Block::Assistant { text, done: false } => Some(text),
            _ => None,
        }
    }

    /// A complete reply: its prose, then its command.
    fn reply(&mut self, text: &str) {
        if self.streaming().is_some() {
            let at = self.end() - 1;
            self.blocks.remove(at);
        }
        let (prose, command) = split_command(text);
        if !prose.is_empty() {
            self.add(Block::Assistant { text: prose.into(), done: true });
        }
        if let Some(command) = command {
            self.add(Block::bash(command));
        }
    }

    /// The command that has no result yet.
    fn running(&mut self) -> Option<(&mut String, &mut Run)> {
        self.blocks.iter_mut().rev().find_map(|b| match b {
            Block::Cmd { name: "Bash", command, state, .. } if *state == Run::Running => Some((command, state)),
            _ => None,
        })
    }

    fn settle(&mut self, to: Run) {
        if let Some((_, state)) = self.running() {
            *state = to;
        }
    }

    fn command_done(&mut self, output: String, code: i32, truncated: bool) {
        self.settle(if code == 0 { Run::Ok } else { Run::Failed });
        self.add_result(Block::Out { output, code, truncated });
    }

    pub fn on_event(&mut self, ev: Event) {
        match ev {
            Event::SessionStarted { id, socket, model, .. } => {
                self.session_id = id;
                self.socket = socket;
                self.model = model;
            }
            Event::UserMessage { text } => {
                if self.pending.front() == Some(&text) {
                    self.pending.pop_front();
                    for b in &mut self.blocks {
                        if let Block::User { queued: q @ true, .. } = b {
                            *q = false;
                            break;
                        }
                    }
                } else {
                    self.add_user(&text);
                }
            }
            Event::Resumed { messages } => {
                for m in messages {
                    if m.role == crate::types::Role::Assistant {
                        self.reply(&m.content);
                    } else if let Some((code, output)) = parse_observation(&m.content) {
                        self.command_done(output, code, false);
                    } else {
                        self.settle(Run::Failed);
                        match m.content.strip_prefix("Command blocked by hook: ") {
                            Some(why) => {
                                self.add(Block::Hook { name: "PreToolUse".into(), text: why.into(), blocking: true })
                            }
                            None => self.add_user(typed(&m.content)),
                        }
                    }
                }
                self.settle(Run::Failed);
                self.add(Block::Info("resumed session".into()));
            }
            Event::TurnStarted => self.busy = true,
            Event::AssistantDelta { text } => match self.streaming() {
                Some(t) => t.push_str(&text),
                None => self.add(Block::Assistant { text, done: false }),
            },
            Event::AssistantDone { text } => self.reply(&text),
            // a hook may have changed what runs
            Event::CommandStart { command } => match self.running() {
                Some((c, _)) => *c = command,
                None => self.add(Block::bash(command)),
            },
            Event::CommandDone { output, exit_code, truncated, .. } => self.command_done(output, exit_code, truncated),
            Event::Hook { hook_event, text, blocking } => {
                if blocking && hook_event == "PreToolUse" {
                    self.settle(Run::Failed);
                }
                let b = Block::Hook { name: hook_event, text, blocking };
                if b.is_result() { self.add_result(b) } else { self.add(b) }
            }
            Event::Info { text } => self.add(Block::Info(text)),
            Event::Error { text } => self.add(Block::Error(text)),
            Event::TurnDone { .. } => {
                self.busy = false;
                self.settle(Run::Failed);
            }
            Event::ChildRegistered { id, task, .. } => {
                // above a reply that is streaming in, which must stay last
                let at = self.end() - usize::from(self.streaming().is_some());
                let command = if task.trim().is_empty() { id.clone() } else { task };
                self.insert_block(at, Block::Cmd { name: "Agent", id: Some(id), command, state: Run::Running });
            }
            Event::ChildDone { id: done, ok } => {
                for b in &mut self.blocks {
                    if let Block::Cmd { id: Some(id), state, .. } = b
                        && *id == done
                    {
                        *state = if ok { Run::Ok } else { Run::Failed };
                    }
                }
            }
            Event::Usage { total, .. } => self.usage = total,
            Event::ModelChanged { model } => {
                self.add(Block::Ok(format!("model: {model}")));
                self.model = model;
            }
            Event::Cleared => {
                self.toggled.clear();
                self.blocks.clear();
                self.pending.clear();
                self.add(Block::Info("conversation cleared".into()));
            }
            Event::Compacted { summary } => {
                self.add(Block::Ok("conversation compacted".into()));
                self.add(Block::Out { output: summary, code: 0, truncated: false });
            }
            Event::SessionEnded => {
                self.ended = true;
                self.quit = true;
            }
        }
    }

    // ---- input ---------------------------------------------------------

    fn prev_boundary(&self) -> usize {
        self.input[..self.cur].char_indices().next_back().map_or(0, |(i, _)| i)
    }
    fn next_boundary(&self) -> usize {
        self.input[self.cur..].chars().next().map_or(self.cur, |c| self.cur + c.len_utf8())
    }
    fn line_start(&self) -> usize {
        self.input[..self.cur].rfind('\n').map_or(0, |i| i + 1)
    }
    fn line_end(&self) -> usize {
        self.input[self.cur..].find('\n').map_or(self.input.len(), |i| self.cur + i)
    }

    fn insert(&mut self, s: &str) {
        self.input.insert_str(self.cur, s);
        self.cur += s.len();
        self.edited();
    }

    fn edited(&mut self) {
        self.hist_idx = None;
        self.comp_dismissed = false;
        self.refresh_completions();
    }

    fn completions(&self) -> Vec<Completion> {
        if self.cur == self.input.len()
            && let Some(line) = self.input.strip_prefix('/')
        {
            let c = self.slash_completions(line);
            if !c.is_empty() {
                return c;
            }
        }
        let typed = &self.input[..self.cur];
        let Some((start, _)) = tags::partial(typed) else { return vec![] };
        let row = |path: String| {
            let dir = path.ends_with('/');
            let mut value = if path.contains(' ') {
                format!("@\"{path}{}", if dir { "" } else { "\"" })
            } else {
                format!("@{path}")
            };
            if !dir {
                value.push(' ');
            }
            Completion { start, value, label: path, about: String::new(), run: false }
        };
        tags::complete(typed, &self.cfg.cwd).into_iter().map(row).collect()
    }

    /// Commands, and skills by name, for the input after `/`.
    fn slash_completions(&self, line: &str) -> Vec<Completion> {
        let skill = |s: skills::Skill, run: bool| Completion {
            start: 0,
            value: format!("/skill {} ", s.name),
            label: format!("/skill {}", s.name),
            about: s.description,
            run,
        };
        if let Some(part) = line.strip_prefix("skill ") {
            if part.contains(char::is_whitespace) {
                return vec![];
            }
            let found = skills::discover(&self.cfg.project_dir).into_iter().filter(|s| s.name.contains(part));
            let mut c: Vec<_> = found.map(|s| (!s.name.starts_with(part), s)).collect();
            c.sort_by_key(|(inside, s)| (*inside, s.name != part));
            return c
                .into_iter()
                .map(|(_, s)| {
                    let exact = s.name == part;
                    skill(s, exact)
                })
                .collect();
        }
        if line.contains(char::is_whitespace) {
            return vec![];
        }
        let commands = COMMANDS.iter().filter(|(name, ..)| name.starts_with(line));
        let mut c: Vec<_> = commands
            .map(|(name, args, about)| Completion {
                start: 0,
                value: format!("/{name}{}", if args.is_empty() { "" } else { " " }),
                label: format!("/{name} {args}").trim_end().into(),
                about: about.to_string(),
                run: !args.starts_with('<'),
            })
            .collect();
        if !line.is_empty() {
            let found = skills::discover(&self.cfg.project_dir).into_iter().filter(|s| s.name.starts_with(line));
            c.extend(found.map(|s| skill(s, false)));
        }
        c
    }

    fn refresh_completions(&mut self) {
        let c = if self.comp_dismissed { vec![] } else { self.completions() };
        if c != self.comp {
            self.comp_sel = 0;
        }
        self.comp = c;
    }

    fn set_input(&mut self, s: String) {
        self.cur = s.len();
        self.input = s;
        self.comp.clear();
    }

    fn accept_completion(&mut self) {
        let Some(c) = self.comp.get(self.comp_sel).cloned() else { return };
        self.input.replace_range(c.start..self.cur, &c.value);
        self.cur = c.start + c.value.len();
        self.comp_dismissed = false;
        self.refresh_completions();
    }

    pub fn on_paste(&mut self, s: &str) {
        let s = s.replace("\r\n", "\n").replace('\r', "\n");
        self.insert(&s);
    }

    pub fn on_mouse(&mut self, m: MouseEvent) {
        match m.kind {
            MouseEventKind::ScrollUp => self.scroll += 3,
            MouseEventKind::ScrollDown => self.scroll = self.scroll.saturating_sub(3),
            MouseEventKind::Down(MouseButton::Left) => {
                self.note.clear();
                let inside = self.view.contains((m.column, m.row).into()) && !self.rows.is_empty();
                self.sel = inside.then(|| (self.cell(m), self.cell(m)));
            }
            MouseEventKind::Drag(MouseButton::Left) => {
                let end = self.cell(m);
                if let Some(s) = &mut self.sel {
                    s.1 = end;
                }
            }
            MouseEventKind::Up(MouseButton::Left) => {
                let text = self.selected_text();
                if text.is_empty() {
                    let at = self.cell(m);
                    if self.sel == Some((at, at)) {
                        self.click(m);
                    }
                    self.sel = None;
                } else {
                    self.note = format!("copied {} characters", text.chars().count());
                    self.copy = Some(text);
                }
            }
            _ => {}
        }
    }

    /// A press and release in one place: open the URL there, else fold or unfold.
    fn click(&mut self, m: MouseEvent) {
        let (i, col) = self.cell(m);
        if self.top + m.row.saturating_sub(self.view.y) as usize != i {
            return; // below the last line
        }
        let row = &self.rows[i];
        let LogLine { text: line, indent, fold, .. } = &self.log[row.line];
        let col = col.saturating_sub(*indent);
        let at = row.start + col_range(&row.text, col, col).start;
        if let Some(u) = urls(line).into_iter().find(|u| u.contains(&at)) {
            self.open_url = Some(line[u].to_string());
        } else if let Some(b) = *fold {
            let first = self.rows.iter().position(|r| self.log[r.line].fold == Some(b)).unwrap_or(i);
            self.anchor = Some((b, first.saturating_sub(self.top)));
            if !self.toggled.remove(&b) {
                self.toggled.insert(b);
            }
        }
    }

    /// The transcript cell under the mouse, clamped to what is on screen.
    fn cell(&self, m: MouseEvent) -> (usize, usize) {
        let y = m.row.saturating_sub(self.view.y).min(self.view.height.saturating_sub(1));
        let row = (self.top + y as usize).min(self.rows.len().saturating_sub(1));
        (row, m.column.saturating_sub(self.view.x) as usize)
    }

    /// Selected bytes of wrapped row `i`. A click without a drag selects nothing.
    fn selected(&self, i: usize) -> Option<std::ops::Range<usize>> {
        let (a, b) = self.sel.filter(|(a, b)| a != b)?;
        let (a, b) = (a.min(b), a.max(b));
        let row = self.rows.get(i).filter(|_| (a.0..=b.0).contains(&i))?;
        let indent = self.log[row.line].indent;
        let from = if i == a.0 { a.1.saturating_sub(indent) } else { 0 };
        let to = if i == b.0 { b.1.checked_sub(indent)? } else { usize::MAX };
        Some(col_range(&row.text, from, to))
    }

    fn selected_text(&self) -> String {
        let mut parts: Vec<(usize, std::ops::Range<usize>)> = Vec::new();
        for (i, row) in self.rows.iter().enumerate() {
            let Some(r) = self.selected(i) else { continue };
            let end = row.start + r.end;
            match parts.last_mut() {
                Some((line, p)) if *line == row.line => p.end = end,
                _ => parts.push((row.line, row.start + r.start..end)),
            }
        }
        parts.into_iter().map(|(line, r)| &self.log[line].text[r]).collect::<Vec<_>>().join("\n")
    }

    pub fn on_key(&mut self, k: KeyEvent) {
        if k.kind == KeyEventKind::Release {
            return;
        }
        self.sel = None;
        self.note.clear();
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let alt = k.modifiers.contains(KeyModifiers::ALT);
        let shift = k.modifiers.contains(KeyModifiers::SHIFT);
        let popup = !self.comp.is_empty();
        if !matches!(k.code, KeyCode::Char('c')) || !ctrl {
            self.last_ctrl_c = None;
        }
        match k.code {
            KeyCode::Char('c') if ctrl => {
                if !self.input.is_empty() {
                    self.set_input(String::new());
                } else if self.last_ctrl_c.is_some_and(|t| t.elapsed() < Duration::from_secs(1)) {
                    self.quit = true;
                } else {
                    self.last_ctrl_c = Some(Instant::now());
                    self.add(Block::Info("press Ctrl+C again to quit".into()));
                }
            }
            KeyCode::Char('d') if ctrl && self.input.is_empty() => self.quit = true,
            KeyCode::Char('d') if ctrl => {}
            KeyCode::Char('j') if ctrl => self.insert("\n"),
            KeyCode::Char('o') if ctrl => {
                self.unfold = !self.unfold;
                self.toggled.clear();
            }
            KeyCode::Enter if alt || shift || ctrl => self.insert("\n"),
            KeyCode::Enter => {
                if popup {
                    let run = self.comp[self.comp_sel].run;
                    self.accept_completion();
                    if run {
                        self.submit();
                    }
                } else {
                    self.submit();
                }
            }
            KeyCode::Tab => {
                if popup {
                    self.accept_completion();
                } else {
                    self.comp_dismissed = false;
                    self.refresh_completions();
                }
            }
            KeyCode::Esc => {
                if popup {
                    self.comp.clear();
                    self.comp_dismissed = true;
                } else if self.busy {
                    self.handle.interrupt();
                }
            }
            KeyCode::PageUp => self.scroll += self.view_h.saturating_sub(1).max(1),
            KeyCode::PageDown => self.scroll = self.scroll.saturating_sub(self.view_h.saturating_sub(1).max(1)),
            KeyCode::Up if shift => self.scroll += 1,
            KeyCode::Down if shift => self.scroll = self.scroll.saturating_sub(1),
            KeyCode::Up | KeyCode::Down if popup => {
                let n = self.comp.len();
                self.comp_sel =
                    if k.code == KeyCode::Down { (self.comp_sel + 1) % n } else { (self.comp_sel + n - 1) % n };
            }
            KeyCode::Up if !self.input.contains('\n') => self.history_prev(),
            KeyCode::Down if !self.input.contains('\n') => self.history_next(),
            KeyCode::Left => {
                self.cur = self.prev_boundary();
                self.edited_cursor();
            }
            KeyCode::Right => {
                self.cur = self.next_boundary();
                self.edited_cursor();
            }
            KeyCode::Home => {
                self.cur = self.line_start();
                self.edited_cursor();
            }
            KeyCode::End => {
                self.cur = self.line_end();
                self.edited_cursor();
            }
            KeyCode::Char('a') if ctrl => {
                self.cur = self.line_start();
                self.edited_cursor();
            }
            KeyCode::Char('e') if ctrl => {
                self.cur = self.line_end();
                self.edited_cursor();
            }
            KeyCode::Backspace => {
                let p = self.prev_boundary();
                self.input.replace_range(p..self.cur, "");
                self.cur = p;
                self.edited();
            }
            KeyCode::Delete => {
                let n = self.next_boundary();
                self.input.replace_range(self.cur..n, "");
                self.edited();
            }
            KeyCode::Char('w') if ctrl => {
                let before = &self.input[..self.cur];
                let t = before.trim_end();
                let p = t.rfind(char::is_whitespace).map_or(0, |i| i + t[i..].chars().next().map_or(1, char::len_utf8));
                self.input.replace_range(p..self.cur, "");
                self.cur = p;
                self.edited();
            }
            KeyCode::Char('u') if ctrl => {
                let s = self.line_start();
                self.input.replace_range(s..self.cur, "");
                self.cur = s;
                self.edited();
            }
            KeyCode::Char(c) if !ctrl => {
                let mut b = [0; 4];
                self.insert(c.encode_utf8(&mut b));
            }
            _ => {}
        }
    }

    fn edited_cursor(&mut self) {
        self.comp_dismissed = false;
        self.refresh_completions();
    }

    fn history_prev(&mut self) {
        if self.history.is_empty() {
            return;
        }
        let i = match self.hist_idx {
            None => {
                self.hist_draft = self.input.clone();
                self.history.len() - 1
            }
            Some(i) => i.saturating_sub(1),
        };
        self.hist_idx = Some(i);
        let h = self.history[i].clone();
        self.set_input(h);
    }

    fn history_next(&mut self) {
        let Some(i) = self.hist_idx else { return };
        if i + 1 < self.history.len() {
            self.hist_idx = Some(i + 1);
            let h = self.history[i + 1].clone();
            self.set_input(h);
        } else {
            self.hist_idx = None;
            let d = std::mem::take(&mut self.hist_draft);
            self.set_input(d);
        }
    }

    // ---- submit / commands ------------------------------------------------

    fn submit(&mut self) {
        let text = self.input.trim().to_string();
        if text.is_empty() {
            return;
        }
        if self.history.last() != Some(&text) {
            self.history.push(text.clone());
        }
        self.hist_idx = None;
        self.set_input(String::new());
        self.scroll = 0;
        match text.strip_prefix('/') {
            Some(cmd) => self.slash(cmd),
            None => self.post(text.clone(), String::new(), text),
        }
    }

    /// Send a user message; `display` is what the transcript shows.
    fn post(&mut self, display: String, prefix: String, text: String) {
        let (expanded, attached) = tags::expand_with_list(&text, &self.cfg.cwd);
        let sent = if prefix.is_empty() { expanded } else { format!("{prefix}\n\n{expanded}") };
        let queued = self.busy;
        self.blocks.push(Block::User { text: display, attached, queued });
        self.pending.push_back(sent.clone());
        self.busy = true;
        self.handle.send(Command::User(sent));
    }

    fn slash(&mut self, line: &str) {
        let (cmd, arg) = line.split_once(char::is_whitespace).map_or((line, ""), |(c, a)| (c, a.trim()));
        match cmd {
            "help" => {
                let mut rows = vec![("Commands".to_string(), String::new())];
                rows.extend(COMMANDS.iter().map(|(n, a, d)| (format!("/{n} {a}"), d.to_string())));
                rows.push(("Keys".into(), String::new()));
                rows.extend(KEYS.iter().map(|(k, d)| (k.to_string(), d.to_string())));
                self.add(Block::Table(rows));
            }
            "clear" => {
                self.handle.send(Command::Clear);
                self.blocks.clear();
                self.pending.clear();
            }
            "compact" => {
                self.handle.send(Command::Compact);
                self.add(Block::Info("compacting...".into()));
            }
            "model" if arg.is_empty() => self.add(Block::Info(format!("model: {}", self.model))),
            "model" => self.handle.send(Command::SetModel(arg.to_string())),
            "skills" => {
                let list = skills::discover(&self.cfg.project_dir);
                if list.is_empty() {
                    self.add(Block::Info("no skills found".into()));
                } else {
                    let mut rows = vec![("Skills".to_string(), String::new())];
                    rows.extend(list.into_iter().map(|s| (s.name, s.description)));
                    self.add(Block::Table(rows));
                }
            }
            "skill" => {
                let (name, rest) = arg.split_once(char::is_whitespace).map_or((arg, ""), |(n, r)| (n, r.trim()));
                let found = skills::discover(&self.cfg.project_dir).into_iter().find(|s| s.name == name);
                match found.map(|s| skills::body(&s)) {
                    None => self.add(Block::Error(format!("unknown skill `{name}` (see /skills)"))),
                    Some(Err(e)) => self.add(Block::Error(format!("cannot read skill: {e}"))),
                    Some(Ok(body)) => self.post(format!("/skill {arg}"), body, rest.to_string()),
                }
            }
            "status" => {
                let s = self.handle.state.lock().unwrap().clone();
                let mut t = format!(
                    "session {}\nmodel {}\ncwd {}\nsocket {}\nbusy {}",
                    self.session_id,
                    self.model,
                    self.cfg.cwd.display(),
                    s.socket,
                    s.busy || self.busy
                );
                if let Some(p) = s.parent_socket {
                    t.push_str(&format!("\nparent {p}"));
                }
                for (id, sock) in s.children {
                    t.push_str(&format!("\nchild {id} {sock}"));
                }
                self.add(Block::Info(t));
            }
            "quit" | "exit" => self.quit = true,
            _ => self.add(Block::Error(format!("unknown command /{cmd} (see /help)"))),
        }
    }

    // ---- rendering -----------------------------------------------------

    /// `text` folded to one row that has `used` columns taken, and whether that
    /// hides any of it.
    fn summary(&self, text: &str, used: usize) -> (String, bool) {
        let mut ls = text.trim_matches('\n').split('\n');
        let mut first = clean(ls.next().unwrap_or_default());
        let more = ls.count();
        let tail = if more > 0 { format!(" … +{more} lines") } else { String::new() };
        let room = (self.view.width as usize).saturating_sub(used + tail.width_sum());
        let cut = first.width_sum() > room;
        if cut {
            first = truncate_width(&first, room.saturating_sub(1)) + "…";
        }
        (format!("{first}{tail}"), cut || more > 0)
    }

    /// The transcript as unwrapped lines.
    fn lines(&self) -> Vec<LogLine> {
        let mut out: Vec<LogLine> = Vec::new();
        let push = |out: &mut Vec<LogLine>, st: Style, s: &str| {
            out.extend(s.split('\n').map(|l| LogLine::new(st, vec![], l, None)));
        };
        // results of a command, hanging under it
        let hang = |out: &mut Vec<LogLine>, ls: Vec<(Style, String, Option<usize>)>| {
            for (n, (st, l, fold)) in ls.into_iter().enumerate() {
                out.push(LogLine::new(st, vec![Span::raw(if n == 0 { "  ⎿  " } else { "     " })], &l, fold));
            }
        };
        for (i, b) in self.blocks.iter().enumerate() {
            let prev_asst = i > 0 && matches!(self.blocks[i - 1], Block::Assistant { .. });
            let open = self.unfold != self.toggled.contains(&i);
            match b {
                Block::User { text, attached, queued } => {
                    if i > 0 {
                        push(&mut out, Style::default(), "");
                    }
                    let st = self.style(Role::User);
                    let t = format!("› {}{}", text.replace('\n', "\n  "), if *queued { "  (queued)" } else { "" });
                    push(&mut out, st, &t);
                    if !attached.is_empty() {
                        push(&mut out, self.style(Role::Info), &format!("  attached: {}", attached.join(", ")));
                    }
                }
                Block::Assistant { text, .. } => {
                    if i > 0 && !prev_asst {
                        push(&mut out, Style::default(), "");
                    }
                    let mut fence = false;
                    for l in text.split('\n') {
                        let st = if l.trim_start().starts_with("```") {
                            fence = !fence;
                            self.style(Role::Info)
                        } else if fence {
                            self.style(Role::Cmd)
                        } else {
                            self.style(Role::Asst)
                        };
                        push(&mut out, st, l);
                    }
                }
                Block::Cmd { name, command, state, .. } => {
                    if i > 0 {
                        push(&mut out, Style::default(), "");
                    }
                    let dot = match state {
                        Run::Running if self.tick / BLINK_TICKS % 2 == 1 => Span::raw("  "),
                        Run::Running => Span::raw("● "),
                        Run::Ok => Span::styled("● ", self.style(Role::Ok)),
                        Run::Failed => Span::styled("● ", self.style(Role::Err)),
                    };
                    let bash = Span::styled(*name, Style::default().add_modifier(Modifier::BOLD));
                    let mut gutter = vec![dot, bash, Span::raw("(")];
                    let (short, hides) = self.summary(command, name.len() + 4);
                    let shown = if open { command.trim_matches('\n') } else { &short };
                    for l in format!("{shown})").split('\n') {
                        let next = vec![Span::raw(" ".repeat(name.len() + 3))];
                        let g = std::mem::replace(&mut gutter, next);
                        out.push(LogLine::new(self.style(Role::Cmd), g, l, hides.then_some(i)));
                    }
                }
                Block::Out { output, code, truncated } => {
                    let mut ls = Vec::new();
                    if !output.is_empty() {
                        let all: Vec<&str> = output.trim_end_matches('\n').split('\n').collect();
                        let fold = (all.len() > OUT_LINES).then_some(i);
                        let shown = if open { all.len() } else { OUT_LINES };
                        let st = self.style(Role::Out);
                        ls.extend(all.iter().take(shown).map(|l| (st, l.to_string(), fold)));
                        if all.len() > shown {
                            ls.push((st, format!("… {} more lines", all.len() - shown), fold));
                        }
                    }
                    if *truncated {
                        ls.push((self.style(Role::Info), "[output truncated]".into(), None));
                    }
                    if *code != 0 {
                        ls.push((self.style(Role::Err), format!("[exit {code}]"), None));
                    }
                    hang(&mut out, ls);
                }
                Block::Hook { name, text, blocking } => {
                    let of_command = matches!(name.as_str(), "PreToolUse" | "PostToolUse");
                    let st = self.style(if of_command && !blocking { Role::Info } else { Role::Hook });
                    let mut s = format!("[{name}] {text}");
                    let (short, hides) = self.summary(&s, if of_command { 7 } else { 2 });
                    let fold = (hides && !blocking).then_some(i);
                    if fold.is_some() && !open {
                        s = format!("▸ {short}");
                    }
                    let ls: Vec<_> = s.split('\n').map(|l| (st, l.to_string(), fold)).collect();
                    if of_command {
                        hang(&mut out, ls);
                    } else {
                        out.extend(ls.into_iter().map(|(st, l, fold)| LogLine::new(st, vec![], &l, fold)));
                    }
                }
                Block::Table(rows) => {
                    let w = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.0.width_sum()).max().unwrap_or(0);
                    for (left, right) in rows {
                        if right.is_empty() {
                            push(&mut out, Style::default(), "");
                            push(&mut out, Style::default().add_modifier(Modifier::BOLD), left);
                        } else {
                            let pad = " ".repeat(w - left.width_sum() + 2);
                            let key = Span::styled(format!("  {left}{pad}"), self.style(Role::User));
                            out.push(LogLine::new(Style::default(), vec![key], right, None));
                        }
                    }
                }
                Block::Info(t) => push(&mut out, self.style(Role::Info), t),
                Block::Error(t) => push(&mut out, self.style(Role::Err), &format!("error: {t}")),
                Block::Ok(t) => push(&mut out, self.style(Role::Ok), t),
            }
        }
        out
    }

    fn status_text(&self) -> String {
        let mut s = String::from(" ");
        let agents =
            self.blocks.iter().filter(|b| matches!(b, Block::Cmd { id: Some(_), state: Run::Running, .. })).count();
        if agents > 0 {
            s.push_str(&format!("{agents} agent{} running | ", if agents == 1 { "" } else { "s" }));
        }
        if !self.note.is_empty() {
            s.push_str(&format!("{} | ", self.note));
        }
        if self.busy {
            s.push_str(&format!("{} working, esc to interrupt | ", SPINNER[self.tick % SPINNER.len()]));
        }
        s.push_str(&self.model);
        if self.usage.calls > 0 {
            let u = &self.usage;
            s.push_str(&format!(" | {} tok ({} cached)", human(u.total()), human(u.cache_read)));
        }
        // the session id before the directory, so a long path is what a narrow terminal cuts
        s.push_str(&format!(" | {} | {}", self.session_id, self.cfg.cwd.display()));
        if !self.socket.is_empty() {
            s.push_str(&format!(" | {}", self.socket));
        }
        s
    }

    pub fn render(&mut self, f: &mut Frame) {
        let area = f.area();
        let in_w = (area.width as usize).saturating_sub(2);
        let (rows, (crow, ccol)) = layout_input(&self.input, self.cur, in_w);
        let in_rows = rows.len().clamp(1, MAX_INPUT_ROWS);
        let in_h = (in_rows as u16 + 2).min(area.height.saturating_sub(2).max(1));
        let [trans, status, input] =
            Layout::vertical([Constraint::Min(1), Constraint::Length(1), Constraint::Length(in_h)]).areas(area);

        // transcript
        let h = trans.height as usize;
        self.view_h = h;
        if self.view.width != trans.width {
            self.sel = None; // rows wrap differently now
        }
        self.view = trans;
        self.log = self.lines();
        let width = trans.width as usize;
        self.rows = self
            .log
            .iter()
            .enumerate()
            .flat_map(|(i, l)| wrap_rows(i, &l.text, width.saturating_sub(l.indent)))
            .collect();
        let max = self.rows.len().saturating_sub(h);
        if let Some((b, y)) = self.anchor.take()
            && let Some(first) = self.rows.iter().position(|r| self.log[r.line].fold == Some(b))
        {
            self.scroll = max.saturating_sub(first.saturating_sub(y));
        }
        self.scroll = self.scroll.min(max);
        self.top = max - self.scroll;
        let vis: Vec<Line> = (self.top..self.rows.len().min(self.top + h))
            .map(|i| {
                let row = &self.rows[i];
                let l = &self.log[row.line];
                let sel = self.selected(i).unwrap_or(0..0);
                // URLs in bytes of this row; a long one spans several rows
                let in_row = |at: usize| at.saturating_sub(row.start).min(row.text.len());
                let links: Vec<_> = urls(&l.text).into_iter().map(|u| in_row(u.start)..in_row(u.end)).collect();
                let mut cuts = vec![0, sel.start, sel.end, row.text.len()];
                cuts.extend(links.iter().flat_map(|u| [u.start, u.end]));
                cuts.sort_unstable();
                let spans = cuts.windows(2).filter(|w| w[0] < w[1]).map(|w| {
                    let mut st = Style::default();
                    if sel.contains(&w[0]) {
                        st = st.add_modifier(Modifier::REVERSED);
                    }
                    if links.iter().any(|u| u.contains(&w[0])) {
                        st = st.add_modifier(Modifier::UNDERLINED);
                    }
                    Span::styled(&row.text[w[0]..w[1]], st)
                });
                let mut line = if row.start == 0 { l.gutter.clone() } else { vec![Span::raw(" ".repeat(l.indent))] };
                line.extend(spans);
                Line::from(line).style(l.style)
            })
            .collect();
        f.render_widget(Paragraph::new(vis), trans);

        // status bar
        let text = truncate_width(&self.status_text(), area.width as usize);
        let bar = format!("{text:<w$}", w = area.width as usize);
        f.render_widget(Paragraph::new(Span::styled(bar, Style::default().add_modifier(Modifier::REVERSED))), status);

        // input
        let dim = Style::default().add_modifier(Modifier::DIM);
        let inner_h = in_h.saturating_sub(2).max(1) as usize;
        let first = (crow + 1).saturating_sub(inner_h);
        let lines: Vec<Line> = rows
            .iter()
            .enumerate()
            .skip(first)
            .take(inner_h)
            .map(|(i, r)| Line::from(vec![Span::raw(if i == 0 { "> " } else { "  " }), Span::raw(r.clone())]))
            .collect();
        let blk = Frame_::default().borders(Borders::TOP | Borders::BOTTOM).border_style(dim);
        f.render_widget(Paragraph::new(lines).block(blk), input);
        f.set_cursor_position((input.x + 2 + ccol as u16, input.y + 1 + (crow - first) as u16));

        // completion popup
        if !self.comp.is_empty() {
            let n = self.comp.len().min(POPUP_ROWS).min(input.y as usize);
            if n > 0 {
                let label_w = self.comp.iter().map(|c| c.label.width_sum()).max().unwrap_or(0);
                let full = area.width as usize;
                let described = self.comp.iter().any(|c| !c.about.is_empty());
                let w = if described { full } else { (label_w + 2).max(10).min(full) } as u16;
                let rect = Rect::new(input.x, input.y - n as u16, w, n as u16);
                let off = (self.comp_sel + 1).saturating_sub(n);
                let items: Vec<Line> = self
                    .comp
                    .iter()
                    .enumerate()
                    .skip(off)
                    .take(n)
                    .map(|(i, c)| {
                        let mut st = Style::default();
                        if i == self.comp_sel {
                            st = st.add_modifier(Modifier::REVERSED);
                        }
                        let label = format!(" {}{}", c.label, " ".repeat(label_w - c.label.width_sum() + 1));
                        let room = (w as usize).saturating_sub(label.width_sum() + 1);
                        let mut about = format!(" {}", clean(&c.about));
                        if about.width_sum() > room {
                            about = truncate_width(&about, room.saturating_sub(1)) + "…";
                        }
                        let pad = " ".repeat((w as usize).saturating_sub(label.width_sum() + about.width_sum()));
                        let key = if described { self.style(Role::User) } else { Style::default() };
                        Line::from(vec![Span::styled(label, key), Span::raw(about), Span::raw(pad)]).style(st)
                    })
                    .collect();
                f.render_widget(Clear, rect);
                f.render_widget(Paragraph::new(items), rect);
            }
        }
    }
}

trait WidthSum {
    fn width_sum(&self) -> usize;
}
impl WidthSum for String {
    fn width_sum(&self) -> usize {
        self.chars().map(|c| c.width().unwrap_or(0)).sum()
    }
}

// ---- terminal plumbing ---------------------------------------------------

type Term = Terminal<CrosstermBackend<std::io::Stdout>>;

fn restore() {
    use crossterm::{execute, terminal};
    let mut out = std::io::stdout();
    let _ = execute!(
        out,
        ct::DisableBracketedPaste,
        ct::DisableMouseCapture,
        terminal::LeaveAlternateScreen,
        crossterm::cursor::Show
    );
    let _ = terminal::disable_raw_mode();
}

fn setup() -> Result<Term> {
    use crossterm::{execute, terminal};
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        restore();
        prev(info);
    }));
    terminal::enable_raw_mode()?;
    let mut out = std::io::stdout();
    execute!(out, terminal::EnterAlternateScreen, ct::EnableMouseCapture, ct::EnableBracketedPaste)?;
    Ok(Terminal::new(CrosstermBackend::new(out))?)
}

/// OSC 52: the terminal sets the clipboard, so it also works over ssh, in a
/// sandbox and in tmux (with `set-clipboard on`).
fn set_clipboard(text: &str) -> Result<()> {
    use base64::Engine;
    use std::io::Write;
    let mut out = std::io::stdout();
    write!(out, "\x1b]52;c;{}\x07", base64::engine::general_purpose::STANDARD.encode(text))?;
    Ok(out.flush()?)
}

/// Open a URL in the default browser. No shell, and `urls` finds only http(s), so
/// text from the model cannot run a program or pass an option.
fn open_url(url: &str) -> std::io::Result<()> {
    use std::process::Stdio;
    let opener = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
    tokio::process::Command::new(opener)
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0) // the browser outlives slop
        .spawn()
        .map(drop)
}

pub async fn run(handle: SessionHandle, cfg: Config) -> Result<()> {
    let mut rx = handle.subscribe();
    let mut app = App::new(handle.clone(), cfg);
    let mut term = setup()?;
    let res = event_loop(&mut term, &mut app, &mut rx).await;
    restore();
    res?;
    if !app.ended {
        handle.send(Command::Shutdown);
        let _ = tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                match rx.recv().await {
                    Ok(Event::SessionEnded) | Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                    _ => {}
                }
            }
        })
        .await;
    }
    Ok(())
}

async fn event_loop(term: &mut Term, app: &mut App, rx: &mut tokio::sync::broadcast::Receiver<Event>) -> Result<()> {
    use tokio::sync::broadcast::error::RecvError;
    let mut events = EventStream::new();
    let mut tick = tokio::time::interval(Duration::from_millis(100));
    loop {
        if let Some(text) = app.copy.take() {
            set_clipboard(&text)?;
        }
        if let Some(url) = app.open_url.take() {
            app.note = match open_url(&url) {
                Ok(()) => format!("opening {url}"),
                Err(e) => format!("cannot open {url}: {e}"),
            };
        }
        term.draw(|f| app.render(f))?;
        if app.quit {
            return Ok(());
        }
        tokio::select! {
            ev = events.next() => match ev {
                Some(Ok(ct::Event::Key(k))) => app.on_key(k),
                Some(Ok(ct::Event::Paste(s))) => app.on_paste(&s),
                Some(Ok(ct::Event::Mouse(m))) => app.on_mouse(m),
                Some(Ok(_)) => {}
                Some(Err(e)) => return Err(e.into()),
                None => return Ok(()),
            },
            r = rx.recv() => match r {
                Ok(e) => app.on_event(e),
                Err(RecvError::Lagged(n)) => app.on_lagged(n),
                Err(RecvError::Closed) => { app.ended = true; return Ok(()) }
            },
            _ = tick.tick() => app.tick = app.tick.wrapping_add(1),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::SessionState;
    use crate::config::{ModelConfig, Provider};
    use ratatui::backend::TestBackend;
    use std::sync::{Arc, Mutex};
    use tokio::sync::{broadcast, mpsc};
    use tokio_util::sync::CancellationToken;

    fn app_in(cwd: &std::path::Path) -> (App, mpsc::UnboundedReceiver<Command>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let handle = SessionHandle {
            id: "sess1".into(),
            cwd: cwd.to_path_buf(),
            cmd: tx,
            events: broadcast::channel(16).0,
            state: Arc::new(Mutex::new(SessionState { model: "test-model".into(), ..Default::default() })),
            current: Arc::new(Mutex::new(CancellationToken::new())),
        };
        let cfg = Config {
            model: ModelConfig {
                provider: Provider::Anthropic,
                model: "test-model".into(),
                base_url: None,
                api_key_env: None,
                max_tokens: 1,
                claude_bin: "claude".into(),
            },
            max_steps: 1,
            command_timeout_secs: 1,
            output_limit: 1,
            compact_at_chars: 1,
            cwd: cwd.to_path_buf(),
            project_dir: cwd.to_path_buf(),
            bare: false,
            headless: false,
        };
        (App::new(handle, cfg), rx)
    }

    fn draw(app: &mut App, w: u16, h: u16) -> String {
        let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
        t.draw(|f| app.render(f)).unwrap();
        let b = t.backend().buffer();
        (0..h)
            .map(|y| (0..w).map(|x| b[(x, y)].symbol().to_string()).collect::<String>().trim_end().to_string())
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn key(app: &mut App, c: KeyCode) {
        app.on_key(KeyEvent::new(c, KeyModifiers::NONE));
    }
    fn typ(app: &mut App, s: &str) {
        s.chars().for_each(|c| key(app, KeyCode::Char(c)));
    }

    #[test]
    fn first_frame_has_prompt_and_status() {
        let d = tempfile::tempdir().unwrap();
        let (mut app, _rx) = app_in(d.path());
        let s = draw(&mut app, 80, 12);
        assert!(s.lines().any(|l| l.starts_with('>')), "{s}");
        assert!(s.contains("test-model") && s.contains("sess1"));
    }

    #[test]
    fn narrow_status_keeps_the_session_id_with_a_long_cwd() {
        let (mut app, _rx) =
            app_in(std::path::Path::new("/var/folders/jn/h2s6tv791h76hrvb66f711gm0000gn/T/.tmpPiKLPu"));
        let s = draw(&mut app, 60, 12);
        assert!(s.contains("test-model") && s.contains("sess1"), "{s}");
    }

    #[test]
    fn renders_every_event_kind() {
        let d = tempfile::tempdir().unwrap();
        let (mut app, _rx) = app_in(d.path());
        let evs = vec![
            Event::UserMessage { text: "hello there".into() },
            Event::TurnStarted,
            Event::AssistantDelta { text: "I will ".into() },
            Event::AssistantDelta { text: "list.\n```bash\nls\n```".into() },
            Event::AssistantDone { text: "I will list.\n```bash\nls\n```".into() },
            Event::CommandStart { command: "ls".into() },
            Event::CommandDone {
                command: "ls".into(),
                output: (1..=20).map(|i| format!("line{i}\n")).collect(),
                exit_code: 2,
                truncated: false,
            },
            Event::Hook { hook_event: "PostToolUse".into(), text: "hooked".into(), blocking: false },
            Event::Info { text: "some info".into() },
            Event::Error { text: "boom".into() },
            Event::ChildRegistered { id: "kid".into(), socket: "/s".into(), task: "count files".into() },
            Event::ModelChanged { model: "other".into() },
            Event::TurnDone { final_text: "x".into() },
        ];
        for e in evs {
            app.on_event(e);
        }
        let s = draw(&mut app, 80, 60);
        for needle in [
            "› hello there",
            "I will list.",
            "● Bash(ls)",
            "  ⎿  line1",
            "line12",
            "… 8 more lines",
            "[exit 2]",
            "[PostToolUse] hooked",
            "some info",
            "error: boom",
            "● Agent(count files)",
            "model: other",
        ] {
            assert!(s.contains(needle), "missing {needle:?} in\n{s}");
        }
        assert!(!s.contains("line13"));
        assert!(!s.contains("```"), "the command shows once:\n{s}");
        assert!(!app.busy);
        app.on_event(Event::Cleared);
        assert!(!draw(&mut app, 80, 20).contains("line1"));
    }

    #[test]
    fn command_rewritten_by_a_hook_is_shown() {
        let d = tempfile::tempdir().unwrap();
        let (mut app, _rx) = app_in(d.path());
        app.on_event(Event::AssistantDone { text: "```bash\nls\n```".into() });
        app.on_event(Event::CommandStart { command: "ls -l".into() });
        let s = draw(&mut app, 80, 20);
        assert!(s.contains("● Bash(ls -l)") && !s.contains("(ls)"), "{s}");
    }

    /// Click the first screen row that contains `what`, on its first character.
    fn click_on(app: &mut App, what: &str) {
        let s = draw(app, 60, 30);
        let (row, l) =
            s.lines().enumerate().find(|(_, l)| l.contains(what)).unwrap_or_else(|| panic!("no {what:?}:\n{s}"));
        let column = l[..l.find(what).unwrap()].chars().count() as u16;
        for kind in [MouseEventKind::Down(MouseButton::Left), MouseEventKind::Up(MouseButton::Left)] {
            app.on_mouse(MouseEvent { kind, column, row: row as u16, modifiers: KeyModifiers::NONE });
        }
    }

    #[test]
    fn commands_output_and_hooks_fold() {
        let d = tempfile::tempdir().unwrap();
        let (mut app, _rx) = app_in(d.path());
        let hook = |text: &str, blocking| Event::Hook { hook_event: "H".into(), text: text.into(), blocking };
        app.on_event(hook("context\nhidden-context", false));
        app.on_event(hook("denied\nwhole-reason", true));
        app.on_event(Event::AssistantDelta { text: "Look.\n```bash\ncmd-one\ncmd-two\n```".into() });
        assert!(draw(&mut app, 60, 30).contains("cmd-two"), "whole while streaming");
        app.on_event(Event::AssistantDone { text: "Look.\n```bash\ncmd-one\ncmd-two\n```".into() });
        let output = (1..=14).map(|i| format!("out{i}\n")).collect();
        app.on_event(Event::CommandDone { command: "x".into(), output, exit_code: 0, truncated: false });
        let s = draw(&mut app, 60, 30);
        for want in ["▸ [H] context … +1 lines", "whole-reason", "● Bash(cmd-one … +1 lines)", "… 2 more lines"]
        {
            assert!(s.contains(want), "missing {want:?}:\n{s}");
        }
        let hidden = ["hidden-context", "cmd-two", "out14"];
        assert!(hidden.iter().all(|h| !s.contains(h)), "{s}");
        for (on, shows) in [("▸ [H]", hidden[0]), ("Bash(cmd-one", hidden[1]), ("… 2 more", hidden[2])] {
            click_on(&mut app, on);
            assert!(draw(&mut app, 60, 40).contains(shows), "{on} did not unfold");
        }
        click_on(&mut app, "cmd-two");
        assert!(!draw(&mut app, 60, 40).contains("cmd-two"));
        let all = KeyEvent::new(KeyCode::Char('o'), KeyModifiers::CONTROL);
        app.on_key(all);
        let s = draw(&mut app, 60, 40);
        assert!(hidden.iter().all(|h| s.contains(h)), "{s}");
        app.on_key(all);
        let s = draw(&mut app, 60, 40);
        assert!(hidden.iter().all(|h| !s.contains(h)), "{s}");
    }

    #[test]
    fn resumed_messages_show_what_was_typed() {
        let r = |s: &str| format!("<system-reminder>\n{s}\n</system-reminder>");
        assert_eq!(typed(&format!("{}\n{}\nhi\nthere\n{}", r("a\nb"), r("c"), r("d"))), "hi\nthere");
        assert_eq!(typed("plain"), "plain");
    }

    #[test]
    fn dot_blinks_while_running_then_shows_the_result() {
        let d = tempfile::tempdir().unwrap();
        let start = |app: &mut App| app.on_event(Event::AssistantDone { text: "```bash\nls\n```".into() });
        let state = |app: &App| {
            app.blocks.iter().rev().find_map(|b| if let Block::Cmd { state, .. } = b { Some(*state) } else { None })
        };
        let done =
            |exit_code| Event::CommandDone { command: "ls".into(), output: "o".into(), exit_code, truncated: false };
        let blocked = Event::Hook { hook_event: "PreToolUse".into(), text: "no".into(), blocking: true };
        let (mut app, _rx) = app_in(d.path());
        start(&mut app);
        assert!(draw(&mut app, 60, 20).contains("● Bash(ls)"));
        app.tick = BLINK_TICKS;
        let s = draw(&mut app, 60, 20);
        assert!(s.contains("  Bash(ls)") && !s.contains('●'), "{s}");
        app.on_event(done(0));
        assert!(state(&app) == Some(Run::Ok) && draw(&mut app, 60, 20).contains('●'));
        for ev in [done(137), blocked, Event::TurnDone { final_text: String::new() }] {
            start(&mut app);
            assert!(state(&app) == Some(Run::Running));
            app.on_event(ev);
            assert!(state(&app) == Some(Run::Failed));
        }
    }

    #[test]
    fn output_stays_with_its_command_above_queued_messages() {
        let d = tempfile::tempdir().unwrap();
        let (mut app, _rx) = app_in(d.path());
        app.on_event(Event::TurnStarted);
        app.on_event(Event::AssistantDone { text: "```bash\nls\n```".into() });
        typ(&mut app, "later");
        key(&mut app, KeyCode::Enter);
        app.on_event(Event::CommandDone {
            command: "ls".into(),
            output: "result".into(),
            exit_code: 0,
            truncated: false,
        });
        let s = draw(&mut app, 60, 20);
        assert!(s.find("result").unwrap() < s.find("› later").unwrap(), "{s}");
    }

    #[test]
    fn copied_output_has_no_gutter() {
        let d = tempfile::tempdir().unwrap();
        let (mut app, _rx) = app_in(d.path());
        app.on_event(Event::CommandDone {
            command: "x".into(),
            output: "aa\nbb".into(),
            exit_code: 0,
            truncated: false,
        });
        let s = draw(&mut app, 60, 20);
        let row = s.lines().position(|l| l.contains("⎿  aa")).unwrap() as u16;
        let m = |kind, column, row| MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE };
        app.on_mouse(m(MouseEventKind::Down(MouseButton::Left), 0, row));
        app.on_mouse(m(MouseEventKind::Drag(MouseButton::Left), 20, row + 1));
        app.on_mouse(m(MouseEventKind::Up(MouseButton::Left), 20, row + 1));
        assert_eq!(app.copy.as_deref(), Some("aa\nbb"));
    }

    #[test]
    fn agents_show_like_commands() {
        let d = tempfile::tempdir().unwrap();
        let (mut app, _rx) = app_in(d.path());
        let child =
            |id: &str| Event::ChildRegistered { id: id.into(), socket: "/s".into(), task: format!("task {id}") };
        app.on_event(Event::AssistantDone { text: "```bash\nls\n```".into() });
        app.on_event(child("a"));
        app.on_event(Event::CommandDone {
            command: "ls".into(),
            output: "ls-out".into(),
            exit_code: 0,
            truncated: false,
        });
        app.on_event(Event::AssistantDelta { text: "Started ".into() });
        app.on_event(child("b"));
        app.on_event(Event::AssistantDelta { text: "both.".into() });
        app.on_event(Event::AssistantDone { text: "Started both.".into() });
        app.on_event(Event::TurnDone { final_text: String::new() });
        let s = draw(&mut app, 100, 30);
        assert!(s.find("ls-out").unwrap() < s.find("Agent(task a)").unwrap(), "{s}");
        assert_eq!(s.matches("Started").count(), 1, "{s}");
        assert!(s.contains("2 agents running"), "{s}");
        app.on_event(Event::ChildDone { id: "a".into(), ok: true });
        app.on_event(Event::ChildDone { id: "b".into(), ok: false });
        let state = |app: &App, want: &str| {
            app.blocks.iter().find_map(|b| match b {
                Block::Cmd { id: Some(id), state, .. } if id == want => Some(*state),
                _ => None,
            })
        };
        assert!(state(&app, "a") == Some(Run::Ok) && state(&app, "b") == Some(Run::Failed));
        app.on_event(Event::UserMessage { text: "[sub-agent result: count]\n42 files".into() });
        let s = draw(&mut app, 100, 30);
        assert!(s.contains("● Agent result(count)") && s.contains("⎿  42 files"), "{s}");
        assert!(!s.contains("running"), "{s}");
    }

    #[test]
    fn slash_menu_completes_and_runs() {
        let d = tempfile::tempdir().unwrap();
        let skill = d.path().join(".slop/skills/zzdemo");
        std::fs::create_dir_all(&skill).unwrap();
        std::fs::write(skill.join("SKILL.md"), "---\nname: zzdemo\ndescription: Demo skill\n---\nbody").unwrap();
        let (mut app, _rx) = app_in(d.path());
        typ(&mut app, "/");
        let s = draw(&mut app, 80, 30);
        for (name, _, about) in COMMANDS {
            assert!(s.contains(&format!("/{name}")) && s.contains(about), "no {name}:\n{s}");
        }
        typ(&mut app, "mo");
        key(&mut app, KeyCode::Tab);
        assert_eq!(app.input, "/model ");
        app.set_input(String::new());
        typ(&mut app, "/zz");
        assert!(draw(&mut app, 80, 30).contains("Demo skill"));
        key(&mut app, KeyCode::Enter);
        assert_eq!(app.input, "/skill zzdemo ");
        app.set_input(String::new());
        typ(&mut app, "/q");
        key(&mut app, KeyCode::Enter);
        assert!(app.quit, "Enter runs the selected command");
    }

    #[test]
    fn finds_urls() {
        let found = |s: &str| urls(s).into_iter().map(|r| s[r].to_string()).collect::<Vec<_>>();
        assert_eq!(found("see https://a.io/x?y=1. ok"), ["https://a.io/x?y=1"]);
        assert_eq!(found("[#1](https://a.io/1), <http://b.io>"), ["https://a.io/1", "http://b.io"]);
        assert_eq!(found("https://a.io/b_(c)"), ["https://a.io/b_(c)"]);
        assert!(found("https://a.io/cut… file:///etc/passwd").is_empty());
    }

    #[test]
    fn click_opens_a_wrapped_url_whole() {
        let d = tempfile::tempdir().unwrap();
        let (mut app, _rx) = app_in(d.path());
        let url = format!("https://a.io/{}/end", "x".repeat(80));
        app.on_event(Event::Info { text: format!("go {url} now") });
        click_on(&mut app, "/end");
        assert_eq!(app.open_url.take(), Some(url));
        click_on(&mut app, "now");
        assert_eq!(app.open_url, None);
    }

    #[test]
    fn colors_are_ansi_only() {
        let d = tempfile::tempdir().unwrap();
        let (mut app, _rx) = app_in(d.path());
        app.no_color = false;
        app.on_event(Event::Error { text: "e".into() });
        app.on_event(Event::CommandStart { command: "ls".into() });
        let mut t = Terminal::new(TestBackend::new(40, 10)).unwrap();
        t.draw(|f| app.render(f)).unwrap();
        for c in t.backend().buffer().content() {
            assert!(!matches!(c.fg, Color::Rgb(..) | Color::Indexed(_)));
        }
    }

    #[test]
    fn input_editing_and_submit() {
        let d = tempfile::tempdir().unwrap();
        let (mut app, mut rx) = app_in(d.path());
        typ(&mut app, "héllo wörld");
        key(&mut app, KeyCode::Left);
        key(&mut app, KeyCode::Backspace);
        assert_eq!(app.input, "héllo wörd");
        app.on_key(KeyEvent::new(KeyCode::Char('w'), KeyModifiers::CONTROL));
        assert_eq!(app.input, "héllo d");
        app.on_key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
        assert_eq!(app.input, "d");
        key(&mut app, KeyCode::End);
        app.on_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::ALT));
        typ(&mut app, "x");
        assert_eq!(app.input, "d\nx");
        key(&mut app, KeyCode::Home);
        assert_eq!(app.cur, 2);
        key(&mut app, KeyCode::Enter);
        assert_eq!(rx.try_recv().unwrap(), Command::User("d\nx".into()));
        assert!(app.input.is_empty() && app.busy);
        // busy: second message shows as queued
        typ(&mut app, "again");
        key(&mut app, KeyCode::Enter);
        assert!(draw(&mut app, 80, 20).contains("(queued)"));
        app.on_event(Event::UserMessage { text: "d\nx".into() });
        app.on_event(Event::UserMessage { text: "again".into() });
        assert!(!draw(&mut app, 80, 20).contains("(queued)"));
        // history
        key(&mut app, KeyCode::Up);
        assert_eq!(app.input, "again");
        key(&mut app, KeyCode::Down);
        assert_eq!(app.input, "");
    }

    #[test]
    fn ctrl_c_and_slash_commands() {
        let d = tempfile::tempdir().unwrap();
        let (mut app, mut rx) = app_in(d.path());
        typ(&mut app, "abc");
        let cc = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
        app.on_key(cc);
        assert!(app.input.is_empty() && !app.quit);
        app.on_key(cc);
        assert!(!app.quit);
        app.on_key(cc);
        assert!(app.quit);
        app.quit = false;
        typ(&mut app, "/model foo");
        key(&mut app, KeyCode::Enter);
        assert_eq!(rx.try_recv().unwrap(), Command::SetModel("foo".into()));
        typ(&mut app, "/model");
        key(&mut app, KeyCode::Enter);
        assert!(draw(&mut app, 80, 10).contains("model: test-model"));
        typ(&mut app, "/status");
        key(&mut app, KeyCode::Enter);
        assert!(draw(&mut app, 80, 20).contains("session sess1"));
        typ(&mut app, "/clear");
        key(&mut app, KeyCode::Enter);
        assert_eq!(rx.try_recv().unwrap(), Command::Clear);
        typ(&mut app, "/quit");
        key(&mut app, KeyCode::Enter);
        assert!(app.quit);
    }

    #[test]
    fn at_completion_popup() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir(d.path().join("src")).unwrap();
        std::fs::write(d.path().join("src/main.rs"), "fn main(){}").unwrap();
        std::fs::write(d.path().join("Cargo.toml"), "x").unwrap();
        let (mut app, mut rx) = app_in(d.path());
        typ(&mut app, "see @ma");
        let s = draw(&mut app, 60, 12);
        assert!(s.contains("src/main.rs"), "{s}");
        key(&mut app, KeyCode::Tab);
        assert_eq!(app.input, "see @src/main.rs ");
        assert!(app.comp.is_empty());
        typ(&mut app, "@C");
        assert!(!app.comp.is_empty());
        key(&mut app, KeyCode::Esc);
        assert!(app.comp.is_empty());
        key(&mut app, KeyCode::Tab);
        key(&mut app, KeyCode::Enter); // accepts
        assert_eq!(app.input, "see @src/main.rs @Cargo.toml ");
        key(&mut app, KeyCode::Enter); // submits
        let Command::User(sent) = rx.try_recv().unwrap() else { panic!() };
        assert!(sent.contains("<file path=\"src/main.rs\">") && sent.contains("<file path=\"Cargo.toml\">"));
        assert!(draw(&mut app, 60, 12).contains("attached: src/main.rs, Cargo.toml"));
    }

    #[test]
    fn drag_copies_text_without_the_wrapping() {
        let d = tempfile::tempdir().unwrap();
        let (mut app, _rx) = app_in(d.path());
        app.on_event(Event::Info { text: "aaa bbb ccc ddd\nsecond".into() });
        let s = draw(&mut app, 12, 12);
        let y = s.lines().position(|l| l == "aaa bbb ccc").expect(&s) as u16;
        let mouse = |app: &mut App, kind, column, row| {
            app.on_mouse(MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE })
        };
        let left = MouseButton::Left;
        // a click alone copies nothing
        mouse(&mut app, MouseEventKind::Down(left), 4, y);
        mouse(&mut app, MouseEventKind::Up(left), 4, y);
        assert!(app.copy.is_none() && app.sel.is_none());
        // from "bbb" across the wrapped row into the next line; backwards is the same
        for (from, to) in [((4, y), (2, y + 2)), ((2, y + 2), (4, y))] {
            mouse(&mut app, MouseEventKind::Down(left), from.0, from.1);
            mouse(&mut app, MouseEventKind::Drag(left), to.0, to.1);
            mouse(&mut app, MouseEventKind::Up(left), to.0, to.1);
            assert_eq!(app.copy.take().as_deref(), Some("bbb ccc ddd\nsec"));
        }
        assert!(app.status_text().contains("copied 15 characters"));
        key(&mut app, KeyCode::Char('x'));
        assert!(app.sel.is_none() && !app.status_text().contains("copied"));
        // wide characters take two columns
        assert_eq!(col_range("a漢b", 2, 2), 1..4);
        assert_eq!(col_range("ab", 5, 9), 2..2);
    }

    #[test]
    fn scroll_and_wrap() {
        let d = tempfile::tempdir().unwrap();
        let (mut app, _rx) = app_in(d.path());
        for i in 0..50 {
            app.on_event(Event::Info { text: format!("row{i}") });
        }
        assert!(draw(&mut app, 40, 10).contains("row49"));
        key(&mut app, KeyCode::PageUp);
        let s = draw(&mut app, 40, 10);
        assert!(!s.contains("row49") && s.contains("row4"), "{s}");
        key(&mut app, KeyCode::PageDown);
        assert!(draw(&mut app, 40, 10).contains("row49"));
        assert_eq!(wrap("aaa bbb ccc", 7), ["aaa bbb", "ccc"]);
        let (rows, pos) = layout_input("ab\ncd", 4, 10);
        assert_eq!((rows.len(), pos), (2, (1, 1)));
    }
}
