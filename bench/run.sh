#!/usr/bin/env bash
# Benchmark workload for `prova exp`: runs every task in bench/tasks with the
# harness named in bench/harness (claude-code | slop) and the model in
# bench/model, then prints prova metric lines (JSON).
# Run from the repository root (slop must be built: target/release/slop).
set -uo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
harness="$(tr -d '[:space:]' < "$root/bench/harness")"
model="$(tr -d '[:space:]' < "$root/bench/model")"
only="${BENCH_TASKS:-}"   # optional: space-separated task names
exec python3 - "$root" "$harness" "$model" "$only" <<'PY'
import json, os, shutil, subprocess, sys, tempfile, time
root, harness, model, only = sys.argv[1:5]
tasks_dir = os.path.join(root, "bench", "tasks")
tasks = sorted(only.split()) if only else sorted(os.listdir(tasks_dir))
tot = {"input": 0, "cache_write": 0, "cache_read": 0, "output": 0, "calls": 0}
passed = checks = 0
agent_ms = 0.0
for t in tasks:
    src = os.path.join(tasks_dir, t)
    prompt = open(os.path.join(src, "prompt.txt")).read().strip()
    work = tempfile.mkdtemp(prefix=f"bench-{t}-")
    shutil.copytree(os.path.join(src, "repo"), work, dirs_exist_ok=True)
    subprocess.run("git init -q && git add -A && git -c user.name=b -c user.email=b@b commit -qm init",
                   shell=True, cwd=work, check=True)
    if harness == "claude-code":
        cmd = ["claude", "-p", prompt, "--output-format", "json", "--model", model,
               "--setting-sources", "", "--strict-mcp-config", "--disable-slash-commands",
               "--permission-mode", "bypassPermissions", "--no-session-persistence"]
    elif harness == "slop":
        cmd = [os.path.join(root, "target/release/slop"), "--bare", "--provider", "claude-cli",
               "--model", model, "-v", "-p", prompt]
    else:
        sys.exit(f"unknown harness {harness}")
    start = time.monotonic()
    try:
        r = subprocess.run(cmd, cwd=work, capture_output=True, text=True, timeout=900,
                           stdin=subprocess.DEVNULL)
        out, err = r.stdout, r.stderr
    except subprocess.TimeoutExpired as e:
        out, err = (e.stdout or b"").decode(), (e.stderr or b"").decode()
    ms = (time.monotonic() - start) * 1000
    agent_ms += ms
    u = {}
    if harness == "claude-code":
        try:
            d = json.loads(out)
            # every model Claude Code used (main model and any helper calls)
            for m in d.get("modelUsage", {}).values():
                for k, f in (("input", "inputTokens"), ("cache_write", "cacheCreationInputTokens"),
                             ("cache_read", "cacheReadInputTokens"), ("output", "outputTokens")):
                    u[k] = u.get(k, 0) + m.get(f, 0)
            u["calls"] = d.get("num_turns", 0)
        except Exception:
            pass
    else:
        # slop prints `usage: {json}` last; command output may contain "usage:" too
        for line in reversed(err.splitlines()):
            if line.startswith("usage: {"):
                try:
                    u = json.loads(line[7:]); break
                except ValueError:
                    pass
    for k in tot:
        tot[k] += u.get(k, 0)
    c = subprocess.run([sys.executable, os.path.join(src, "check.py"), work],
                       capture_output=True, text=True, timeout=120)
    try:
        p, n = map(int, c.stdout.split()[-2:])
    except Exception:
        p, n = 0, 1
    passed += p; checks += n
    print(f"# {t}: {p}/{n} checks, {ms/1000:.1f}s, usage {u}", file=sys.stderr)
    shutil.rmtree(work, ignore_errors=True)

def metric(name, value, unit):
    print(json.dumps({"metric": name, "value": value, "unit": unit}))
metric("tokens_total", sum(tot[k] for k in ("input", "cache_write", "cache_read", "output")), "tokens")
metric("tokens_uncached", tot["input"] + tot["cache_write"] + tot["output"], "tokens")
metric("tokens_output", tot["output"], "tokens")
metric("model_calls", tot["calls"], "calls")
metric("pass_rate", passed / checks if checks else 0, "ratio")
metric("agent_ms", agent_ms, "ms")
PY
