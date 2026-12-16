import glob, os, subprocess, sys
d = sys.argv[1]
def run(e):
    return subprocess.run([sys.executable, os.path.join(d, "calc.py"), e], cwd=d, capture_output=True, text=True, timeout=10)
cases = {"8-3-2": "3", "-(2+3)*2": "-10", "2.5*2": "5", "-2^2": "-4", "2^3^2": "512", "(1+2)^2": "9",
         "2*-3": "-6", "10/4": "2.5", "2-(-3)": "5", "3--2": "5", "1+2*3": "7", "100/10/5": "2"}
checks = []
for e, want in cases.items():
    r = run(e); checks.append(r.returncode == 0 and r.stdout.strip() == want)
r = run("1/0"); checks.append(r.returncode == 1 and r.stderr.strip() == "error: division by zero" and "Traceback" not in r.stderr)
r = run("1+"); checks.append(r.returncode == 1 and r.stderr.startswith("error:") and "Traceback" not in r.stderr)
r = subprocess.run([sys.executable, "-m", "unittest", "discover", "-p", "test*.py"], cwd=d, capture_output=True, text=True)
tests = "".join(open(f).read() for f in glob.glob(os.path.join(d, "**/test*.py"), recursive=True))
checks.append(r.returncode == 0 and "^" in tests)
print(sum(checks), len(checks))
