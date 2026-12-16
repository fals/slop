import glob, os, subprocess, sys
d = sys.argv[1]
def run(*lines):
    r = subprocess.run([sys.executable, "-m", "kv"], cwd=d, input="\n".join(lines) + "\n",
                       capture_output=True, text=True, timeout=10)
    return r.returncode, r.stdout.split("\n")[:-1]
cases = [
    (["GET x"], ["NULL"]),
    (["DELETE x", "GET x"], ["NULL"]),
    (["SET a 1", "GET A", "GET a"], ["NULL", "1"]),
    (["SET a 1", "SET b 1", "SET c 2", "COUNT 1", "COUNT 3"], ["2", "0"]),
    (["SET a 1", "BEGIN", "SET a 2", "GET a", "ROLLBACK", "GET a"], ["2", "1"]),
    (["BEGIN", "SET a 1", "BEGIN", "SET a 2", "ROLLBACK", "GET a", "ROLLBACK", "GET a"], ["1", "NULL"]),
    (["BEGIN", "SET a 1", "BEGIN", "SET b 2", "COMMIT", "ROLLBACK", "GET a", "GET b"], ["NO TRANSACTION", "1", "2"]),
    (["ROLLBACK", "COMMIT"], ["NO TRANSACTION", "NO TRANSACTION"]),
    (["SET a 1", "BEGIN", "DELETE a", "GET a", "COUNT 1", "ROLLBACK", "GET a", "COUNT 1"], ["NULL", "0", "1", "1"]),
    (["SET a 1", "BEGIN", "SET a 2", "SET b 2", "COUNT 2", "COUNT 1", "ROLLBACK", "COUNT 2", "COUNT 1"], ["2", "0", "0", "1"]),
    (["BEGIN", "SET a 1", "DELETE a", "SET a 3", "ROLLBACK", "GET a", "KEYS"], ["NULL", ""]),
]
checks = []
for lines, want in cases:
    code, out = run(*lines)
    checks.append(code == 0 and out == want)
r = subprocess.run([sys.executable, "-m", "unittest", "discover", "-p", "test*.py"], cwd=d, capture_output=True, text=True, timeout=60)
tests = "".join(open(f).read() for f in glob.glob(os.path.join(d, "**/test*.py"), recursive=True))
checks.append(r.returncode == 0 and "ROLLBACK" in tests and "COUNT" in tests)
print(sum(checks), len(checks))
