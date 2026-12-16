#!/bin/sh
# End-to-end smoke test of one slop binary on the machine it runs on: the
# release workflow runs it on every shipped binary before publishing.
#   scripts/smoke.sh path/to/slop
# SMOKE_ARCH=x86_64 runs only slop through `arch` (Rosetta), not the helpers.
# A local fake OpenAI-compatible server (python3) answers with one bash block,
# then a final answer, so the whole loop runs: model call, bash, output, answer.
set -eu
slop=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
work=$(mktemp -d)
trap 'kill "$server" 2>/dev/null || true; rm -rf "$work"' EXIT
export HOME="$work/home" XDG_CONFIG_HOME="$work/config" XDG_DATA_HOME="$work/data" XDG_RUNTIME_DIR="$work/run"
mkdir -p "$HOME" "$XDG_RUNTIME_DIR" "$work/p"
chmod 700 "$XDG_RUNTIME_DIR"

fail() { echo "smoke: FAIL: $*" >&2; exit 1; }
run_slop() { if [ -n "${SMOKE_ARCH:-}" ]; then arch "-$SMOKE_ARCH" "$slop" "$@"; else "$slop" "$@"; fi; }

run_slop --version | grep -q '^slop ' || fail "--version"
run_slop --help | grep -q 'slop ctl list' || fail "--help"
run_slop ctl list >/dev/null || fail "ctl list"
echo "smoke: ok: --version, --help, ctl list"

cat > "$work/fake.py" <<'PY'
import http.server, json, sys
replies = ["```bash\necho smoke-ran > marker.txt\n```", "smoke done"]
class H(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def do_POST(self):
        self.rfile.read(int(self.headers.get("content-length", 0)))
        text = replies.pop(0) if replies else "done"
        body = "".join("data: %s\n\n" % json.dumps({"choices": [{"index": 0, "delta": {"content": text[i:i + 7]}}]})
                       for i in range(0, len(text), 7)) + "data: [DONE]\n\n"
        b = body.encode()
        self.send_response(200)
        self.send_header("content-type", "text/event-stream")
        self.send_header("content-length", str(len(b)))
        self.end_headers()
        self.wfile.write(b)
s = http.server.HTTPServer(("127.0.0.1", 0), H)
print(s.server_port, flush=True)
s.serve_forever()
PY
python3 "$work/fake.py" > "$work/port" &
server=$!
i=0
while [ ! -s "$work/port" ]; do i=$((i+1)); [ $i -lt 300 ] || fail "fake server did not start"; sleep 0.1; done
port=$(cat "$work/port")

cd "$work/p"
out=$(OPENAI_API_KEY=smoke run_slop --bare --provider openai --model smoke \
  --base-url "http://127.0.0.1:$port" -p "write the marker" </dev/null) || fail "headless run exited $?"
[ "$out" = "smoke done" ] || fail "final answer was: $out"
[ "$(cat marker.txt)" = "smoke-ran" ] || fail "bash command did not run"
echo "smoke: ok: headless run (model call, bash, final answer)"
echo "smoke: all good"
