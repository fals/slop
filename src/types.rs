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

/// Token usage of model calls, as the provider reports it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    /// Uncached input tokens.
    pub input: u64,
    pub cache_write: u64,
    pub cache_read: u64,
    pub output: u64,
    /// Number of model calls.
    pub calls: u64,
}

impl Usage {
    pub fn add(&mut self, o: Usage) {
        self.input += o.input;
        self.cache_write += o.cache_write;
        self.cache_read += o.cache_read;
        self.output += o.output;
        self.calls += o.calls;
    }
    /// Every token processed, cached or not.
    pub fn total(&self) -> u64 {
        self.input + self.cache_write + self.cache_read + self.output
    }
}

/// Everything observable about a session. Broadcast to the TUI, headless
/// printer and socket subscribers. Serialized as `{"event":"<kind>",...}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event {
    SessionStarted {
        id: String,
        socket: String,
        cwd: String,
        model: String,
    },
    /// A user turn entered the transcript (typed, injected, or from a hook).
    UserMessage {
        text: String,
    },
    /// A resumed session's earlier transcript, sent once after SessionStarted.
    Resumed {
        messages: Vec<Message>,
    },
    TurnStarted,
    /// Streaming chunk of assistant text.
    AssistantDelta {
        text: String,
    },
    /// Full assistant message once the model call finished.
    AssistantDone {
        text: String,
    },
    CommandStart {
        command: String,
    },
    CommandDone {
        command: String,
        output: String,
        exit_code: i32,
        truncated: bool,
    },
    /// Output of a hook shown to the user (context, block reasons, errors).
    Hook {
        hook_event: String,
        text: String,
        blocking: bool,
    },
    Info {
        text: String,
    },
    Error {
        text: String,
    },
    /// The turn ended; `final_text` is the last assistant reply.
    TurnDone {
        final_text: String,
    },
    /// A nested agent started; `task` is its prompt.
    ChildRegistered {
        id: String,
        socket: String,
        #[serde(default)]
        task: String,
    },
    /// It ended; `ok` is false if its task failed or it was killed.
    ChildDone {
        id: String,
        ok: bool,
    },
    ModelChanged {
        model: String,
    },
    /// After each model call: that call's usage and the session total.
    Usage {
        last: Usage,
        total: Usage,
    },
    Cleared,
    Compacted {
        summary: String,
    },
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
