#!/usr/bin/env python3
"""Tiny todo list. Data lives in todo.json in the current directory.

usage: todo.py add <text...> | list
"""
import json
import os
import sys

DB = "todo.json"


def load():
    if not os.path.exists(DB):
        return []
    with open(DB) as f:
        return json.load(f)


def save(items):
    with open(DB, "w") as f:
        json.dump(items, f, indent=2)


def main(argv):
    if not argv:
        print(__doc__.strip(), file=sys.stderr)
        return 2
    cmd, args = argv[0], argv[1:]
    items = load()
    if cmd == "add":
        items.append({"text": " ".join(args)})
        save(items)
        print(f"added {len(items)}")
    elif cmd == "list":
        for i, it in enumerate(items, 1):
            print(f"{i}. [ ] {it['text']}")
    else:
        print(f"unknown command: {cmd}", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
