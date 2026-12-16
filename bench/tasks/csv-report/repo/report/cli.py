import argparse

from .aggregate import group_sum
from .reader import read_rows


def main():
    p = argparse.ArgumentParser(prog="report")
    p.add_argument("file")
    p.add_argument("--group-by", required=True)
    p.add_argument("--sum", required=True)
    a = p.parse_args()
    rows = read_rows(a.file)
    for key, total in group_sum(rows, a.group_by, a.sum).items():
        print(f"{key}\t{total}")
