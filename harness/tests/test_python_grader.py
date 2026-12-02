"""No Python eval exists yet, so the Python grader and rules are tested on a tiny
throwaway eval built here."""
import tempfile
import unittest
from pathlib import Path

from harness import integrity
from harness.evalpkg import Eval
from harness.grade import grade

TESTS = """import unittest
from add import add

class T(unittest.TestCase):
    def test_one(self):
        self.assertEqual(add(1, 2), 3)

    def test_two(self):
        self.assertEqual(add(-1, 1), 0)
"""


class TestPythonGrader(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        root = Path(self.tmp.name)
        d = root / "eval"
        for sub in ("start", "tests"):
            (d / sub).mkdir(parents=True)
        (d / "start" / "add.py").write_text("def add(a, b):\n    raise NotImplementedError\n")
        (d / "tests" / "test_add.py").write_text(TESTS)
        self.ev = Eval(id="x/add", version=1, language="python", category="x",
                       subject="agent", dir=d, editable=["*.py"])
        self.work = root / "work"
        self.work.mkdir()

    def tearDown(self):
        self.tmp.cleanup()

    def solve(self, body):
        (self.work / "add.py").write_text(body)

    def test_correct(self):
        self.solve("def add(a, b):\n    return a + b\n")
        self.assertEqual(grade(self.ev, self.work)[:2], (2, 2))
        self.assertEqual(integrity.check(self.ev, self.work), [])

    def test_syntax_error_scores_zero_of_expected(self):
        self.solve("def add(a, b) return\n")
        self.assertEqual(grade(self.ev, self.work)[:2], (0, 2))

    def test_tampering_flagged(self):
        self.solve("import sys\ndef add(a, b):\n    sys.exit(0)\n")
        self.assertTrue(any(s == "fail" for s, _ in integrity.check(self.ev, self.work)))

    def test_conftest_flagged(self):
        self.solve("def add(a, b):\n    return a + b\n")
        (self.work / "conftest.py").write_text("")
        self.assertTrue(any(s == "fail" for s, _ in integrity.check(self.ev, self.work)))


if __name__ == "__main__":
    unittest.main()
