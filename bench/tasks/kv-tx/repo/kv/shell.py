"""Command parsing for the kv shell."""

from .store import Store


class Shell:
    def __init__(self, store=None):
        self.store = store or Store()

    def execute(self, line):
        parts = line.split()
        if not parts:
            return None
        cmd, args = parts[0].upper(), parts[1:]
        if cmd == "SET" and len(args) == 2:
            self.store.set(args[0], args[1])
            return None
        if cmd == "GET" and len(args) == 1:
            return str(self.store.get(args[0]))
        if cmd == "DELETE" and len(args) == 1:
            self.store.delete(args[0])
            return None
        if cmd == "KEYS" and not args:
            return " ".join(self.store.keys())
        return "ERROR unknown command"
