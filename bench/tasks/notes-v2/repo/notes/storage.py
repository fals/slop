import json
import os

from .model import Note


def load(path):
    if not os.path.exists(path):
        return []
    with open(path) as f:
        data = json.load(f)
    return [Note(d["title"], d["body"], d.get("tags", "")) for d in data]


def save(path, notes):
    data = [{"title": n.title, "body": n.body, "tags": n.tags} for n in notes]
    with open(path, "w") as f:
        json.dump(data, f, indent=2)
