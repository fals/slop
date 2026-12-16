import unittest

from kv.shell import Shell


class ShellTest(unittest.TestCase):
    def test_set_get(self):
        sh = Shell()
        sh.execute("SET a 10")
        self.assertEqual(sh.execute("GET a"), "10")

    def test_keys(self):
        sh = Shell()
        sh.execute("SET b 1")
        sh.execute("SET a 2")
        self.assertEqual(sh.execute("KEYS"), "a b")


if __name__ == "__main__":
    unittest.main()
