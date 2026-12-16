#!/usr/bin/env bash
# Prepare the workspace on first run, make sure a model backend is usable,
# then start slop in TUI mode (or run the given command instead).
set -euo pipefail
cd /home/dev/work

if [ ! -d exercises ]; then
    echo "first run: setting up rustlings exercises in ~/work ..."
    # `rustlings init` creates ./rustlings; flatten it into ~/work
    rm -rf /tmp/rustlings
    (cd /tmp && printf 'y\n' | rustlings init >/dev/null)
    cp -a /tmp/rustlings/. .
    rm -rf /tmp/rustlings
    cp -a /home/dev/seed/rustlings-src ./rustlings-src
    git init -q && git add -A && git -c user.name=dev -c user.email=dev@localhost commit -qm "baseline"
fi

provider="${SLOP_PROVIDER:-}"
if [ -z "$provider" ]; then
    if [ -n "${ANTHROPIC_API_KEY:-}" ]; then provider=anthropic
    elif [ -n "${OPENAI_API_KEY:-}" ]; then provider=openai
    else provider=claude-cli; fi
fi
export SLOP_PROVIDER="$provider"

if [ "$provider" = claude-cli ] && [ -z "${CLAUDE_CODE_OAUTH_TOKEN:-}" ]; then
    if ! claude auth status >/dev/null 2>&1; then
        echo "Claude Code is not logged in inside the container."
        echo "Logging in now (stored in the slop-playground-claude volume)."
        echo "Tip: or run \`claude setup-token\` on the host and pass CLAUDE_CODE_OAUTH_TOKEN."
        claude auth login
    fi
fi

if [ $# -gt 0 ]; then exec "$@"; fi
exec slop
