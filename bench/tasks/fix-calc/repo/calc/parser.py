"""Recursive-descent parser producing tuples: ("num", v) or (op, left, right)."""


class Parser:
    def __init__(self, toks):
        self.toks = toks
        self.i = 0

    def peek(self):
        return self.toks[self.i] if self.i < len(self.toks) else (None, None)

    def take(self):
        tok = self.peek()
        self.i += 1
        return tok

    def parse(self):
        e = self.expr()
        if self.i != len(self.toks):
            raise SyntaxError("unexpected trailing input")
        return e

    def expr(self):
        left = self.term()
        if self.peek()[1] in ("+", "-"):
            op = self.take()[1]
            return (op, left, self.expr())
        return left

    def term(self):
        left = self.atom()
        while self.peek()[1] in ("*", "/"):
            op = self.take()[1]
            left = (op, left, self.atom())
        return left

    def atom(self):
        kind, v = self.take()
        if kind == "num":
            return ("num", v)
        if v == "(":
            e = self.expr()
            if self.take()[1] != ")":
                raise SyntaxError("expected )")
            return e
        raise SyntaxError(f"unexpected token {v!r}")


def parse(toks):
    return Parser(toks).parse()
