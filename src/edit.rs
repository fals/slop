//! `slop edit FILE`: apply SEARCH/REPLACE blocks read from stdin (ADR 0008).
//!
//! ```text
//! <<<<<<< SEARCH
//! exact old text
//! =======
//! new text
//! >>>>>>> REPLACE
//! ```
//!
//! Every SEARCH must match exactly once in the file as it stands when that
//! block is applied; otherwise nothing is written. On success the edited
//! regions are printed with line numbers so the agent need not re-read.
use anyhow::{Context, Result, bail};
use std::io::Read;

const SEARCH: &str = "<<<<<<< SEARCH";
const DIVIDER: &str = "=======";
const REPLACE: &str = ">>>>>>> REPLACE";
/// Lines of context shown around each edit.
const CONTEXT: usize = 3;

#[derive(Debug, PartialEq)]
pub struct Block {
    pub search: String,
    pub replace: String,
}

pub fn parse(input: &str) -> Result<Vec<Block>> {
    let mut blocks = Vec::new();
    let mut lines = input.lines().enumerate();
    while let Some((_, line)) = lines.next() {
        if line.trim_end() != SEARCH {
            continue;
        }
        let (mut search, mut replace) = (Vec::new(), Vec::new());
        let mut in_replace = false;
        let mut closed = false;
        for (n, l) in lines.by_ref() {
            match l.trim_end() {
                DIVIDER if !in_replace => in_replace = true,
                REPLACE if in_replace => {
                    closed = true;
                    break;
                }
                SEARCH => bail!("line {}: new SEARCH before the previous block's REPLACE", n + 1),
                _ if in_replace => replace.push(l),
                _ => search.push(l),
            }
        }
        if !closed {
            bail!("unterminated block: expected `{DIVIDER}` then `{REPLACE}`");
        }
        blocks.push(Block { search: search.join("\n"), replace: replace.join("\n") });
    }
    if blocks.is_empty() {
        bail!("no `{SEARCH}` / `{DIVIDER}` / `{REPLACE}` block on stdin");
    }
    Ok(blocks)
}

/// Apply all blocks to `text`. Returns the new text and, per block, the
/// byte offset where its replacement starts and its length.
pub fn apply(text: &str, blocks: &[Block]) -> Result<(String, Vec<(usize, usize)>)> {
    let mut out = text.to_string();
    let mut spots: Vec<(usize, usize)> = Vec::new();
    for (i, b) in blocks.iter().enumerate() {
        if b.search.is_empty() {
            bail!("block {}: SEARCH is empty (write new files with a heredoc)", i + 1);
        }
        let hits: Vec<usize> = out.match_indices(&b.search).map(|(p, _)| p).collect();
        let at = match hits.as_slice() {
            [one] => *one,
            [] => bail!("block {}: SEARCH text not found (it must match the file exactly, including indentation)", i + 1),
            many => bail!("block {}: SEARCH text matches {} times; include more surrounding lines", i + 1, many.len()),
        };
        out.replace_range(at..at + b.search.len(), &b.replace);
        let delta = b.replace.len() as isize - b.search.len() as isize;
        for s in spots.iter_mut().filter(|s| s.0 > at) {
            s.0 = (s.0 as isize + delta) as usize;
        }
        spots.push((at, b.replace.len()));
    }
    Ok((out, spots))
}

/// Numbered lines around each edited region.
pub fn excerpt(text: &str, spots: &[(usize, usize)]) -> String {
    let line_of = |byte: usize| text[..byte.min(text.len())].matches('\n').count();
    let lines: Vec<&str> = text.lines().collect();
    let mut ranges: Vec<(usize, usize)> = spots
        .iter()
        .map(|&(at, len)| {
            let (a, b) = (line_of(at), line_of(at + len));
            (a.saturating_sub(CONTEXT), (b + CONTEXT).min(lines.len().saturating_sub(1)))
        })
        .collect();
    ranges.sort();
    let mut merged: Vec<(usize, usize)> = Vec::new();
    for r in ranges {
        match merged.last_mut() {
            Some(last) if r.0 <= last.1 + 1 => last.1 = last.1.max(r.1),
            _ => merged.push(r),
        }
    }
    let mut s = String::new();
    for (i, (a, b)) in merged.iter().enumerate() {
        if i > 0 {
            s.push_str("...\n");
        }
        for n in *a..=*b {
            if let Some(l) = lines.get(n) {
                s.push_str(&format!("{:>5}  {l}\n", n + 1));
            }
        }
    }
    s
}

pub fn run(args: &[String]) -> Result<()> {
    let [path] = args else { bail!("usage: slop edit FILE  (SEARCH/REPLACE blocks on stdin)") };
    let mut input = String::new();
    std::io::stdin().read_to_string(&mut input).context("reading stdin")?;
    let text = std::fs::read_to_string(path).with_context(|| format!("reading {path}"))?;
    let blocks = parse(&input)?;
    let (new, spots) = apply(&text, &blocks)?;
    std::fs::write(path, &new).with_context(|| format!("writing {path}"))?;
    print!("edited {path} ({} block{}):\n{}", blocks.len(), if blocks.len() == 1 { "" } else { "s" }, excerpt(&new, &spots));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blk(s: &str, r: &str) -> String {
        format!("{SEARCH}\n{s}\n{DIVIDER}\n{r}\n{REPLACE}\n")
    }

    #[test]
    fn parses_several_blocks_and_ignores_surrounding_text() {
        let input = format!("note\n{}{}", blk("a\nb", "c"), blk("x", ""));
        let b = parse(&input).unwrap();
        assert_eq!(b, vec![Block { search: "a\nb".into(), replace: "c".into() }, Block { search: "x".into(), replace: "".into() }]);
        assert!(parse("nothing").is_err());
        assert!(parse(&format!("{SEARCH}\na\n{DIVIDER}\nb\n")).is_err());
    }

    #[test]
    fn applies_in_order_and_requires_unique_match() {
        let text = "fn a() {\n    1\n}\nfn b() {\n    2\n}\n";
        let (out, spots) = apply(text, &parse(&(blk("    1", "    10") + &blk("    2", "    20\n    21"))).unwrap()).unwrap();
        assert_eq!(out, "fn a() {\n    10\n}\nfn b() {\n    20\n    21\n}\n");
        assert_eq!(spots.len(), 2);
        let e = apply("x\nx\n", &parse(&blk("x", "y")).unwrap()).unwrap_err().to_string();
        assert!(e.contains("2 times"), "{e}");
        let e = apply("abc", &parse(&blk("zzz", "y")).unwrap()).unwrap_err().to_string();
        assert!(e.contains("not found"), "{e}");
    }

    #[test]
    fn failed_block_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("f.txt");
        std::fs::write(&p, "one\ntwo\n").unwrap();
        let blocks = parse(&(blk("one", "1") + &blk("missing", "x"))).unwrap();
        assert!(apply(&std::fs::read_to_string(&p).unwrap(), &blocks).is_err());
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "one\ntwo\n");
    }

    #[test]
    fn excerpt_numbers_lines_around_edits() {
        let text: String = (1..=20).map(|i| format!("l{i}\n")).collect();
        let (out, spots) = apply(&text, &parse(&blk("l10", "TEN")).unwrap()).unwrap();
        let e = excerpt(&out, &spots);
        assert!(e.contains("   10  TEN"), "{e}");
        assert!(e.contains("    7  l7") && e.contains("   13  l13") && !e.contains("l6\n"), "{e}");
    }
}
