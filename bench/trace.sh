#!/usr/bin/env bash
# Trace where slop spends time on one task: timestamps every event of the
# claude process and every command slop runs, then prints a per-step table.
#   bench/trace.sh <task> [model]
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
task="$1"; model="${2:-sonnet}"
t=$(mktemp -d); mkdir -p "$t/cfg/slop" "$t/work"
cp -r "$root/bench/tasks/$task/repo/." "$t/work"
(cd "$t/work" && git init -q && git add -A && git -c user.name=b -c user.email=b@b commit -qm init)
cat > "$t/claude" <<W
#!/usr/bin/env bash
exec claude "\$@" | python3 -u -c 'import sys,time
for l in sys.stdin:
    sys.stdout.write(l); sys.stdout.flush()
    open("$t/claude.log","a").write(f"{time.time():.3f} {l}")'
W
chmod +x "$t/claude"
printf 'claude_bin = "%s/claude"\n' "$t" > "$t/cfg/slop/config.toml"
cd "$t/work"
start=$(date +%s.%N)
XDG_CONFIG_HOME="$t/cfg" "$root/target/release/slop" --bare --provider claude-cli --model "$model" -v \
  -p "$(cat "$root/bench/tasks/$task/prompt.txt")" 2> >(python3 -u -c 'import sys,time
for l in sys.stdin: open(sys.argv[1],"a").write(f"{time.time():.3f} {l}")' "$t/slop.log") >/dev/null
sleep 0.5
python3 "$root/bench/tasks/$task/check.py" "$t/work" | sed 's/^/checks: /'
python3 - "$t" "$start" <<'PY'
import json, sys
t, start = sys.argv[1], float(sys.argv[2])
ev = []
for l in open(f"{t}/claude.log"):
    ts, _, js = l.partition(" ")
    try: d = json.loads(js)
    except ValueError: continue
    ev.append((float(ts), d))
# per model turn: from user line sent (approx: previous result or start) to first delta, to result
turns, cur = [], None
thinking = 0
for ts, d in ev:
    ty = d.get("type")
    if ty == "system" and d.get("subtype") == "init":
        cur = {"t0": ts, "first": None, "think": 0, "text": 0}
    elif ty == "stream_event" and cur is not None:
        e = d["event"]
        if e.get("type") == "content_block_start" and e.get("content_block", {}).get("type") == "thinking":
            cur["thinking"] = True
        if e.get("type") == "content_block_delta":
            if cur["first"] is None: cur["first"] = ts
            dt = e["delta"].get("type")
            if dt == "thinking_delta": cur["think"] += len(e["delta"].get("thinking", ""))
            if dt == "text_delta": cur["text"] += len(e["delta"].get("text", ""))
    elif ty == "result" and cur is not None:
        u = d.get("usage", {})
        cur.update(t1=ts, out=u.get("output_tokens", 0), api=d.get("duration_api_ms"))
        turns.append(cur); cur = None
cmds = []
last = None
for l in open(f"{t}/slop.log"):
    ts, _, s = l.partition(" ")
    if s.startswith("$ "): last = (float(ts), s[2:].strip()[:60])
    elif s.startswith("[exit ") and last: cmds.append((last[0], float(ts), last[1])); last = None
print(f"{'turn':>4} {'wait->1st':>9} {'gen':>6} {'total':>6} {'out tok':>7} {'think ch':>8} {'text ch':>7}")
for i, c in enumerate(turns):
    f = c["first"] or c["t1"]
    print(f"{i+1:>4} {f-c['t0']:>8.1f}s {c['t1']-f:>5.1f}s {c['t1']-c['t0']:>5.1f}s {c['out']:>7} {c['think']:>8} {c['text']:>7}")
mt = sum(c["t1"] - c["t0"] for c in turns); ct = sum(b - a for a, b, _ in cmds)
end = max(float(l.split()[0]) for l in open(f"{t}/slop.log"))
print(f"model time {mt:.1f}s in {len(turns)} turns | command time {ct:.1f}s in {len(cmds)} cmds | total {end-start:.1f}s")
for a, b, c in sorted(cmds, key=lambda x: x[0]-x[1])[:3]:
    print(f"  slowest cmd {b-a:.1f}s: {c}")
PY
echo "trace dir: $t"
