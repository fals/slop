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
use std::collections::VecDeque;
use std::time::{Duration, Instant};
use unicode_width::UnicodeWidthChar;

const OUT_LINES: usize = 12;
const MAX_INPUT_ROWS: usize = 8;
const POPUP_ROWS: usize = 8;
const SPINNER: &[char] = &['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'];
const HELP: &str = "keys: Enter send | Alt+Enter, Shift+Enter, Ctrl+J newline | Esc interrupt | Ctrl+C clear/quit (twice) | Ctrl+D quit
      PgUp/PgDn, Shift+Up/Down, mouse wheel scroll | drag to copy | Up/Down history | Tab complete @path | Ctrl+A/E/W/U edit
commands: /help /clear /compact /model [name] /skills /skill <name> [text] /status /quit
tip: @path attaches a file or directory listing to your message";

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

enum Block {
    User { text: String, attached: Vec<String>, queued: bool },
    Assistant { text: String, done: bool },
    Cmd(String),
    Out { output: String, code: i32, truncated: bool },
    Hook { name: String, text: String },
    Info(String),
    Error(String),
    Ok(String),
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
    comp: Vec<String>,
    comp_sel: usize,
    comp_dismissed: bool,
    /// Rows scrolled up from the bottom (0 = follow).
    scroll: usize,
    view_h: usize,
    /// The transcript as last drawn: logical lines, wrapped rows, the screen area
    /// and the index of its first row.
    text: Vec<String>,
    rows: Vec<Row>,
    view: Rect,
    top: usize,
    /// Mouse selection, start and current end, as (row index, column).
    sel: Option<((usize, usize), (usize, usize))>,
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
            blocks: vec![Block::Info("slop - type /help for keys and commands, @path to attach files".into())],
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
            text: Vec::new(),
            rows: Vec::new(),
            view: Rect::default(),
            top: 0,
            sel: None,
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
        self.blocks.push(Block::Info(format!("(missed {n} events)")));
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
                    self.blocks.push(Block::User { text, attached: vec![], queued: false });
                }
            }
            Event::Resumed { messages } => {
                for m in messages {
                    self.blocks.push(match m.role {
                        crate::types::Role::Assistant => Block::Assistant { text: m.content, done: true },
                        crate::types::Role::User => match parse_observation(&m.content) {
                            Some((code, output)) => Block::Out { output, code, truncated: false },
                            None => Block::User { text: m.content, attached: vec![], queued: false },
                        },
                    });
                }
                self.blocks.push(Block::Info("resumed session".into()));
            }
            Event::TurnStarted => self.busy = true,
            Event::AssistantDelta { text } => match self.blocks.last_mut() {
                Some(Block::Assistant { text: t, done: false }) => t.push_str(&text),
                _ => self.blocks.push(Block::Assistant { text, done: false }),
            },
            Event::AssistantDone { text } => match self.blocks.last_mut() {
                Some(Block::Assistant { text: t, done }) if !*done => {
                    *t = text;
                    *done = true;
                }
                _ => self.blocks.push(Block::Assistant { text, done: true }),
            },
            Event::CommandStart { command } => {
                // The reply above already shows its command; show it again only
                // when a hook changed what runs.
                let reply = self.blocks.iter().rev().find_map(|b| match b {
                    Block::Assistant { text, .. } => Some(text),
                    _ => None,
                });
                let shown = reply.and_then(|t| crate::agent::parse_bash_blocks(t).into_iter().next());
                if shown.as_ref() != Some(&command) {
                    self.blocks.push(Block::Cmd(command));
                }
            }
            Event::CommandDone { output, exit_code, truncated, .. } => {
                self.blocks.push(Block::Out { output, code: exit_code, truncated })
            }
            Event::Hook { hook_event, text, .. } => self.blocks.push(Block::Hook { name: hook_event, text }),
            Event::Info { text } => self.blocks.push(Block::Info(text)),
            Event::Error { text } => self.blocks.push(Block::Error(text)),
            Event::TurnDone { .. } => self.busy = false,
            Event::ChildRegistered { id, .. } => {
                self.blocks.push(Block::Hook { name: "sub-agent".into(), text: format!("sub-agent {id} started") })
            }
            Event::Usage { total, .. } => self.usage = total,
            Event::ModelChanged { model } => {
                self.blocks.push(Block::Ok(format!("model: {model}")));
                self.model = model;
            }
            Event::Cleared => {
                self.blocks.clear();
                self.pending.clear();
                self.blocks.push(Block::Info("conversation cleared".into()));
            }
            Event::Compacted { summary } => {
                self.blocks.push(Block::Ok("conversation compacted".into()));
                self.blocks.push(Block::Out { output: summary, code: 0, truncated: false });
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

    fn refresh_completions(&mut self) {
        let c = if self.comp_dismissed { vec![] } else { tags::complete(&self.input[..self.cur], &self.cfg.cwd) };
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
        let Some(cand) = self.comp.get(self.comp_sel).cloned() else { return };
        let Some((start, _)) = tags::partial(&self.input[..self.cur]) else { return };
        let dir = cand.ends_with('/');
        let mut rep =
            if cand.contains(' ') { format!("@\"{cand}{}", if dir { "" } else { "\"" }) } else { format!("@{cand}") };
        if !dir {
            rep.push(' ');
        }
        self.input.replace_range(start..self.cur, &rep);
        self.cur = start + rep.len();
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
                    self.sel = None;
                } else {
                    self.note = format!("copied {} characters", text.chars().count());
                    self.copy = Some(text);
                }
            }
            _ => {}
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
        Some(col_range(&row.text, if i == a.0 { a.1 } else { 0 }, if i == b.0 { b.1 } else { usize::MAX }))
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
        parts.into_iter().map(|(line, r)| &self.text[line][r]).collect::<Vec<_>>().join("\n")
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
                    self.blocks.push(Block::Info("press Ctrl+C again to quit".into()));
                }
            }
            KeyCode::Char('d') if ctrl && self.input.is_empty() => self.quit = true,
            KeyCode::Char('d') if ctrl => {}
            KeyCode::Char('j') if ctrl => self.insert("\n"),
            KeyCode::Enter if alt || shift || ctrl => self.insert("\n"),
            KeyCode::Enter => {
                if popup {
                    self.accept_completion();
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
            "help" => self.blocks.push(Block::Info(HELP.into())),
            "clear" => {
                self.handle.send(Command::Clear);
                self.blocks.clear();
                self.pending.clear();
            }
            "compact" => {
                self.handle.send(Command::Compact);
                self.blocks.push(Block::Info("compacting...".into()));
            }
            "model" if arg.is_empty() => self.blocks.push(Block::Info(format!("model: {}", self.model))),
            "model" => self.handle.send(Command::SetModel(arg.to_string())),
            "skills" => {
                let list = skills::discover(&self.cfg.project_dir);
                let msg = if list.is_empty() {
                    "no skills found".to_string()
                } else {
                    list.iter().map(|s| format!("{}: {}", s.name, s.description)).collect::<Vec<_>>().join("\n")
                };
                self.blocks.push(Block::Info(msg));
            }
            "skill" => {
                let (name, rest) = arg.split_once(char::is_whitespace).map_or((arg, ""), |(n, r)| (n, r.trim()));
                let found = skills::discover(&self.cfg.project_dir).into_iter().find(|s| s.name == name);
                match found.map(|s| skills::body(&s)) {
                    None => self.blocks.push(Block::Error(format!("unknown skill `{name}` (see /skills)"))),
                    Some(Err(e)) => self.blocks.push(Block::Error(format!("cannot read skill: {e}"))),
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
                self.blocks.push(Block::Info(t));
            }
            "quit" | "exit" => self.quit = true,
            _ => self.blocks.push(Block::Error(format!("unknown command /{cmd} (see /help)"))),
        }
    }

    // ---- rendering -----------------------------------------------------

    /// Logical (unwrapped) transcript lines.
    fn lines(&self) -> Vec<(Style, String)> {
        let mut out: Vec<(Style, String)> = Vec::new();
        let push = |out: &mut Vec<(Style, String)>, st: Style, s: &str| {
            for l in s.split('\n') {
                out.push((st, clean(l)));
            }
        };
        for (i, b) in self.blocks.iter().enumerate() {
            let prev_asst = i > 0 && matches!(self.blocks[i - 1], Block::Assistant { .. });
            match b {
                Block::User { text, attached, queued } => {
                    if i > 0 {
                        out.push((Style::default(), String::new()));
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
                        out.push((Style::default(), String::new()));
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
                        out.push((st, clean(l)));
                    }
                }
                Block::Cmd(c) => push(&mut out, self.style(Role::Cmd), &format!("$ {}", c.replace('\n', "\n  "))),
                Block::Out { output, code, truncated } => {
                    let ls: Vec<&str> = output.trim_end_matches('\n').split('\n').collect();
                    if !output.is_empty() {
                        for l in ls.iter().take(OUT_LINES) {
                            push(&mut out, self.style(Role::Out), l);
                        }
                        if ls.len() > OUT_LINES {
                            push(&mut out, self.style(Role::Out), &format!("… {} more lines", ls.len() - OUT_LINES));
                        }
                    }
                    if *truncated {
                        push(&mut out, self.style(Role::Info), "[output truncated]");
                    }
                    if *code != 0 {
                        push(&mut out, self.style(Role::Err), &format!("[exit {code}]"));
                    }
                }
                Block::Hook { name, text } => push(&mut out, self.style(Role::Hook), &format!("[{name}] {text}")),
                Block::Info(t) => push(&mut out, self.style(Role::Info), t),
                Block::Error(t) => push(&mut out, self.style(Role::Err), &format!("error: {t}")),
                Block::Ok(t) => push(&mut out, self.style(Role::Ok), t),
            }
        }
        out
    }

    fn status_text(&self) -> String {
        let mut s = String::from(" ");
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
        let (styles, text): (Vec<Style>, Vec<String>) = self.lines().into_iter().unzip();
        self.rows = text.iter().enumerate().flat_map(|(i, s)| wrap_rows(i, s, trans.width as usize)).collect();
        self.text = text;
        let max = self.rows.len().saturating_sub(h);
        self.scroll = self.scroll.min(max);
        self.top = max - self.scroll;
        let vis: Vec<Line> = (self.top..self.rows.len().min(self.top + h))
            .map(|i| {
                let row = &self.rows[i];
                let r = self.selected(i).unwrap_or(0..0);
                Line::from(vec![
                    Span::raw(&row.text[..r.start]),
                    Span::styled(&row.text[r.clone()], Style::default().add_modifier(Modifier::REVERSED)),
                    Span::raw(&row.text[r.end..]),
                ])
                .style(styles[row.line])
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
                let w = self.comp.iter().map(|c| c.width_sum() + 2).max().unwrap_or(10).clamp(10, area.width as usize)
                    as u16;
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
                        Line::styled(format!(" {c:<w$}", w = w as usize - 1), st)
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
            Event::ChildRegistered { id: "kid".into(), socket: "/s".into() },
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
            "```bash",
            "line12",
            "… 8 more lines",
            "[exit 2]",
            "[PostToolUse] hooked",
            "some info",
            "error: boom",
            "sub-agent kid started",
            "model: other",
        ] {
            assert!(s.contains(needle), "missing {needle:?} in\n{s}");
        }
        assert!(!s.contains("line13"));
        assert!(!s.contains("$ ls"), "the command shows once:\n{s}");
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
        assert!(s.contains("$ ls -l"), "{s}");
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
