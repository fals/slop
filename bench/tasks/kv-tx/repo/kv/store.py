"""Storage for the kv shell."""


class Store:
    def __init__(self):
        self.data = {}

    def get(self, key):
        return self.data.get(key.lower())

    def set(self, key, value):
        self.data[key.lower()] = value

    def delete(self, key):
        del self.data[key.lower()]

    def keys(self):
        return sorted(self.data)
