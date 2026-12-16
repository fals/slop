import glob, json, os, subprocess, sys, tempfile
d = sys.argv[1]
DATA = ('region , customer,amount,units\n'
        'south,"Smith, J",3,2\n'
        'north,Ann,10.5,1\n'
        'north,"say ""hi""",2,\n'
        'east,Eve,,5\n'
        'north,Cid,,4\n')
tmp = tempfile.mkdtemp()
f = os.path.join(tmp, "data.csv")
open(f, "w").write(DATA)
def run(*args):
    return subprocess.run([sys.executable, "-m", "report", f, *args], cwd=d, capture_output=True, text=True, timeout=10)
checks = []
def ok(args, want):
    r = run(*args)
    checks.append(r.returncode == 0 and r.stdout.strip("\n").split("\n") == want)
ok(["--group-by", "region", "--sum", "amount"], ["east\t0.00", "north\t12.50", "south\t3.00"])
ok(["--group-by", "customer", "--sum", "units"],
   ["Ann\t1.00", "Cid\t4.00", "Eve\t5.00", "Smith, J\t2.00", 'say "hi"\t0.00'])
ok(["--group-by", "region", "--count"], ["east\t1", "north\t3", "south\t1"])
ok(["--group-by", "region", "--avg", "units", "--sum", "amount", "--count"],
   ["east\t5.00\t0.00\t1", "north\t2.50\t12.50\t3", "south\t2.00\t3.00\t1"])
def js():
    r = run("--group-by", "region", "--sum", "amount", "--count", "--format", "json")
    return r.returncode == 0 and json.loads(r.stdout) == [
        {"region": "east", "sum_amount": 0, "count": 1},
        {"region": "north", "sum_amount": 12.5, "count": 3},
        {"region": "south", "sum_amount": 3, "count": 1}] and list(json.loads(r.stdout)[0]) == ["region", "sum_amount", "count"]
def js_avg():
    r = run("--group-by", "region", "--avg", "units", "--format", "json")
    return r.returncode == 0 and json.loads(r.stdout) == [
        {"region": "east", "avg_units": 5}, {"region": "north", "avg_units": 2.5}, {"region": "south", "avg_units": 2}]
def unknown():
    r = run("--group-by", "nope", "--sum", "amount")
    return r.returncode == 2 and r.stderr.strip() == "error: unknown column nope"
def unknown2():
    r = run("--group-by", "region", "--avg", "price")
    return r.returncode == 2 and r.stderr.strip() == "error: unknown column price"
for fn in (js, js_avg, unknown, unknown2):
    try: checks.append(bool(fn()))
    except Exception: checks.append(False)
r = subprocess.run([sys.executable, "-m", "unittest", "discover", "-p", "test*.py"], cwd=d, capture_output=True, text=True, timeout=60)
tests = "".join(open(p).read() for p in glob.glob(os.path.join(d, "**/test*.py"), recursive=True))
checks.append(r.returncode == 0 and '""' in tests and "json" in tests)
print(sum(checks), len(checks))
