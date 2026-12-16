//! `@path` file tags in chat input (ADR 0006).
use std::collections::{HashSet, VecDeque};
use std::io::Read;
use std::path::{Path, PathBuf};

const FILE_CAP: usize = 100 * 1024;
const DIR_CAP: usize = 200;
const MAX_COMPLETIONS: usize = 20;
const WALK_DEPTH: usize = 6;
const WALK_ENTRIES: usize = 5000;
const TRAILING: &[char] = &[',', '.', ';', ':', '!', '?', ')'];

struct Tok {
    start: usize,
    end: usize,
    path: String,
    /// `@"..."` without a closing quote.
    open: bool,
}

/// Find `@path` / `@"path with spaces"` tokens (at start or after whitespace).
fn scan(input: &str) -> Vec<Tok> {
    let mut out = Vec::new();
    let mut prev_ws = true;
    let mut skip_to = 0;
    for (i, c) in input.char_indices() {
        if i < skip_to {
            continue;
        }
        let at = c == '@' && prev_ws;
        prev_ws = c.is_whitespace();
        if !at {
            continue;
        }
        let rest = &input[i + 1..];
        let tok = if let Some(q) = rest.strip_prefix('"') {
            match q.find('"') {
                Some(j) => Tok { start: i, end: i + 2 + j + 1, path: q[..j].to_string(), open: false },
                None => Tok { start: i, end: input.len(), path: q.to_string(), open: true },
            }
        } else {
            let n = rest.find(char::is_whitespace).unwrap_or(rest.len());
            Tok { start: i, end: i + 1 + n, path: rest[..n].to_string(), open: false }
        };
        skip_to = tok.end;
        prev_ws = false;
        out.push(tok);
    }
    out
}

fn resolve(path: &str, cwd: &Path) -> PathBuf {
    if path == "~" {
        crate::config::home()
    } else if let Some(r) = path.strip_prefix("~/") {
        crate::config::home().join(r)
    } else {
        cwd.join(path) // absolute paths replace cwd
    }
}

/// Replace nothing in the text; append each tagged existing file/dir as an
/// attachment block after the user's text. Missing paths are left as-is.
#[allow(dead_code)]
pub fn expand(input: &str, cwd: &Path) -> String {
    expand_with_list(input, cwd).0
}

/// Like [`expand`], also returning the tagged paths that were attached.
pub fn expand_with_list(input: &str, cwd: &Path) -> (String, Vec<String>) {
    let mut out = input.to_string();
    let mut names = Vec::new();
    let mut seen = HashSet::new();
    for t in scan(input) {
        if t.open || t.path.is_empty() {
            continue;
        }
        let mut name = t.path.as_str();
        if !resolve(name, cwd).exists() {
            let stripped = name.trim_end_matches(TRAILING);
            if stripped.is_empty() || !resolve(stripped, cwd).exists() {
                continue;
            }
            name = stripped;
        }
        let full = resolve(name, cwd);
        let key = full.canonicalize().unwrap_or_else(|_| full.clone());
        if !seen.insert(key) {
            continue;
        }
        out.push_str("\n\n");
        if full.is_dir() {
            out.push_str(&dir_block(name, &full));
        } else {
            out.push_str(&file_block(name, &full));
        }
        names.push(name.to_string());
    }
    (out, names)
}

fn file_block(name: &str, full: &Path) -> String {
    let head = format!("<file path=\"{name}\">\n");
    let mut buf = Vec::new();
    let len = std::fs::metadata(full).map(|m| m.len()).unwrap_or(0);
    let read = std::fs::File::open(full).and_then(|f| f.take(FILE_CAP as u64 + 1).read_to_end(&mut buf));
    if let Err(e) = read {
        return format!("{head}[cannot read: {e}]\n</file>");
    }
    if buf[..buf.len().min(8192)].contains(&0) {
        return format!("{head}[binary file, {len} bytes; contents not included]\n</file>");
    }
    let truncated = buf.len() > FILE_CAP;
    buf.truncate(FILE_CAP);
    let mut text = match std::str::from_utf8(&buf) {
        Ok(s) => s.to_string(),
        Err(e) if truncated && e.error_len().is_none() => String::from_utf8_lossy(&buf[..e.valid_up_to()]).into_owned(),
        Err(_) => String::from_utf8_lossy(&buf).into_owned(),
    };
    if !text.ends_with('\n') {
        text.push('\n');
    }
    if truncated {
        text.push_str(&format!("[truncated: showing first {FILE_CAP} of {len} bytes]\n"));
    }
    format!("{head}{text}</file>")
}

