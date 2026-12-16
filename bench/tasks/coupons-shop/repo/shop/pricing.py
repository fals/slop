from decimal import ROUND_HALF_UP, Decimal

TAX_RATE = Decimal("0.08")


def round_cents(d):
    return int(Decimal(d).quantize(Decimal(1), rounding=ROUND_HALF_UP))


def tax_cents(amount_cents):
    return round_cents(Decimal(amount_cents) * TAX_RATE)


def total_cents(cart):
    sub = cart.subtotal_cents()
    return sub + tax_cents(sub)
