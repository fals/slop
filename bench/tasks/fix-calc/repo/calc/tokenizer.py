def tokenize(s):
    """Split an expression into ("num", value) and ("op", char) tokens."""
    toks = []
    i = 0
    while i < len(s):
        c = s[i]
        if c.isspace():
            i += 1
            continue
        if c.isdigit():
            j = i
            while j < len(s) and s[j].isdigit():
                j += 1
            toks.append(("num", int(s[i:j])))
            i = j
            continue
        if c in "+-*/()":
            toks.append(("op", c))
            i += 1
            continue
        raise SyntaxError(f"unexpected character {c!r} at {i}")
    return toks