fn dir_block(name: &str, full: &Path) -> String {
    let mut ents: Vec<String> = std::fs::read_dir(full)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            if e.path().is_dir() { format!("{n}/") } else { n }
        })
        .collect();
    ents.sort();
    let more = ents.len().saturating_sub(DIR_CAP);
    ents.truncate(DIR_CAP);
    let mut s = format!("<dir path=\"{name}\">\n");
    for e in ents {
        s.push_str(&e);
        s.push('\n');
    }
    if more > 0 {
        s.push_str(&format!("[... {more} more entries]\n"));
    }
    s.push_str("</dir>");
    s
}

/// If the input ends with an `@partial` token: (byte index of the `@`, partial path).
pub fn partial(input: &str) -> Option<(usize, String)> {
    let t = scan(input).pop()?;
    (t.end == input.len() && (t.open || !input.ends_with(char::is_whitespace))).then_some((t.start, t.path))
}

fn subseq(hay: &str, needle: &str) -> bool {
    let mut h = hay.chars();
    needle.chars().all(|n| h.any(|c| c == n))
}

/// If the input ends with an `@partial` token, return candidate completions
/// (paths relative to cwd, dirs with trailing '/'), best first, max 20.
pub fn complete(input: &str, cwd: &Path) -> Vec<String> {
    let Some((_, part)) = partial(input) else { return vec![] };
    let (dirpart, name) = match part.rfind('/') {
        Some(i) => (&part[..=i], &part[i + 1..]),
        None => ("", part.as_str()),
    };
    let show_hidden = name.starts_with('.');
    let q = name.to_lowercase();
    let dir = if dirpart.is_empty() { cwd.to_path_buf() } else { resolve(dirpart, cwd) };
    let mut ents: Vec<(String, bool)> = std::fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            (n != ".git" && (show_hidden || !n.starts_with('.'))).then(|| (n, e.path().is_dir()))
        })
        .collect();
    ents.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let fmt = |n: &str, d: bool| format!("{dirpart}{n}{}", if d { "/" } else { "" });
    let mut out: Vec<String> = Vec::new();
    for (n, d) in ents.iter().filter(|(n, _)| n.to_lowercase().starts_with(&q)) {
        out.push(fmt(n, *d));
    }
    let mut fuzzy: Vec<&(String, bool)> = ents
        .iter()
        .filter(|(n, _)| {
            let l = n.to_lowercase();
            !l.starts_with(&q) && subseq(&l, &q)
        })
        .collect();
    fuzzy.sort_by_key(|(n, _)| n.len());
    out.extend(fuzzy.into_iter().map(|(n, d)| fmt(n, *d)));
    if dirpart.is_empty() && !name.is_empty() {
        for w in walk(cwd, &q, show_hidden) {
            if !out.contains(&w) {
                out.push(w);
            }
        }
    }
    out.truncate(MAX_COMPLETIONS);
    out
}

