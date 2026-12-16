import os, subprocess, sys; sys.path.insert(0, sys.argv[1])
from lru import LRUCache
checks = []
def ok(f):
    try: checks.append(bool(f()))
    except Exception: checks.append(False)
def bad_cap():
    try: LRUCache(0)
    except ValueError: return True
    return False
ok(bad_cap)
def basic():
    c = LRUCache(2); c.put("a", 1); c.put("b", 2); c.get("a"); c.put("c", 3)
    return c.get("b") is None and c.get("a") == 1 and c.get("c") == 3
ok(basic)
def update():
    c = LRUCache(2); c.put("a", 1); c.put("b", 2); c.put("a", 10); c.put("c", 3)
    return c.get("a") == 10 and c.get("b") is None and len(c) == 2
ok(update)
def contains():
    c = LRUCache(2); c.put("a", 1); c.put("b", 2)
    _ = "a" in c; c.put("c", 3)
    return "a" not in c and "b" in c
ok(contains)
def big():  # O(1) get/put: 200k operations well under 2 s
    import time
    t = time.time(); c = LRUCache(1000)
    for i in range(200000): c.put(i, i); c.get(i - 500)
    return len(c) == 1000 and time.time() - t < 2
ok(big)
r = subprocess.run([sys.executable, "-m", "unittest", "test_lru"], cwd=sys.argv[1], capture_output=True, text=True)
checks.append(os.path.exists(os.path.join(sys.argv[1], "test_lru.py")) and r.returncode == 0 and "Ran 0 tests" not in r.stderr)
print(sum(checks), len(checks))
