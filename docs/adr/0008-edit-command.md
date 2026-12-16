# ADR 0008: `slop edit`, a SEARCH/REPLACE edit command

Status: under evaluation (prova experiment `harness3`)

## Context
Benchmarks against Claude Code (bench/, prova experiments `harness`, `harness2`) showed
slop at equal correctness but ~55% slower with ~70% more output tokens. Transcripts showed
the cause: the model rewrote whole files with heredocs where Claude Code's Edit tool sends
only the change. SWE-agent's ACI results also point to the edit interface as a main lever.

## Decision
Keep bash as the only tool, but ship an edit command in the slop binary:
`slop edit FILE` reads SEARCH/REPLACE blocks (the widely known `<<<<<<< SEARCH` /
`=======` / `>>>>>>> REPLACE` format) from stdin. Each SEARCH must match exactly once in
the file as it is when that block applies; otherwise nothing is written and the error
says why. On success it prints the edited regions with line numbers (no re-read step).
Commands get slop's own directory prepended to PATH so `slop edit` / `slop -p` work
without installation. Candidate A's system prompt asks for `slop edit` on existing files.

## Alternative under test: code mode in bash (candidate B)
Phil Schmid's "Code Mode" post (philschmid.de/code-mode) argues custom CLIs make models
over-explore (`--help`) and that the win is fewer, larger steps: coordinated multi-file
changes plus verification in one script. Candidate B keeps only standard tools: the
prompt asks for one `python3 - <<'EOF'` script per change (exact `str.replace` edits with
a uniqueness assert, then the check), never rewriting existing files. The binary keeps
`slop edit` either way; only the prompt differs. The winner decides this ADR.

## Consequences
Edits cost output tokens proportional to the change. The loop stays bash-only.
