import os
import tempfile
import unittest

from report.aggregate import group_sum
from report.reader import read_rows


class ReportTest(unittest.TestCase):
    def test_group_sum(self):
        with tempfile.TemporaryDirectory() as d:
            p = os.path.join(d, "s.csv")
            with open(p, "w") as f:
                f.write("region,amount\nn,1\ns,2\nn,3\n")
            self.assertEqual(group_sum(read_rows(p), "region", "amount"), {"n": 4.0, "s": 2.0})


if __name__ == "__main__":
    unittest.main()
