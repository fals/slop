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
# Fail fast (BENCH_FAILFAST=1): stop at the first task that fails a check or goes
# over its budget (bench/tasks/<t>/budget.json: max_s, max_uncached). max_s also
# kills the agent mid-task, so a run that is already off costs at most max_s.
failfast="${BENCH_FAILFAST:-0}"
exec python3 - "$root" "$harness" "$model" "$only" "$failfast" <<'PY'
import json, os, shutil, signal, subprocess, sys, tempfile, time
root, harness, model, only, failfast = sys.argv[1:6]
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
    bpath = os.path.join(src, "budget.json")
    budget = json.load(open(bpath)) if os.path.exists(bpath) else {}
    max_s = budget.get("max_s", 900)
    start = time.monotonic()
    # own process group, so a kill also reaches the agent's children (claude)
    proc = subprocess.Popen(cmd, cwd=work, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                            stdin=subprocess.DEVNULL, text=True, start_new_session=True)
    killed = False
    try:
        out, err = proc.communicate(timeout=max_s)
    except subprocess.TimeoutExpired:
        os.killpg(proc.pid, signal.SIGKILL)
        out, err = proc.communicate()
        killed = True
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
    uncached = u.get("input", 0) + u.get("cache_write", 0) + u.get("output", 0)
    off = []
    if killed: off.append(f"killed at max_s {max_s}s")
    if p < n: off.append(f"{n - p} checks failed")
    if uncached > budget.get("max_uncached", float("inf")):
        off.append(f"uncached {uncached} > max_uncached {budget['max_uncached']}")
    if off and failfast == "1":
        print(f"# FAIL FAST at {t}: {'; '.join(off)}", file=sys.stderr)
        sys.exit(1)

def metric(name, value, unit):
    print(json.dumps({"metric": name, "value": value, "unit": unit}))
metric("tokens_total", sum(tot[k] for k in ("input", "cache_write", "cache_read", "output")), "tokens")
metric("tokens_uncached", tot["input"] + tot["cache_write"] + tot["output"], "tokens")
metric("tokens_output", tot["output"], "tokens")
metric("model_calls", tot["calls"], "calls")
metric("pass_rate", passed / checks if checks else 0, "ratio")
metric("agent_ms", agent_ms, "ms")
PY
