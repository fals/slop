from dataclasses import dataclass


@dataclass(frozen=True)
class Product:
    sku: str
    name: str
    price_cents: int


CATALOG = {
    p.sku: p
    for p in [
        Product("apple", "Apple", 120),
        Product("bread", "Bread", 350),
        Product("milk", "Milk", 199),
        Product("cheese", "Cheese", 899),
    ]
}


def get(sku):
    try:
        return CATALOG[sku]
    except KeyError:
        raise ValueError(f"unknown sku: {sku}") from None
