# ADR 0002: Skills as files, progressive disclosure

Status: accepted

## Decision
A skill is a directory with `SKILL.md` (YAML frontmatter `name`, `description`).
Discovery roots, later overriding earlier by name:
`~/.claude/skills`, `~/.config/slop/skills`, `<project>/.claude/skills`, `<project>/.slop/skills`.
Only name + description + path go in the system prompt. The model reads the body
with `cat` when relevant (bash-only, no special tool). The user can force one with
`/skill <name>` which inlines the body into the next message.

## Consequences
Compatible with existing Claude Code skills; zero runtime cost for unused skills.
