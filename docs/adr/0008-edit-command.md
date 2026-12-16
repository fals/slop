# ADR 0008: How the agent edits files, and stopping at the first command

Status: accepted

## Context
Benchmarks against Claude Code (`bench/`, prova experiments `harness`, `harness2`,
`harness3`; same model via the same `claude` binary, hidden-check scoring) showed slop at
equal correctness but 50-55% slower with 50-70% more output tokens.

## Options measured
- A: a custom `slop edit FILE` command (SEARCH/REPLACE blocks). Discarded in `harness3`:
  no speed gain shown (CI -10%..+51%) and lower pass rate. It is also against the
  bash-only spirit: philschmid.de/code-mode notes models over-explore custom CLIs.
- B: code mode in bash, standard tools only: one `python3 - <<'EOF'` script per change
  (exact `str.replace` with a uniqueness assert, then the check), never rewriting
  existing files, terse replies. Kept.

## What actually made slop fast (bench/trace.sh)
Traces showed command time negligible and the loss in the model's action format:
1. The model often wraps a correct command in Claude-style tool-call XML
   (`<invoke name="bash"><parameter name="command">`, `<parameter name="bash">`).
   Rejecting it cost a fully regenerated script. Such commands now run as the same text
   action; stray closing tags in fenced commands are stripped.
2. With no tool-call stop, the model keeps generating after its command: it imagines
   output and issues more calls (27k chars / 117 s in one reply). Generation now stops
   at the end of the first complete action and the reply is kept up to there (HTTP:
   drop the stream; claude-cli: stream-json interrupt, process survives).
Result (5 tasks, sonnet): slop 72-75 s, 100% hidden checks, 18-20 calls, against Claude
Code 75-84 s, 100%, 22-23 calls.

## Token accounting
After an interrupt Claude Code's `result.usage` is all zeros; its `modelUsage` (session
running totals per model) still counts every billed token, including output generated
before the cut. claude-cli turn usage is therefore the change in `modelUsage` since the
previous turn: exact, and the same field the benchmark reads for Claude Code. On HTTP
backends a cut stream never delivers the final usage chunk; output is then estimated at
~4 chars/token.

Measured (5 tasks, sonnet, slop 2 runs vs Claude Code baseline): total tokens 54-64k vs
718-810k (-92%), uncached 31-35k vs 50-54k (-35..-40%), output 7.2-8.5k vs 10.5-12.5k
(-30%), time 63-72 s vs 75-84 s, 100% hidden checks on both.
