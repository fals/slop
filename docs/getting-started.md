# Getting started

## Requirements

- Linux or macOS (slop uses Unix sockets and process groups), `bash` on `PATH`.
- A Rust toolchain to build (edition 2024, so a recent stable `cargo`).
- A model backend. The simplest one for a Claude Pro/Max plan is the official
  `claude` binary, logged in. See [Providers](providers.md).
- `python3` is recommended: the agent is told to edit files with
  `python3 - <<'EOF'` scripts.

## Install

```sh
git clone <this repository> slop && cd slop
cargo install --path .          # installs `slop` into ~/.cargo/bin
```

Or build without installing:

```sh
cargo build --release           # binary at target/release/slop
```

Check it:

```sh
slop --version
slop --help
```

## First run

With no API keys in the environment slop uses the `claude-cli` provider, which runs
the official `claude` binary under your own login:

```sh
claude auth login               # once, if Claude Code is not logged in yet
cd your-project
slop                            # interactive TUI
```

Type a task and press Enter. Type `/help` for keys and commands, and `@path` to
attach a file (Tab completes). See [TUI](tui.md).

## TUI vs headless

| Mode | Start | Output |
|---|---|---|
| TUI | `slop` | Full-screen chat in the terminal |
| Headless | `slop -p "task"` or `echo task \| slop` | Final answer on stdout; with `-v`, commands, output, hook messages and token usage on stderr |

```sh
slop -p "fix the failing test"
slop -v -p "add a --json flag to the CLI and a test for it"
echo "summarise what src/ does" | slop           # prompt from stdin
```

Notes:

- Headless mode runs one user turn and exits. Exit code 0 on success, 1 if the turn
  ended in an error (model error, step limit reached).
- When stdin is not a terminal and `-p` is not given, the whole of stdin is the
  prompt (with `-p`, stdin is ignored). To pass data and an instruction, put both in
  the prompt, for example `slop -p "review this diff: $(git diff)"`.
- `-p` also takes `--print` as its long name; `-v` is `--verbose`.
- With `-v` the last stderr line is `usage: {"input":..,"cache_write":..,"cache_read":..,"output":..,"calls":..}`.

Every session, TUI or headless, has a control socket. See
[Control socket](control-socket.md).

## The playground container

`playground/` builds a container with slop, the official Claude Code client and
[rustlings](https://github.com/rust-lang/rustlings), so you can try slop on a real
codebase without touching your own. It needs `docker` or `podman` (override with
`ENGINE=`).

```sh
playground/run.sh            # build the image, start the slop TUI in ~/work
playground/run.sh --reset    # wipe the workspace volume first
playground/run.sh bash       # a shell instead of slop
```

- The workspace `~/work` persists in the `slop-playground-work` volume and is a git
  repository, so `git diff` shows what the agent changed.
- Model access, for a Claude plan: run `claude setup-token` on the host and start
  with `CLAUDE_CODE_OAUTH_TOKEN=... playground/run.sh`; or set nothing and the
  container runs `claude auth login` once (kept in the `slop-playground-claude`
  volume).
- `ANTHROPIC_API_KEY`, `ANTHROPIC_BASE_URL`, `OPENAI_API_KEY`, `SLOP_PROVIDER`,
  `SLOP_MODEL` and `SLOP_BASE_URL` are passed through when set.

Things to ask in the playground:

- "solve the exercises in exercises/00_intro and 01_variables, run rustlings to check each"
- "in rustlings-src, add a `rustlings stats` command that prints solved/total; add a test"
- "explain @exercises/06_move_semantics/move_semantics1.rs"

`rustlings-src/solutions` holds the official solutions; tell the agent not to read
them if you want honest solving.

## Next

- [Providers](providers.md) to use an API key or a local model.
- [Configuration](configuration.md) for defaults per user or project.
