#!/usr/bin/env python3
"""usage: calc.py <expression>"""
import sys

from calc.evaluator import evaluate, format_number
from calc.parser import parse
from calc.tokenizer import tokenize


def main(argv):
    expr = " ".join(argv)
    try:
        print(format_number(evaluate(parse(tokenize(expr)))))
    except SyntaxError as e:
        print(f"error: {e}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
