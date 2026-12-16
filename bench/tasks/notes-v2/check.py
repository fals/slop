import glob, json, os, subprocess, sys, tempfile
d = sys.argv[1]
tmp = tempfile.mkdtemp()
V1 = [{"title": "Groceries", "body": "milk", "tags": "home, Shop,,"},
      {"title": "Plan", "body": "ship it", "tags": "work"},
      {"title": "Bare", "body": "none", "tags": ""}]
def fresh(name="n.json", data=V1):
    p = os.path.join(tmp, name)
    json.dump(data, open(p, "w"))
    return p
def run(p, *args):
    return subprocess.run([sys.executable, "-m", "notes", p, *args], cwd=d, capture_output=True, text=True, timeout=10)
checks = []
def ok(fn):
    try: checks.append(bool(fn()))
    except Exception: checks.append(False)
def v1_to_v2():
    p = fresh(); r = run(p, "add", "New", "text", "--tags", "work,idea")
    data = json.load(open(p))
    return r.returncode == 0 and data["version"] == 2 and [n["id"] for n in data["notes"]] == [1, 2, 3, 4] \
        and data["notes"][0]["tags"] == ["home", "Shop"] and data["notes"][2]["tags"] == [] \
        and data["notes"][3]["tags"] == ["work", "idea"] and data["notes"][3]["title"] == "New"
ok(v1_to_v2)
def next_id():
    p = fresh("v2.json", {"version": 2, "notes": [{"id": 7, "title": "x", "body": "", "tags": []}, {"id": 3, "title": "y", "body": "", "tags": ["a"]}]})
    run(p, "add", "z", "b")
    return [n["id"] for n in json.load(open(p))["notes"]] == [7, 3, 8]
ok(next_id)
def tag_ci():
    p = fresh(); r = run(p, "tag", "shop"); r2 = run(p, "tag", "WORK")
    return r.stdout.split("\n")[:-1] == ["Groceries"] and r2.stdout.split("\n")[:-1] == ["Plan"]
ok(tag_ci)
def export_same():
    p = fresh(); r = run(p, "export")
    return r.stdout == "## Groceries\ntags: home, Shop\n\nmilk\n\n## Plan\ntags: work\n\nship it\n\n## Bare\n\nnone\n"
ok(export_same)
def export_v2():
    p = fresh(); run(p, "add", "N", "b", "--tags", "q"); r = run(p, "export")
    return r.stdout.endswith("## N\ntags: q\n\nb\n")
ok(export_v2)
def rename():
    p = fresh("r.json", {"version": 2, "notes": [{"id": 1, "title": "a", "body": "", "tags": ["x", "y", "z"]},
                                                 {"id": 2, "title": "b", "body": "", "tags": ["y"]}]})
    r = run(p, "rename-tag", "x", "z")
    n = json.load(open(p))["notes"]
    return r.returncode == 0 and n[0]["tags"] == ["z", "y"] and n[1]["tags"] == ["y"]
ok(rename)
def rename_v1():
    p = fresh(); run(p, "rename-tag", "work", "job")
    data = json.load(open(p))
    return data["version"] == 2 and data["notes"][1]["tags"] == ["job"]
ok(rename_v1)
def api():
    sys.path.insert(0, d)
    from notes import storage, search
    p = fresh()
    notes = storage.load(p)
    return notes[0].tags == ["home", "Shop"] and notes[1].id == 2 and [n.title for n in search.by_tag(notes, "HOME")] == ["Groceries"]
ok(api)
r = subprocess.run([sys.executable, "-m", "unittest", "discover", "-p", "test*.py"], cwd=d, capture_output=True, text=True, timeout=60)
tests = "".join(open(p).read() for p in glob.glob(os.path.join(d, "**/test*.py"), recursive=True))
checks.append(r.returncode == 0 and "rename" in tests and "version" in tests)
print(sum(checks), len(checks))
