"""PreToolUse hook: tests run through prova (AGENTS.md), never bare cargo.

`prova guard` blocks only the exact commands of the suites in prova.toml, so a plain
`cargo test` passes it. Exit 2 blocks the command and shows stderr to the model.
"""
import json
import re
import sys

command = json.load(sys.stdin).get("tool_input", {}).get("command", "")
# the body of a heredoc is data (a file, a commit message), not a command
command = re.sub(r"<<-?\s*(['\"]?)(\w+)\1(.*?)\n.*?^\s*\2$", r"\3", command, flags=re.S | re.M)
BARE = r"""(?:^|[;&|(]|\b(?:then|do|else)\b)\s*      # where a command starts
           (?:\w+=\S*\s+|(?:env|time|exec)\s+|timeout\s+\S+\s+)*
           cargo\s+(?:\+\S+\s+)?(?:test|t|nextest\s+(?:run|r))(?![\w-])"""
if re.search(BARE, command, re.M | re.X):
    print("Tests run through prova, not cargo (AGENTS.md): `prova run <unit|e2e|default> --until done`, "
          "one test: `prova run <suite> --select <name>`.", file=sys.stderr)
    sys.exit(2)
