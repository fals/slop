import unittest

from shop.cart import Cart
from shop.pricing import total_cents
from shop.receipt import receipt


class T(unittest.TestCase):
    def test_total(self):
        c = Cart()
        c.add("apple", 3)
        c.add("bread")
        self.assertEqual(total_cents(c), 767)

    def test_receipt(self):
        c = Cart()
        c.add("milk")
        self.assertIn("Total: 2.15", receipt(c))


if __name__ == "__main__":
    unittest.main()
