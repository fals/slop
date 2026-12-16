import sys; sys.path.insert(0, sys.argv[1])
from stats import mean, median, mode
def raises(f, *a):
    try: f(*a)
    except ValueError: return True
    except Exception: return False
    return False
xs = [5, 1, 4]
checks = [
    median([4, 1, 3, 2]) == 2.5, median([3, 1, 2]) == 2, median([7]) == 7,
    (median(xs), xs)[1] == [5, 1, 4],          # input not modified
    raises(median, []), raises(mean, []), mean([1, 2]) == 1.5,
    mode([3, 3, 1, 1, 2]) == 1, mode([2, 2, 9]) == 2,
]
print(sum(checks), len(checks))
