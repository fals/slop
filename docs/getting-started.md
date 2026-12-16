# Getting started

This page takes you from installing slop to a first task, in the TUI or headless.

## Requirements

- Linux or macOS, with `bash` on `PATH`. slop uses Unix sockets and process groups.
- To build from source only: a recent stable Rust toolchain (edition 2024).
- A model backend. With a Claude Pro or Max plan, the simplest is the official
  `claude` binary, logged in. For API keys and local models see
  [Providers](providers.md).
- `python3`, recommended: the agent is told to edit files with `python3 - <<'EOF'`
  scripts.

## Install

Linux (x86_64, aarch64) and macOS (Apple silicon, Intel):

```sh
curl -fsSL https://raw.githubusercontent.com/fals/slop/main/install.sh | sh
```

The script downloads the release tarball for your platform, checks its SHA-256
checksum, and installs:

- `slop` into `~/.local/bin`;
- `slop-nono`, the launcher for the [nono sandbox](sandbox.md), next to it, and its
  profiles into `~/.local/share/slop/nono`.

It ends with what is left to do: a `PATH` line when the directory is not on it, and a
note when no `claude` binary or API key is found.

| Variable | Default | Effect |
|---|---|---|
| `SLOP_VERSION` | the latest release | a tag to install, such as `v0.1.0` |
| `SLOP_INSTALL_DIR` | `~/.local/bin` | where `slop` and `slop-nono` go |
| `SLOP_DOWNLOAD_URL` | GitHub releases | a mirror that serves the same tarballs |

The Linux binaries are static (musl), so they run on any distribution. The
[releases page](https://github.com/fals/slop/releases) has every tarball and its
`.sha256` file.

### Docker

The image `ghcr.io/fals/slop` (amd64 and arm64) holds only the static binary. slop
runs `bash`, so copy it into an image that has it:

```dockerfile
COPY --from=ghcr.io/fals/slop:v0.2.0 /slop /usr/local/bin/slop
```

### From source

```sh
cargo install --git https://github.com/fals/slop      # into ~/.cargo/bin
```

Or from a clone: `cargo install --path .`, or `cargo build --release` for a binary at
`target/release/slop`.

Check it:

```sh
slop --version
slop --help
```

## First run

With no API keys in the environment, slop uses the `claude-cli` provider, which runs
the official `claude` binary under your own login:

```sh
claude auth login               # once, if Claude Code is not logged in yet
cd your-project
slop                            # interactive TUI
```

Type a task and press Enter. `/help` lists keys and commands. `@path` attaches a
file, and Tab completes the path. See [TUI](tui.md).

slop runs the model's commands without asking. Read [SECURITY.md](../SECURITY.md)
before pointing it at a directory you care about, or start in the
[playground container](../playground/README.md).

## TUI and headless mode

| Mode | Start with | Output |
|---|---|---|
| TUI | `slop` | Full-screen chat in the terminal |
| Headless | `slop -p "task"` or `echo task \| slop` | The final answer on stdout |

```sh
slop -p "fix the failing test"
slop -v -p "add a --json flag to the CLI and a test for it"
echo "summarise what src/ does" | slop           # prompt from stdin
```

In headless mode:

- slop runs one turn and exits. The final answer is all of stdout.
- The exit code is 0 on success, 1 if the turn ended in an error (a model error or
  the step limit), and 2 for a usage error (an unknown or missing argument). The
  usage error names the slop command for what was asked: `slop list` points to
  `slop ctl list`, `slop fix the tests` to `slop -p "<task>"`.
- When the turn fails, stdout is empty, the error is on stderr, and the last stderr
  line is the command that resumes the kept transcript:
  `next: slop --resume <id> -p "<what to do now>"`.
- `-v` (`--verbose`) prints commands, their output, hook messages and token usage
  on stderr. On success the last stderr line is
  `usage: {"input":..,"cache_write":..,"cache_read":..,"output":..,"calls":..}`.
- `-p` is also `--print`. When `-p` is not given and stdin is not a terminal, all of
  stdin is the prompt. With `-p`, stdin is ignored, so put data and the instruction
  in one prompt: `slop -p "review this diff: $(git diff)"`.

Every session, TUI or headless, has a [control socket](control-socket.md) that other
programs can use to send it messages and watch it work.

## Next

- [Providers](providers.md) to use an API key or a local model.
- [Configuration](configuration.md) for defaults per user or project.
- [Hooks](hooks.md) to block or rewrite commands.
