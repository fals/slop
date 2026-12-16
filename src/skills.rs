//! Skills (ADR 0002): SKILL.md discovery, listed in the system prompt.
use std::collections::BTreeMap;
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
pub fn discover(project_dir: &Path) -> Vec<Skill> {
    discover_in(&[
        crate::config::home().join(".claude/skills"),
        crate::config::config_home().join("slop/skills"),
        project_dir.join(".claude/skills"),
        project_dir.join(".slop/skills"),
    ])
}

pub fn discover_in(roots: &[PathBuf]) -> Vec<Skill> {
    let mut found: BTreeMap<String, Skill> = BTreeMap::new();
    for root in roots {
        let Ok(rd) = std::fs::read_dir(root) else { continue };
        let mut dirs: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
        dirs.sort();
        for dir in dirs {
            let path = dir.join("SKILL.md");
            // `is_file` follows symlinks, so symlinked skill dirs work.
            if !path.is_file() {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else { continue };
            let (fm, _) = split_frontmatter(&text);
            let dir_name = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let name = frontmatter_value(fm, "name").filter(|n| !n.is_empty()).unwrap_or(dir_name);
            let description = frontmatter_value(fm, "description").unwrap_or_default();
            found.insert(name.clone(), Skill { name, description, path });
        }
    }
    found.into_values().collect()
}

/// System prompt section listing skills with path, empty if none.
pub fn prompt_section(skills: &[Skill]) -> String {
    if skills.is_empty() {
        return String::new();
    }
    let mut s = String::from(
        "# Skills\n\nSkills are instructions for specific kinds of tasks. When one is relevant to \
         the task, read its file with `cat <path>` before acting, then follow it.\n\n",
    );
    for k in skills {
        let d = k.description.trim();
        let d = match d.char_indices().nth(300) {
            Some((i, _)) => format!("{}...", &d[..i]),
            None => d.to_string(),
        };
        s.push_str(&format!("- {}: {} ({})\n", k.name, d, k.path.display()));
    }
    s
}

/// Body of SKILL.md without frontmatter (for /skill <name>).
pub fn body(skill: &Skill) -> std::io::Result<String> {
    let text = std::fs::read_to_string(&skill.path)?;
    Ok(split_frontmatter(&text).1.to_string())
}

/// (frontmatter text, rest). No frontmatter -> ("", whole text).
fn split_frontmatter(text: &str) -> (&str, &str) {
    let t = text.strip_prefix('\u{feff}').unwrap_or(text);
    let Some(rest) = t.strip_prefix("---\n").or_else(|| t.strip_prefix("---\r\n")) else { return ("", t) };
    let mut pos = 0;
    for line in rest.split_inclusive('\n') {
        if line.trim_end() == "---" {
            return (&rest[..pos], rest[pos + line.len()..].trim_start_matches(['\r', '\n']));
        }
        pos += line.len();
    }
    ("", t)
}

/// Simple YAML scalar lookup: `key: value`, quoted values, and `>`/`|` blocks
/// (or plain continuation lines) joined with spaces.
fn frontmatter_value(fm: &str, key: &str) -> Option<String> {
    let mut lines = fm.lines();
    while let Some(line) = lines.next() {
        let Some(v) = line.strip_prefix(key).and_then(|r| r.strip_prefix(':')) else { continue };
        let v = v.trim();
        let mut parts: Vec<String> = Vec::new();
        let block = matches!(v.trim_end_matches(['+', '-']), ">" | "|");
        if !block {
            parts.push(unquote(v));
        }
        for l in lines.by_ref() {
            if l.trim().is_empty() && !block {
                break;
            }
            if !l.starts_with([' ', '\t']) && !l.trim().is_empty() {
                break;
            }
            let t = l.trim();
            if !t.is_empty() {
                parts.push(if block { t.to_string() } else { unquote(t) });
            }
        }
        return Some(parts.join(" ").trim().to_string());
    }
    None
}

fn unquote(v: &str) -> String {
    for q in ['"', '\''] {
        if let Some(inner) = v.strip_prefix(q).and_then(|r| r.strip_suffix(q)) {
            return if q == '"' { inner.replace("\\\"", "\"") } else { inner.replace("''", "'") };
        }
    }
    v.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn skill(root: &Path, dir: &str, content: &str) {
        let d = root.join(dir);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("SKILL.md"), content).unwrap();
    }

    #[test]
    fn discovers_parses_and_overrides() {
        let a = TempDir::new().unwrap();
        let b = TempDir::new().unwrap();
        skill(a.path(), "zeta", "---\nname: zeta\ndescription: \"Quoted: desc\"\n---\nbody z\n");
        skill(a.path(), "alpha", "---\ndescription: first\n---\nbody a\n");
        skill(a.path(), "folded", "---\nname: folded\ndescription: >\n  line one\n  line two\nother: x\n---\nB\n");
        skill(a.path(), "nofm", "just text\n");
        std::fs::create_dir_all(a.path().join("empty")).unwrap();
        skill(b.path(), "alpha2", "---\nname: alpha\ndescription: override\n---\nbody b\n");
        let s = discover_in(&[a.path().into(), b.path().into(), a.path().join("missing")]);
        let names: Vec<_> = s.iter().map(|k| k.name.as_str()).collect();
        assert_eq!(names, ["alpha", "folded", "nofm", "zeta"]);
        assert_eq!(s[0].description, "override");
        assert!(s[0].path.ends_with("alpha2/SKILL.md"));
        assert_eq!(s[1].description, "line one line two");
        assert_eq!(s[2].description, "");
        assert_eq!(s[3].description, "Quoted: desc");
        assert_eq!(body(&s[0]).unwrap(), "body b\n");
        assert_eq!(body(&s[2]).unwrap(), "just text\n");
    }

    #[test]
    fn follows_symlinked_dirs() {
        let real = TempDir::new().unwrap();
        let root = TempDir::new().unwrap();
        skill(real.path(), "x", "---\nname: linked\ndescription: d\n---\n");
        std::os::unix::fs::symlink(real.path().join("x"), root.path().join("x")).unwrap();
        let s = discover_in(&[root.path().into()]);
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].name, "linked");
    }

    #[test]
    fn prompt_section_format() {
        assert_eq!(prompt_section(&[]), "");
        let k = Skill { name: "n".into(), description: "d".repeat(500), path: "/p/SKILL.md".into() };
        let p = prompt_section(&[k]);
        assert!(p.starts_with("# Skills"));
        assert!(p.contains("cat <path>"));
        let line = p.lines().find(|l| l.starts_with("- n: ")).unwrap();
        assert!(line.ends_with("... (/p/SKILL.md)"));
        assert!(line.len() < 340);
    }
}
