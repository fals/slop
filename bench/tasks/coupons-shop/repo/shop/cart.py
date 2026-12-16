from .catalog import get


class Cart:
    def __init__(self):
        self.lines = {}  # sku -> quantity

    def add(self, sku, qty=1):
        if qty < 1:
            raise ValueError("quantity must be >= 1")
        get(sku)
        self.lines[sku] = self.lines.get(sku, 0) + qty

    def remove(self, sku, qty=1):
        have = self.lines.get(sku, 0)
        if qty < 1 or qty > have:
            raise ValueError("cannot remove that many")
        if have == qty:
            del self.lines[sku]
        else:
            self.lines[sku] = have - qty

    def subtotal_cents(self):
        return sum(get(s).price_cents * q for s, q in self.lines.items())
