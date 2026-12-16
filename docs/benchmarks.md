# Benchmarks

`bench/` compares slop with Claude Code on small coding tasks. Both run the same model
through the same official `claude` binary, bare (no user hooks, skills, MCP or
instruction files), so the difference measured is the harness: system prompt, tools
and loop.

## What it measures

`bench/run.sh` runs every task in `bench/tasks/` with the harness named in
`bench/harness` (`claude-code` or `slop`) and the model in `bench/model` (e.g.
`sonnet`). Each task is a directory:

| File | Purpose |
|---|---|
| `prompt.txt` | The task given to the agent |
| `repo/` | Starting code, copied to a fresh git repository in a temp dir |
| `check.py` | Hidden checks, run on the result; never shown to the agent |
| `budget.json` | Optional limits: `max_s` (seconds), `max_uncached` (tokens) |

The harnesses are run as:

```sh
# slop
target/release/slop --bare --provider claude-cli --model <model> -v -p "<prompt>"
# Claude Code
claude -p "<prompt>" --output-format json --model <model> --setting-sources "" \
  --strict-mcp-config --disable-slash-commands --permission-mode bypassPermissions \
  --no-session-persistence
```

The script prints one prova metric line (JSON) per metric:

| Metric | Meaning |
|---|---|
| `tokens_total` | Input + cache write + cache read + output, every model the harness used |
| `tokens_uncached` | Input + cache write + output |
| `tokens_output` | Output tokens |
| `model_calls` | Model calls (slop) or turns (Claude Code) |
| `pass_rate` | Hidden checks passed / total |
| `agent_ms` | Time spent in the agent, summed over tasks |

prova adds `wall_ms`. A per-task line (`# <task>: p/n checks, seconds, usage`) goes to
stderr.

Tasks: `bugfix-stats`, `coupons-shop`, `feature-todo`, `fix-calc`, `implement-lru`,
and the harder multi-file ones `kv-tx` (nested transactions), `csv-report` (RFC 4180
parsing, aggregations, JSON output) and `notes-v2` (storage format migration across
five modules). Each check was validated against a reference solution and the
untouched repository.

## Running it

Build slop first and run from the repository root. You need `python3` and a logged-in
`claude`.

```sh
cargo build --release
printf 'slop\n' > bench/harness          # or claude-code
printf 'sonnet\n' > bench/model
bench/run.sh
```

Options (environment):

| Variable | Effect |
|---|---|
| `BENCH_TASKS="kv-tx csv-report"` | Run only these tasks |
| `BENCH_FAILFAST=1` | Stop at the first task that fails a check or goes over budget, exit 1 |

Budgets: `max_s` (default 900 s when absent) always kills the agent's whole process
group mid-task, and the task is then scored as it stands. `max_uncached` is checked
after the task. A blown budget stops the run only with `BENCH_FAILFAST=1`. Budgets are
about 2x slop's measured numbers per task.

```sh
BENCH_FAILFAST=1 BENCH_TASKS="kv-tx notes-v2" bench/run.sh
```

To see where time goes on one task (per model turn and command):

```sh
bench/trace.sh kv-tx sonnet
```

## As a prova experiment

Claims that slop is better go through `prova exp`, with a frozen protocol and a
verdict. Baseline is HEAD with `claude-code`; the candidate is the working tree with
`bench/harness` set to `slop`:

```sh
prova exp new harness --hypothesis "..." --metric tokens_total --better lower \
  --min-effect 10% --guardrail pass_rate:higher --trials 5 --max-trials 5 \
  --setup "cargo build --release" --change bench/harness --change-only -- bench/run.sh
printf 'slop\n' > bench/harness && prova exp candidate harness --label slop
prova exp run harness --detach && prova exp wait harness --max-wait 1h
prova exp status harness
```

## Results

Same model (sonnet), same 8 tasks (3 of them multi-file), both harnesses bare, scored
by hidden checks the agent never sees. prova experiment `harness4`: 5 + 5 interleaved
trials, rank test, Claude Code as the baseline.

| metric (per trial, 8 tasks) | Claude Code | slop | change [95% CI] |
|---|---|---|---|
| uncached tokens (primary) | 93.4k | 67.4k | **-27.8%** [-38.7%, -14.4%], p=0.008 |
| output tokens | 21.7k | 16.8k | -24.4% [-31.6%, -13.1%] |
| total tokens incl. cache reads | 1.42M | 116.5k | -91.4% [-98.4%, -81.9%] |
| model calls | 38 | 33 | -13.2% [-18.4%, -5.3%] |
| agent time | 150.8 s | 137.1 s | -9.1% [-18.5%, +3.8%] (not significant) |
| hidden checks passed | 100% | 100% | equal |

Time is not significantly different; tokens are. Verdict and every trial:
`prova exp status harness4`, `prova exp export harness4`.

