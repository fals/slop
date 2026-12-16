# slop vs Claude Code benchmark

`bench/run.sh` runs every task in `bench/tasks/` with the harness named in
`bench/harness` (`claude-code` or `slop`) and the model in `bench/model`, then scores
each workspace with the task's hidden `check.py` (never shown to the agent).

Both harnesses run bare (no user hooks, skills, MCP or instruction files) and use
the same model through the same official `claude` binary, so the difference measured
is the harness: system prompt, tools, loop.

Metrics (prova JSON lines): `tokens_total` (input + cache write + cache read + output,
every model Claude Code used), `tokens_uncached`, `tokens_output`, `model_calls`,
`pass_rate` (hidden checks passed / total), `agent_ms`, plus prova's `wall_ms`.

Experiment (baseline = HEAD with `claude-code`; candidate = the working tree with
`bench/harness` set to `slop`):

```sh
prova exp new harness --hypothesis "..." --metric tokens_total --better lower \
  --min-effect 10% --guardrail pass_rate:higher --trials 5 --max-trials 5 \
  --setup "cargo build --release" --change bench/harness --change-only -- bench/run.sh
printf 'slop\n' > bench/harness && prova exp candidate harness --label slop
prova exp run harness --detach && prova exp wait harness --max-wait 1h
```

## Fail fast

`BENCH_FAILFAST=1 bench/run.sh` stops at the first task that fails a hidden check or
goes over its budget in `bench/tasks/<task>/budget.json` (`max_s`, `max_uncached`),
and exits 1. `max_s` also kills the agent (its whole process group) mid-task, so a
run that is already off costs at most `max_s`. Budgets are about 2x slop's measured
per-task numbers.

Harder tasks (multi-file, spec-heavy): `kv-tx` (nested transactions), `csv-report`
(RFC 4180 parsing, aggregations, json output), `notes-v2` (storage format migration
across five modules). Each check was validated against a reference solution (full
score) and the untouched repo (0-1 checks).
