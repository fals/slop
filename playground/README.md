# slop playground

A container for trying slop on a real codebase: [rustlings](https://github.com/rust-lang/rustlings)
(the official Rust exercises) plus rustlings' own source to add features to.

```sh
playground/run.sh            # build image, start slop TUI in ~/work
playground/run.sh --reset    # fresh workspace
playground/run.sh bash       # shell instead of slop
```

Workspace (`~/work`, persisted in the `slop-playground-work` volume, git-initialised
so you can `git diff` what the agent did):
- `exercises/` rustlings exercises; check one with `rustlings run intro1`
- `solutions/` filled in as exercises are solved
- `rustlings-src/` the rustlings project source (cargo workspace) to change

Model access, in order of preference for a Claude plan:
1. `claude setup-token` on the host, then `CLAUDE_CODE_OAUTH_TOKEN=... playground/run.sh`
2. nothing set: the container runs `claude auth login` once (kept in the `slop-playground-claude` volume)
3. `ANTHROPIC_API_KEY`, or `OPENAI_API_KEY` + `SLOP_BASE_URL`, are passed through

Things to ask:
- "solve the exercises in exercises/00_intro and 01_variables, run rustlings to check each"
- "in rustlings-src, add a `rustlings stats` command that prints solved/total; add a test"
- "explain @exercises/06_move_semantics/move_semantics1.rs"

Note: `rustlings-src/solutions` holds the official solutions; tell the agent not to read them
if you want it to solve the exercises honestly.