/// Bounded BFS over cwd; returns relative paths matching `q`, best first.
fn walk(cwd: &Path, q: &str, show_hidden: bool) -> Vec<String> {
    let mut queue = VecDeque::from([(cwd.to_path_buf(), String::new(), 0usize)]);
    let mut seen = 0;
    let mut hits: Vec<(u8, String)> = Vec::new();
    'outer: while let Some((dir, rel, depth)) = queue.pop_front() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        let mut es: Vec<_> = rd.flatten().collect();
        es.sort_by_key(|e| e.file_name());
        for e in es {
            seen += 1;
            if seen > WALK_ENTRIES {
                break 'outer;
            }
            let n = e.file_name().to_string_lossy().into_owned();
            if matches!(n.as_str(), ".git" | "target" | "node_modules") || (!show_hidden && n.starts_with('.')) {
                continue;
            }
            let is_dir = e.path().is_dir();
            let r = format!("{rel}{n}");
            let (ln, lr) = (n.to_lowercase(), r.to_lowercase());
            let score = if ln.starts_with(q) {
                Some(0)
            } else if ln.contains(q) {
                Some(1)
            } else if subseq(&lr, q) {
                Some(2)
            } else {
                None
            };
            if let Some(s) = score {
                hits.push((s, if is_dir { format!("{r}/") } else { r.clone() }));
            }
            if is_dir && depth < WALK_DEPTH {
                queue.push_back((e.path(), format!("{r}/"), depth + 1));
            }
        }
    }
    hits.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.len().cmp(&b.1.len())).then(a.1.cmp(&b.1)));
    hits.into_iter().map(|h| h.1).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn fixture() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        fs::create_dir_all(d.path().join("src/deep")).unwrap();
        fs::create_dir_all(d.path().join(".git")).unwrap();
        fs::create_dir_all(d.path().join("target")).unwrap();
        fs::write(d.path().join("src/main.rs"), "fn main() {}\n").unwrap();
        fs::write(d.path().join("src/deep/mod.rs"), "x").unwrap();
        fs::write(d.path().join("target/main.o"), "x").unwrap();
        fs::write(d.path().join("Cargo.toml"), "[package]\n").unwrap();
        fs::write(d.path().join(".hidden"), "h").unwrap();
        fs::write(d.path().join("my file.txt"), "spaced").unwrap();
        fs::write(d.path().join("bin.dat"), [1u8, 0, 2]).unwrap();
        d
    }

    #[test]
    fn expand_file_and_keeps_text() {
        let d = fixture();
        let out = expand("look at @src/main.rs, please", d.path());
        assert!(out.starts_with("look at @src/main.rs, please\n\n<file path=\"src/main.rs\">\nfn main() {}\n</file>"));
    }

    #[test]
    fn expand_missing_untouched_and_dedupe() {
        let d = fixture();
        assert_eq!(expand("see @nope.rs and user@example.com", d.path()), "see @nope.rs and user@example.com");
        let out = expand("@Cargo.toml @Cargo.toml", d.path());
        assert_eq!(out.matches("<file path=").count(), 1);
    }

    #[test]
    fn expand_quoted_dir_binary_trailing() {
        let d = fixture();
        let (out, names) = expand_with_list("@\"my file.txt\" @src @bin.dat @Cargo.toml.", d.path());
        assert_eq!(names, ["my file.txt", "src", "bin.dat", "Cargo.toml"]);
        assert!(out.contains("<file path=\"my file.txt\">\nspaced\n</file>"));
        assert!(out.contains("<dir path=\"src\">\ndeep/\nmain.rs\n</dir>"));
        assert!(out.contains("binary file, 3 bytes"));
    }

    #[test]
    fn expand_truncates_big_files() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("big.txt"), "a".repeat(FILE_CAP + 500)).unwrap();
        let out = expand("@big.txt", d.path());
        assert!(out.contains("[truncated: showing first 102400 of 102900 bytes]"));
        assert!(out.len() < FILE_CAP + 400);
    }

    #[test]
    fn expand_absolute() {
        let d = fixture();
        let p = d.path().join("Cargo.toml");
        let out = expand(&format!("@{}", p.display()), &PathBuf::from("/"));
        assert!(out.contains("[package]"));
    }

    #[test]
    fn complete_prefix_and_dirs() {
        let d = fixture();
        assert_eq!(complete("hi @src/ma", d.path()), ["src/main.rs"]);
        assert_eq!(complete("@s", d.path())[0], "src/");
        let all = complete("@", d.path());
        assert!(all.contains(&"src/".to_string()) && all.contains(&"Cargo.toml".to_string()));
        assert!(!all.contains(&".git/".to_string()) && !all.contains(&".hidden".to_string()));
        assert!(complete("@.h", d.path()).contains(&".hidden".to_string()));
        assert!(complete("no tag", d.path()).is_empty());
        assert!(complete("@src/ ", d.path()).is_empty());
    }

    #[test]
    fn complete_fuzzy_and_walk() {
        let d = fixture();
        assert_eq!(complete("@main", d.path()), ["src/main.rs"]);
        assert!(complete("@cgt", d.path()).contains(&"Cargo.toml".to_string()));
        assert!(complete("@mod", d.path()).contains(&"src/deep/mod.rs".to_string()));
    }
}
