# slop vs Claude Code benchmark

This directory holds the benchmark that compares slop with Claude Code on 8 small
coding tasks. Results, method and every option are in
[docs/benchmarks.md](../docs/benchmarks.md).

| Path | Contents |
|---|---|
| `run.sh` | Runs every task with one harness and prints the metrics as JSON lines |
| `trace.sh` | Shows where slop spends time on one task |
| `harness` | The harness to run: `slop` or `claude-code` |
| `model` | The model, for example `sonnet` |
| `tasks/<task>/` | `prompt.txt`, the starting `repo/`, the hidden `check.py`, an optional `budget.json` |

Run it from the repository root. You need `python3` and a logged-in `claude`.

```sh
cargo build --release
printf 'slop\n' > bench/harness
printf 'sonnet\n' > bench/model
bench/run.sh
```
