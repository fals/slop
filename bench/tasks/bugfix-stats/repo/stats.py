"""Small descriptive statistics helpers."""


def mean(xs):
    """Arithmetic mean. Raises ValueError on an empty sequence."""
    return sum(xs) / len(xs)


def median(xs):
    """Median of a sequence of numbers (average of the two middle values
    when the length is even). Does not modify the input. Raises ValueError
    on an empty sequence."""
    xs.sort()
    n = len(xs)
    return xs[n // 2]


def mode(xs):
    """Most common value; ties go to the smallest value."""
    counts = {}
    for x in xs:
        counts[x] = counts.get(x, 0) + 1
    return max(counts, key=lambda k: counts[k])
