# Slop

We found by <https://thenewstack.io/bash-only-agent-harness/> that min harness that works fully in bash is better. So slop is what we need, should be written in rust and support skills only no mcp, bash can call mcp tools as well, basic as it can be.

## Pre-conditions

Lean first, but feature complete for coding harness.

Do not base on anything out there, build from scract based on foundation papers about harness enginnering.

MUST allow tag files in the chat, have color coding and support the current terminal themes, no separated theme.

## ADR

Create ADRs and use specialized agents to build in parallel.

## Socket

This harness should have a open scoket per session that we can use to control the flow, inject messages, talk with nested agents and so on.

## Models

We must be able to support Claude MAX Plan as I have it here, idk how you will do it, but do it legally, I pay I should be able to use my credits where I need. So basic OpenAPI model proxy support.

## Hooks

We must support Claude hooks by design as they are too important to let it go.

## Testing

Slop should use <https://github.com/fals/prova> from zero and use TUI testing to ensure it works.
