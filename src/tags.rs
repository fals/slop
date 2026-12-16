//! `@path` file tags in chat input (ADR 0006).
use std::path::Path;

/// Replace nothing in the text; append each tagged existing file/dir as an
/// attachment block after the user's text. Missing paths are left as-is.
pub fn expand(_input: &str, _cwd: &Path) -> String {
    todo!()
}

/// If the input ends with an `@partial` token, return candidate completions
/// (paths relative to cwd, dirs with trailing '/'), best first, max 20.
pub fn complete(_input: &str, _cwd: &Path) -> Vec<String> {
    todo!()
}
