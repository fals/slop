//! Skills (ADR 0002): SKILL.md discovery, listed in the system prompt.
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq)]
pub struct Skill {
    pub name: String,
    pub description: String,
    /// Path of SKILL.md.
    pub path: PathBuf,
}

/// Roots in override order: ~/.claude/skills, ~/.config/slop/skills,
/// <project>/.claude/skills, <project>/.slop/skills. Later wins by name.
/// Sorted by name.
pub fn discover(_project_dir: &Path) -> Vec<Skill> {
    todo!()
}

pub fn discover_in(_roots: &[PathBuf]) -> Vec<Skill> {
    todo!()
}

/// System prompt section listing skills with path, empty if none.
pub fn prompt_section(_skills: &[Skill]) -> String {
    todo!()
}

/// Body of SKILL.md without frontmatter (for /skill <name>).
pub fn body(_skill: &Skill) -> std::io::Result<String> {
    todo!()
}
