import argparse

from . import export, search, storage
from .model import Note


def main():
    p = argparse.ArgumentParser(prog="notes")
    p.add_argument("file")
    sub = p.add_subparsers(dest="cmd", required=True)
    a = sub.add_parser("add")
    a.add_argument("title")
    a.add_argument("body")
    a.add_argument("--tags", default="")
    t = sub.add_parser("tag")
    t.add_argument("tag")
    s = sub.add_parser("find")
    s.add_argument("text")
    sub.add_parser("export")
    args = p.parse_args()
    notes = storage.load(args.file)
    if args.cmd == "add":
        notes.append(Note(args.title, args.body, args.tags))
        storage.save(args.file, notes)
    elif args.cmd == "tag":
        for n in search.by_tag(notes, args.tag):
            print(n.title)
    elif args.cmd == "find":
        for n in search.by_text(notes, args.text):
            print(n.title)
    elif args.cmd == "export":
        print(export.markdown(notes), end="")
