def evaluate(node):
    kind = node[0]
    if kind == "num":
        return node[1]
    a, b = evaluate(node[1]), evaluate(node[2])
    if kind == "+":
        return a + b
    if kind == "-":
        return a - b
    if kind == "*":
        return a * b
    if kind == "/":
        return a / b
    raise ValueError(f"unknown node {kind}")


def format_number(v):
    if float(v) == int(v):
        return str(int(v))
    return str(v)
