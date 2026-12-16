# FAQ

Short answers to questions new users ask, each with a link to the full page.

## Is bash really the only tool?

Yes. The model's only action is a fenced bash block that slop runs. There are no
read, edit, search or web tools and no provider tool-calling API. Files are read
with `cat`/`sed -n`/`grep`, edited with `python3` heredocs, and anything else
(git, test runners, `curl`, sub-agents with `slop -p`) is a command.
See [How it works](how-it-works.md).

## Why no MCP?

Every tool adds to the prompt and gives the model another way to choose wrong, so
the core has one tool and no MCP client. You can still reach an MCP server from bash
with any MCP command-line client, and a [skill](skills.md) can tell the model how to
use it. See [Philosophy](philosophy.md).

## How does slop use my Claude subscription?

Only through the official `claude` binary (Claude Code). The `claude-cli` provider
starts `claude` and talks to it over stdin and stdout. Claude Code handles login and
billing itself, as it does when you run it directly. slop never reads, copies or
replays Claude Code's credentials or OAuth tokens. See [Providers](providers.md#claude-cli-your-claude-promax-plan).

## How do I talk to a running session?

Through its control socket:

```sh
slop ctl list
slop ctl <id> inject "also run the linter"
slop ctl <id> interrupt
slop ctl <id> subscribe
```

See [Control socket](control-socket.md).

## Do my Claude Code hooks and skills work?

Yes. slop reads hooks from the same `settings.json` files and skills from the same
`skills/` directories. Use `--bare` to turn both off. See [Hooks](hooks.md) and
[Skills](skills.md).

## Can I use a local model?

Yes, through any OpenAI-compatible server. With Ollama:

```sh
slop --provider openai --base-url http://localhost:11434 --model qwen2.5-coder
```

See [Providers](providers.md#ollama-local).

## Why does `cd` not stick?

Every command runs in a fresh `bash -c` in the session's working directory. The
model is told to chain with `&&` or use absolute paths.

## Does slop ask before running commands?

No. There are no permission prompts. Use a `PreToolUse` [hook](hooks.md) to block or
rewrite commands, and run slop in a container such as the
[playground](../playground/README.md) when you want isolation.

## Where are my sessions stored?

In `~/.local/share/slop/sessions/<id>.jsonl`. Resume with `slop --continue` or
`slop --resume <id>`. See [Sessions](sessions.md).
