import os
import tempfile
import unittest

from notes import export, search, storage
from notes.model import Note


class NotesTest(unittest.TestCase):
    def test_roundtrip(self):
        with tempfile.TemporaryDirectory() as d:
            p = os.path.join(d, "n.json")
            storage.save(p, [Note("a", "b", "x,y")])
            self.assertEqual(storage.load(p)[0].title, "a")

    def test_by_tag(self):
        notes = [Note("a", "", "x,y"), Note("b", "", "y")]
        self.assertEqual([n.title for n in search.by_tag(notes, "x")], ["a"])

    def test_export(self):
        self.assertEqual(export.markdown([Note("t", "body", "x,y")]), "## t\ntags: x, y\n\nbody\n")


if __name__ == "__main__":
    unittest.main()
