//! Shared types: transcript messages, session events, session commands.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    User,
    Assistant,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    pub role: Role,
    pub content: String,
}

impl Message {
    pub fn user(s: impl Into<String>) -> Self {
        Self { role: Role::User, content: s.into() }
    }
    pub fn assistant(s: impl Into<String>) -> Self {
        Self { role: Role::Assistant, content: s.into() }
    }
}

/// Everything observable about a session. Broadcast to the TUI, headless
/// printer and socket subscribers. Serialized as `{"event":"<kind>",...}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event {
    SessionStarted { id: String, socket: String, cwd: String, model: String },
    /// A user turn entered the transcript (typed, injected, or from a hook).
    UserMessage { text: String },
    TurnStarted,
    /// Streaming chunk of assistant text.
    AssistantDelta { text: String },
    /// Full assistant message once the model call finished.
    AssistantDone { text: String },
    CommandStart { command: String },
    CommandDone { command: String, output: String, exit_code: i32, truncated: bool },
    /// Output of a hook shown to the user (context, block reasons, errors).
    Hook { hook_event: String, text: String, blocking: bool },
    Info { text: String },
    Error { text: String },
    /// The turn ended; `final_text` is the last assistant reply.
    TurnDone { final_text: String },
    ChildRegistered { id: String, socket: String },
    ModelChanged { model: String },
    Cleared,
    Compacted { summary: String },
    SessionEnded,
}

/// Inputs to a session. Interrupt is not here: it bypasses the queue
/// via `SessionHandle::interrupt`.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    User(String),
    Clear,
    Compact,
    SetModel(String),
    Shutdown,
}
