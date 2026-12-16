import glob, os, subprocess, sys; sys.path.insert(0, sys.argv[1])
from shop.cart import Cart
from shop.pricing import total_cents
from shop.receipt import receipt
checks = []
def ok(f):
    try: checks.append(bool(f()))
    except Exception: checks.append(False)
def cart(**items):
    c = Cart()
    for k, v in items.items(): c.add(k, v)
    return c
ok(lambda: total_cents(cart(apple=3, bread=1)) == 767)                      # unchanged without coupon
def percent(): c = cart(apple=3, bread=1); c.apply_coupon("SAVE10"); return total_cents(c) == 690
ok(percent)
def fixed(): c = cart(apple=3, bread=1); c.apply_coupon("FIVEOFF"); return total_cents(c) == 227
ok(fixed)
def bxgy(): c = cart(apple=3, bread=1); c.apply_coupon("BOGO-APPLE"); return total_cents(c) == 637
ok(bxgy)
def floor(): c = cart(milk=1); c.apply_coupon("FIVEOFF"); return total_cents(c) == 0
ok(floor)
def replace(): c = cart(apple=3, bread=1); c.apply_coupon("FIVEOFF"); c.apply_coupon("SAVE10"); return total_cents(c) == 690
ok(replace)
def unknown():
    c = cart(apple=1)
    try: c.apply_coupon("NOPE")
    except ValueError: return True
    return False
ok(unknown)
def rec():
    c = cart(apple=3, bread=1); c.apply_coupon("SAVE10"); r = receipt(c).splitlines()
    i = [n for n, l in enumerate(r) if l.startswith("Discount (SAVE10): -0.71")]
    return i and r[i[0] - 1].startswith("Subtotal: 7.10") and r[i[0] + 1].startswith("Tax: 0.51") and "Total: 6.90" in r
ok(rec)
ok(lambda: "Discount" not in receipt(cart(apple=1)))
d = sys.argv[1]
r = subprocess.run([sys.executable, "-m", "unittest", "discover", "-p", "test*.py"], cwd=d, capture_output=True, text=True)
ran = [int(w) for w in r.stderr.split() if w.isdigit()]
checks.append(r.returncode == 0 and "coupon" in "".join(open(f).read().lower() for f in glob.glob(os.path.join(d, "**/test*.py"), recursive=True)))
print(sum(checks), len(checks))
