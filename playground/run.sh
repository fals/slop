#!/usr/bin/env bash
# Build and start the slop playground container in TUI mode.
#   playground/run.sh            start (workspace persists between runs)
#   playground/run.sh --reset    wipe the workspace first
#   playground/run.sh bash       shell instead of slop
# Model access (pick one, passed through from your shell):
#   CLAUDE_CODE_OAUTH_TOKEN  from `claude setup-token` (Max/Pro plan, official client)
#   ANTHROPIC_API_KEY / OPENAI_API_KEY (+ SLOP_BASE_URL) for API backends
#   nothing: log in to Claude Code once inside the container
set -euo pipefail
cd "$(dirname "$0")/.."
engine="${ENGINE:-$(command -v docker || command -v podman)}"
image=slop-playground

if [ "${1:-}" = "--reset" ]; then
    shift
    "$engine" volume rm -f slop-playground-work >/dev/null
fi

"$engine" build -q -t "$image" -f playground/Dockerfile . >/dev/null

envs=()
for v in CLAUDE_CODE_OAUTH_TOKEN ANTHROPIC_API_KEY ANTHROPIC_BASE_URL OPENAI_API_KEY \
         SLOP_PROVIDER SLOP_MODEL SLOP_BASE_URL; do
    [ -n "${!v:-}" ] && envs+=(-e "$v")
done

exec "$engine" run -it --rm --name "slop-playground-$$" \
    -e TERM="${TERM:-xterm-256color}" -e COLORTERM="${COLORTERM:-}" \
    "${envs[@]}" \
    -v slop-playground-work:/home/dev/work \
    -v slop-playground-claude:/home/dev/.claude \
    "$image" "$@"
