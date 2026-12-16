from .catalog import get
from .pricing import tax_cents


def money(c):
    sign = "-" if c < 0 else ""
    c = abs(c)
    return f"{sign}{c // 100}.{c % 100:02d}"


def receipt(cart):
    lines = []
    for sku, qty in sorted(cart.lines.items()):
        p = get(sku)
        lines.append(f"{qty} x {p.name}: {money(p.price_cents * qty)}")
    sub = cart.subtotal_cents()
    tax = tax_cents(sub)
    lines.append(f"Subtotal: {money(sub)}")
    lines.append(f"Tax: {money(tax)}")
    lines.append(f"Total: {money(sub + tax)}")
    return "\n".join(lines)
