//! Model backends (ADR 0004): anthropic, openai-compatible, claude-cli.
//! One entry point: stream assistant text for a system prompt + transcript.
use crate::config::ModelConfig;
use crate::types::Message;
use anyhow::Result;
use tokio_util::sync::CancellationToken;

pub struct Model {
    pub cfg: ModelConfig,
}

impl Model {
    pub fn new(cfg: ModelConfig) -> Result<Self> {
        Ok(Self { cfg })
    }

    /// Streams text deltas to `on_delta`, returns the full text.
    /// Returns Err("interrupted") promptly when `cancel` fires.
    pub async fn complete(
        &self,
        _system: &str,
        _messages: &[Message],
        _on_delta: &mut (dyn FnMut(&str) + Send),
        _cancel: &CancellationToken,
    ) -> Result<String> {
        todo!("model backends")
    }
}
