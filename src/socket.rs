//! Per-session control socket (ADR 0003) and `slop ctl` client.
use crate::agent::SessionHandle;
use anyhow::Result;
use std::path::PathBuf;

/// $XDG_RUNTIME_DIR/slop or /tmp/slop-$UID, created 0700.
pub fn socket_dir() -> PathBuf {
    todo!()
}

/// Bind `<dir>/<id>.sock` (0600), serve forever in a task, return its path.
/// Removes the socket file when the session ends.
pub async fn serve(_handle: SessionHandle) -> Result<PathBuf> {
    todo!()
}

/// If SLOP_SOCKET (parent) is set, send register_child. Best effort.
pub async fn register_with_parent(_id: &str, _my_socket: &str) {
    todo!()
}

/// `slop ctl list | <id|socket> status|interrupt|subscribe|inject <text>`
pub async fn ctl(_args: &[String]) -> Result<()> {
    todo!()
}
