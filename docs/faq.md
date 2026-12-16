# FAQ

### Is it really bash-only?

Yes. The model's only action is a fenced bash block that slop runs. There are no
read, edit, search or web tools and no provider tool-calling API. Files are read
with `cat`/`sed -n`/`grep`, edited with `python3` heredocs, and anything else
(git, test runners, `curl`, sub-agents with `slop -p`) is a command.
See [How it works](how-it-works.md).

### Why no MCP?

MCP is not built into the core on purpose: one tool keeps the harness small, the same
across models, and easy to test. MCP servers are still reachable from bash through any
MCP command-line client, and a [skill](skills.md) can tell the model how to use one.

### Is using my Claude subscription allowed?

Yes. The `claude-cli` provider drives the official `claude` binary (Claude Code),
which handles login and billing itself, exactly as when you run it. slop never reads,
copies or replays Claude Code's credentials or OAuth tokens; it only starts `claude`
and talks to it over stdin/stdout. See [Providers](providers.md#claude-cli-your-claude-promax-plan).

### How do I talk to a running session?

Through its control socket:

```sh
slop ctl list
slop ctl <id> inject "also run the linter"
slop ctl <id> interrupt
slop ctl <id> subscribe
```

See [Control socket](control-socket.md).

### Do my Claude Code hooks and skills work?

Yes. slop reads hooks from the same `settings.json` files and skills from the same
`skills/` directories. Use `--bare` to turn both off. See [Hooks](hooks.md) and
[Skills](skills.md).

### Can I use a local model?

Yes, through any OpenAI-compatible server, e.g. Ollama:
`slop --provider openai --base-url http://localhost:11434 --model qwen2.5-coder`.

### Why does `cd` not stick?

Every command is a fresh `bash -c` in the session cwd. The model is told to chain with
`&&` or use absolute paths.

### Does slop ask before running commands?

No. There are no permission prompts. Use a `PreToolUse` [hook](hooks.md) to block or
rewrite commands, and run slop in a container (see the
[playground](getting-started.md#the-playground-container)) when you want isolation.

### Where are my conversations?

In `~/.local/share/slop/sessions/<id>.jsonl`. Resume with `slop --continue` or
`slop --resume <id>`. See [Sessions](sessions.md).
