# Skills

A skill is a directory with a `SKILL.md` file that holds instructions for one kind
of task. This page shows how to write one and where slop looks for them. The format
is the same as Claude Code skills, so existing skills work
([ADR 0002](adr/0002-skills.md)).

## Format

```markdown
---
name: release
description: Cut a release. Use when asked to release, tag or publish a version.
---

# Releasing

1. Run `scripts/check.sh`; stop if it fails.
2. Bump the version in `Cargo.toml` and add a `CHANGELOG.md` entry.
3. `git tag vX.Y.Z` and tell the user to push it.
```

- YAML frontmatter between `---` lines, with `name` and `description`. Quoted values
  and `>` / `|` block values work.
- `name` defaults to the directory name.
- The body is free Markdown. A skill directory may hold other files (scripts,
  references) that the body points to.

## Discovery

Each root is scanned for `<root>/<dir>/SKILL.md` (symlinked directories work). Later
roots override earlier ones with the same name:

1. `~/.claude/skills`
2. `~/.config/slop/skills` (`$XDG_CONFIG_HOME/slop/skills`)
3. `<project>/.claude/skills`
4. `<project>/.slop/skills`

`--bare` disables skills.

## What goes into the prompt

For each skill, only the name, the first 500 characters of the description and the
path of its `SKILL.md` go into the system prompt. This is called progressive
disclosure:

```text
# Skills

Skills are instructions for specific kinds of tasks. When one is relevant to the task,
read its file with `cat <path>` before acting, then follow it.

- release: Cut a release. Use when asked to release, tag or publish a version. (/home/me/proj/.slop/skills/release/SKILL.md)
```

When a skill fits the task, the model reads it with `cat`, like any other file. No
special tool is involved, and an unused skill costs only its one line. Write the
`description` so it says when to use the skill.

## Forcing a skill

In the TUI:

```text
/skills                          list discovered skills
/skill release 1.4.0             send the body of `release`, then "1.4.0", as your message
```

`/skill` inlines the body (without frontmatter) into your next message, so the model
does not have to decide to read it.

## Example: a skill with a script

```text
.slop/skills/db-reset/
├── SKILL.md
└── reset.sh
```

```markdown
---
name: db-reset
description: Reset the local dev database. Use when tests fail with schema or migration errors.
---

Run `bash .slop/skills/db-reset/reset.sh` from the project root, then rerun the failing test.
Never run it against a database URL that is not localhost.
```
