# Sandbox with nono

This page shows how to run slop inside a [nono](https://nono.sh) sandbox, so the
commands the model writes can change your project and nothing else.

slop runs bash with your permissions and does not ask first. slop does not build its
own sandbox: nono enforces one in the kernel (Landlock on Linux 5.13+, Seatbelt on
macOS), and every command slop runs inherits it. slop ships two nono profiles and a
wrapper, `slop-nono`.

[![Security model: slop and every command it runs inside the nono sandbox, network through the nono proxy](../assets/diagrams/security-nono.svg)](../assets/diagrams/security-nono.svg)

## What the sandbox allows

| Access | Allowed |
|---|---|
| Your project (current directory) | read and write |
| slop's transcripts, config and control socket | read and write (paths computed as slop does) |
| `~/.claude/settings.json`, `~/.claude/skills` | read (hooks and skills) |
| `~/.ssh`, `~/.aws`, `~/.gnupg`, `~/.kube`, `~/.docker`, `~/.netrc`, `~/.git-credentials`, keychains, browser data, shell history and shell configs | denied (nono's `default` profile) |
| The rest of your home directory | not reachable |
| Network, API providers | through nono's proxy with its `developer` allowlist (LLM APIs, package registries, git hosts) |
| Network, claude-cli | as nono's Claude Code profile allows |

Nested agents (`slop -p` run from bash) and `slop ctl` work inside the sandbox.

## Install

1. Install nono ([all options](https://nono.sh/docs/cli/getting_started/installation)):

   ```sh
   brew install nono            # macOS or Linux
   # or: curl -fsSL https://nono.sh/install.sh | sh
   ```

2. `slop-nono` comes with slop: [install.sh](../install.sh) puts it next to `slop`, and
   the profiles in `~/.local/share/slop/nono/`. From a checkout, use `nono/slop-nono`.

## Run

```sh
cd your-project
slop-nono                     # TUI, sandboxed
slop-nono -p "fix the failing test"
```

Every argument goes to slop. The wrapper picks the profile the way slop picks its
provider:

| Profile | When | What it adds |
|---|---|---|
| `slop-claude` | no API key set: the claude-cli provider | nono's Claude Code profile (`nolabs-ai/claude`): your Claude login, `~/.claude`, `~/.claude.json`, its cache. The wrapper runs `nono pull nolabs-ai/claude` the first time. |
| `slop` | `ANTHROPIC_API_KEY`, `ANTHROPIC_AUTH_TOKEN`, `ANTHROPIC_BASE_URL` or `OPENAI_API_KEY` set | nothing beyond the table above |

Choose one explicitly with `SLOP_NONO_PROFILE=slop`, `SLOP_NONO_PROFILE=slop-claude` or
`SLOP_NONO_PROFILE=/path/to/profile.json`.

## Extra access

Pass `nono run` flags in `SLOP_NONO_ARGS`:

```sh
# a local model server (Ollama)
SLOP_NONO_ARGS="--allow-connect-port 11434" \
  slop-nono --provider openai --base-url http://localhost:11434 --model qwen2.5-coder

# your own proxy or another API host
SLOP_NONO_ARGS="--allow-domain llm.example.com" slop-nono

# read a directory outside the project
SLOP_NONO_ARGS="--read $HOME/docs" slop-nono
```

To see why something was denied, run `nono why --path <path> --op read` (or
`--host <host> --port <port>`). Add `--dry-run` to `SLOP_NONO_ARGS` to print the
capabilities without running anything.

## Keep API keys out of the sandbox

With an API provider, the key is in slop's environment, so a command the model runs
can read it. nono's credential proxy keeps the real key outside: the sandbox gets a
placeholder token, and the proxy adds the key to requests. Store the key once (see
[credential injection](https://nono.sh/docs/cli/features/credential-injection)), then:

```sh
SLOP_NONO_PROFILE=slop SLOP_NONO_ARGS="--credential anthropic" slop-nono --provider anthropic
```

nono then sets `ANTHROPIC_BASE_URL` to its local proxy, and slop uses it.

## Limits

- nono restricts files, network and sockets. It does not limit CPU or disk use, and it
  cannot stop misuse of anything you allowed, such as deleting files in the project.
  Commit or stash your work first.
- Grants for paths that do not exist are dropped. The wrapper creates slop's own
  directories first; create any other directory before granting it.
- On Linux, filtering network by port needs kernel 6.7+; DNS is not filtered.
- nono's own [limitations](https://nono.sh/docs) apply.
