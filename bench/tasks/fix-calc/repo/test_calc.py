import unittest

from calc.evaluator import evaluate
from calc.parser import parse
from calc.tokenizer import tokenize


def calc(s):
    return evaluate(parse(tokenize(s)))


class T(unittest.TestCase):
    def test_basic(self):
        self.assertEqual(calc("1+2*3"), 7)

    def test_parens(self):
        self.assertEqual(calc("(1+2)*3"), 9)


if __name__ == "__main__":
    unittest.main()
