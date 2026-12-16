//! Session core: the bash-only loop (ADR 0001).
use crate::config::Config;
use crate::types::{Command, Event};
use std::sync::{Arc, Mutex};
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
pub fn spawn(_cfg: Config, _opts: SessionOpts) -> SessionHandle {
    todo!()
}

pub fn new_session_id() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let t = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    format!("{:x}{:04x}", t.as_secs(), (t.subsec_nanos() ^ std::process::id()) & 0xffff)
}
