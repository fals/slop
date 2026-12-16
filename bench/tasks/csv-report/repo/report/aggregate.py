"""Group rows and aggregate a numeric column."""


def group_sum(rows, key, col):
    totals = {}
    for row in rows:
        totals[row[key]] = totals.get(row[key], 0) + float(row[col])
    return totals
