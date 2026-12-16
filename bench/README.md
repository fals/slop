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
