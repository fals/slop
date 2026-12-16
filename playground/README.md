# slop playground

A container for trying slop on a real codebase without touching your machine. It
holds slop, the official Claude Code client and
[rustlings](https://github.com/rust-lang/rustlings), the Rust exercises, with the
rustlings source to add features to.

You need `docker` or `podman`. Set `ENGINE=` to choose one. Run from the repository
root:

```sh
playground/run.sh            # build the image, start the slop TUI in ~/work
playground/run.sh --reset    # delete the workspace volume first
playground/run.sh bash       # start a shell instead of slop
```

## Workspace

`~/work` is kept in the `slop-playground-work` volume between runs. It is a git
repository, so `git diff` shows what the agent changed.

| Path | Contents |
|---|---|
| `exercises/` | The rustlings exercises. Check one with `rustlings run intro1`. |
| `solutions/` | Filled in as exercises are solved |
| `rustlings-src/` | The rustlings source, a cargo workspace to change |

`rustlings-src/solutions` holds the official solutions. Tell the agent not to read
them if you want it to solve the exercises itself.

## Model access

Pick one:

1. Claude plan, token from the host: run `claude setup-token`, then
   `CLAUDE_CODE_OAUTH_TOKEN=... playground/run.sh`.
2. Claude plan, login in the container: set nothing. The container runs
   `claude auth login` once and keeps the login in the `slop-playground-claude`
   volume.
3. API key: set `ANTHROPIC_API_KEY`, or `OPENAI_API_KEY` with `SLOP_BASE_URL`.

`ANTHROPIC_BASE_URL`, `SLOP_PROVIDER` and `SLOP_MODEL` are also passed through when
set.

## Things to ask

- "solve the exercises in exercises/00_intro and 01_variables, run rustlings to check each"
- "in rustlings-src, add a `rustlings stats` command that prints solved/total; add a test"
- "explain @exercises/06_move_semantics/move_semantics1.rs"
