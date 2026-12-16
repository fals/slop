import sys

from .shell import Shell


def main():
    sh = Shell()
    for line in sys.stdin:
        out = sh.execute(line)
        if out is not None:
            print(out)


main()
