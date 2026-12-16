# TUI

This page is the reference for slop's terminal UI: keys, slash commands, `@file`
tags, colors and the status bar.

Run `slop` without `-p` in a terminal. The screen has three parts: the transcript, a
one-line status bar and the input box.

## Keys

| Key | Action |
|---|---|
| Enter | Send (or accept the selected completion when the popup is open) |
| Alt+Enter, Shift+Enter, Ctrl+Enter, Ctrl+J | New line |
| Esc | Interrupt the running model call or command (closes the completion popup first) |
| Ctrl+C | Clear the input; on an empty input press twice within a second to quit |
| Ctrl+D | Quit (on an empty input) |
| Tab | Complete a `/command` or `@path`; accept the selected completion |
| Up / Down | Input history (single-line input); move in the completion popup |
| PgUp / PgDn | Scroll the transcript a page |
| Shift+Up / Shift+Down, mouse wheel | Scroll the transcript |
| Mouse drag | Select transcript text; releasing the button copies it |
| Click a command, long output or hook text | Unfold or fold it |
| Ctrl+O | Unfold or fold all of them |
| Click a URL | Open it in the browser |
| Left / Right, Home / End, Ctrl+A / Ctrl+E | Move the cursor (Home/End and Ctrl+A/E: line start/end) |
| Backspace / Delete | Delete a character |
| Ctrl+W | Delete the word before the cursor |
| Ctrl+U | Delete to the start of the line |

Bracketed paste is supported, so pasting multi-line text does not send it.

Copying uses the terminal's clipboard sequence (OSC 52), so it also works over ssh. Lines
that slop wrapped are copied as one line. The terminal must allow it; in tmux, set
`set -s set-clipboard on`. To select anything else on screen, such as the input box,
hold Shift while dragging: most terminals then use their own selection.

URLs (`http` and `https`) are underlined. A click runs `xdg-open`, or `open` on macOS, on
the machine slop runs on, so over ssh or in a sandbox it may not reach your browser.

Messages sent while the agent is busy are shown as `(queued)` and run when the
current turn ends.

## Slash commands

Type `/` for a menu of the commands; keep typing to filter it. Up and Down select, Enter
runs the selected command, Tab only fills it in, Esc closes the menu. Skills are listed
too, by the start of their name (`/rel` finds `/skill release`), and after `/skill `.

| Command | Action |
|---|---|
| `/help` | Keys and commands |
| `/clear` | Clear the conversation (runs `SessionStart` hooks with source `clear`) |
| `/compact` | Summarise the conversation into a short handoff (see [Sessions](sessions.md#compaction)) |
| `/model` | Show the current model |
| `/model <name>` | Switch model for the rest of the session |
| `/skills` | List discovered skills |
| `/skill <name> [text]` | Send the skill's body, followed by `text`, as your next message |
| `/status` | Session id, model, working directory, socket, busy state, parent and child sessions |
| `/quit`, `/exit` | Quit |

## `@file` tags

Mention a path with `@` to attach it to your message:

```text
explain @src/main.rs and compare it with @"docs/some file.md"
what is in @tests/
```

- `@path` is relative to the working directory; `~/` and absolute paths work too. Quote paths with
  spaces: `@"my file.txt"`.
- A tag must start the message or follow whitespace (so `a@b.com` is not a tag).
- Trailing punctuation (`,.;:!?)`) is ignored when the path without it exists.
- On send, each existing file is appended after your text as
  `<file path="...">...</file>` (first 100 KiB; binary files are noted, not
  included). A directory is attached as a `<dir path="...">` listing (first 200
  entries). Missing paths are left as plain text. The same file is attached once.
- The transcript shows `attached: ...` under your message.

### Completion

While you type an `@partial`, a popup shows matching paths: entries of the named
directory by prefix, then fuzzy matches, then a bounded search of the tree. The
search skips `.git`, `target`, `node_modules`, and hidden files unless the partial
starts with `.`. Tab or Enter accepts, Up and Down select, Esc closes.

## Colors

The TUI uses only the 16 ANSI named colors plus the terminal's default foreground
and background, so your terminal theme decides how it looks. There are no theme
files and no RGB colors.

| Element | Color |
|---|---|
| Your messages | cyan |
| Assistant text | default foreground |
| Commands and bash blocks | yellow |
| Command output, info | dim |
| Errors, non-zero exit codes | red |
| Dot of a command | green: succeeded, red: failed or interrupted |
| Hook output, sub-agent notices | magenta (dim under a command) |
| Success notices (model changed, compacted) | green |

Set `NO_COLOR` to any non-empty value to turn colors off (dim and reverse video stay
for structure):

```sh
NO_COLOR=1 slop
```

## Status bar

```text
 ⠙ working, esc to interrupt | opus | 54.2k tok (41.0k cached) | 6760a1b2c3d4 | /home/me/proj | /run/user/1000/slop/6760a1b2c3d4.sock
```

- spinner and `working, esc to interrupt` while a turn runs
- the model
- tokens used this session: total (input, cache write, cache read and output)
  and, in brackets, how many of them were cache reads. Shown after the first model
  call.
- the session id, the working directory and the control socket path

## Folding

- A command shows as `● Bash(command)`, folded to one line when it is longer
  (`● Bash(cargo build … +3 lines)`), with its output under `⎿`. If a hook rewrote the
  command, this is the one that ran.
- The dot blinks while the command runs, then turns green, or red if it failed, timed
  out, was interrupted or was blocked by a hook. `[exit N]` says the same without color.
- Command output is shortened to 12 lines (`… N more lines`); the model still sees up to
  `output_limit` characters.
- A sub-agent shows as `● Agent(task)` with the same dot: blinking while it runs, then
  green, or red if it failed or was killed. The status bar counts the running ones. The
  answer of a background sub-agent shows as `● Agent result(label)`.
- Text a hook adds, such as `SessionStart` context for the model, folds to one line. The
  model gets all of it. The reason a hook blocked something is always shown whole.
