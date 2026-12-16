# Benchmarks

This page gives the results of comparing slop with Claude Code on small coding
tasks, the method, and the commands to rerun it.

## Results

Both harnesses ran the same 8 tasks with the same model (sonnet). Hidden checks,
which the agent never sees, scored the results. Numbers are per run of all 8 tasks.

| Metric | Claude Code | slop | Difference |
|---|---|---|---|
| Uncached tokens | 93.4k | 67.4k | -28% |
| Output tokens | 21.7k | 16.8k | -24% |
| Total tokens, including cache reads | 1.42M | 116.5k | -91% |
| Model calls | 38 | 33 | -13% |
| Time | 151 s | 137 s | about the same |
| Hidden checks passed | 100% | 100% | equal |

Each harness ran the whole set 5 times, alternating with the other. The 95%
confidence interval for the uncached-token difference is -39% to -14%. The time difference is within run-to-run noise.

## Method

Both harnesses use the same model through the same official `claude` binary, and
both run bare: no user hooks, skills, MCP servers or instruction files. What differs
is the harness: its system prompt, tools and loop.

The harnesses are run as:

```sh
# slop
target/release/slop --bare --provider claude-cli --model <model> -v -p "<prompt>"
# Claude Code
claude -p "<prompt>" --output-format json --model <model> --setting-sources "" \
  --strict-mcp-config --disable-slash-commands --permission-mode bypassPermissions \
  --no-session-persistence
```

Each task is a directory in `bench/tasks/`:

| File | Purpose |
|---|---|
| `prompt.txt` | The task given to the agent |
| `repo/` | Starting code, copied to a fresh git repository in a temporary directory |
| `check.py` | The hidden checks, run on the result |
| `budget.json` | Optional limits: `max_s` (seconds), `max_uncached` (tokens) |

The 8 tasks are `bugfix-stats`, `coupons-shop`, `feature-todo`, `fix-calc` and
`implement-lru`, plus three harder multi-file ones:

- `kv-tx`: nested transactions
- `csv-report`: RFC 4180 parsing, aggregations, JSON output
- `notes-v2`: a storage format migration across five modules

Each `check.py` was validated two ways: a reference solution passes every check, and
the untouched repository passes at most one.

## Metrics

`bench/run.sh` prints one JSON line per metric on stdout:

| Metric | Meaning |
|---|---|
| `tokens_uncached` | Input + cache write + output |
| `tokens_output` | Output tokens |
| `tokens_total` | Input + cache write + cache read + output, for every model the harness used |
| `model_calls` | Model calls (slop) or turns as Claude Code reports them |
| `pass_rate` | Hidden checks passed / total |
| `agent_ms` | Time spent in the agent, summed over tasks |

A line per task goes to stderr: `# <task>: p/n checks, seconds, usage`.

## Running it

You need `python3` and a logged-in `claude`. Build slop first and run from the
repository root. `bench/harness` names the harness (`slop` or `claude-code`) and
`bench/model` the model.

```sh
cargo build --release
printf 'slop\n' > bench/harness
printf 'sonnet\n' > bench/model
bench/run.sh
```

Two environment variables change a run:

| Variable | Effect |
|---|---|
| `BENCH_TASKS="kv-tx csv-report"` | Run only these tasks |
| `BENCH_FAILFAST=1` | Stop at the first task that fails a check or goes over budget, and exit 1 |

```sh
BENCH_FAILFAST=1 BENCH_TASKS="kv-tx notes-v2" bench/run.sh
```

Budgets come from the task's `budget.json` and are about twice slop's measured
numbers for that task.

- `max_s` (default 900) is always enforced: the agent's whole process group is
  killed, and the task is scored as it stands.
- `max_uncached` is checked after the task. Going over it only matters with
  `BENCH_FAILFAST=1`.

To see where slop spends time on one task, per model call and command:

```sh
bench/trace.sh kv-tx sonnet
```

## Reproducing the comparison

The comparison above is an experiment in [prova](https://github.com/fals/prova), the
test and experiment runner slop uses. prova runs `bench/run.sh` for both harnesses in
alternating trials and gives a verdict on the difference. The baseline is the
committed tree with `bench/harness` set to `claude-code`; the candidate is the
working tree with it set to `slop`.

```sh
prova exp new harness \
  --hypothesis "slop uses fewer uncached tokens than Claude Code" \
  --metric tokens_uncached --better lower --min-effect 10% \
  --guardrail pass_rate:higher --trials 5 --max-trials 5 \
  --setup "cargo build --release" --change bench/harness --change-only -- bench/run.sh
printf 'slop\n' > bench/harness && prova exp candidate harness --label slop
prova exp run harness --detach && prova exp wait harness --max-wait 1h
prova exp status harness
```

A full run makes 10 passes over the 8 tasks and uses your Claude plan or API credit.
