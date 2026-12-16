//! Claude Code compatible hooks (ADR 0005).
use serde_json::Value;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookEvent {
    SessionStart,
    UserPromptSubmit,
    PreToolUse,
    PostToolUse,
    Stop,
    SessionEnd,
    PreCompact,
    Notification,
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
            HookEvent::Notification => "Notification",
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

#[derive(Debug, Clone, Default)]
pub struct Hooks {}

impl Hooks {
    /// Load from ~/.claude/settings.json, ~/.config/slop/settings.json,
    /// <project>/.claude/settings.json, <project>/.claude/settings.local.json.
    pub fn load(_project_dir: &Path) -> Hooks {
        todo!("hooks load")
    }

    /// Run every hook matching `event` (and `matcher_target`, e.g. tool name
    /// "Bash", SessionStart source, PreCompact trigger). `extra` holds the
    /// event-specific input fields merged into the common stdin JSON.
    pub async fn run(&self, _event: HookEvent, _matcher_target: Option<&str>, _extra: Value, _ctx: &HookCtx) -> HookOutcome {
        todo!("hooks run")
    }

    pub fn is_empty(&self) -> bool {
        todo!()
    }
}
