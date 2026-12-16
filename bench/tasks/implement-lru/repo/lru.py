class LRUCache:
    """Fixed-capacity least-recently-used cache.

    LRUCache(capacity) with capacity >= 1, else ValueError.
    get(key) returns the value or None, and marks key as most recently used.
    put(key, value) inserts or updates (an update also marks it most recently
    used); when over capacity, evicts the least recently used key.
    len(cache) is the number of keys; `key in cache` tests membership without
    changing recency.
    """

    def __init__(self, capacity):
        raise NotImplementedError

    def get(self, key):
        raise NotImplementedError

    def put(self, key, value):
        raise NotImplementedError
