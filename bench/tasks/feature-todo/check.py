import json, os, subprocess, sys, tempfile
todo = os.path.join(sys.argv[1], "todo.py")
d = tempfile.mkdtemp()
def run(*a):
    return subprocess.run([sys.executable, todo, *a], cwd=d, capture_output=True, text=True)
checks = []
run("add", "buy", "milk"); run("add", "walk")
r = run("done", "2"); checks.append(r.returncode == 0)
out = run("list").stdout
checks.append("1. [ ] buy milk" in out)
checks.append("2. [x] walk" in out)
r = run("done", "9"); checks.append(r.returncode == 1 and r.stderr.strip() != "")
r = run("done", "abc"); checks.append(r.returncode == 1)
# legacy file without the done field
json.dump([{"text": "old"}], open(os.path.join(d, "todo.json"), "w"))
checks.append("1. [ ] old" in run("list").stdout)
checks.append(run("done", "1").returncode == 0 and "1. [x] old" in run("list").stdout)
checks.append(run("add", "new").stdout.strip() == "added 2")
print(sum(checks), len(checks))
