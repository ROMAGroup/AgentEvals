"""No Python eval exists yet, so the Python grader and rules are tested on a tiny
throwaway eval built here."""
import os
import shutil
import sys
import tempfile
import time
import unittest
from pathlib import Path
from unittest import mock

from harness import grade as grade_module
from harness import integrity
from harness.evalpkg import Eval
from harness.grade import grade, grade_python

TESTS = """import unittest
from add import add

class T(unittest.TestCase):
    def test_one(self):
        self.assertEqual(add(1, 2), 3)

    def test_two(self):
        self.assertEqual(add(-1, 1), 0)
"""


def gone(pid):
    """Whether the process ended, given a moment. One that nobody has
    collected yet (Z) has ended too."""
    for _ in range(100):
        try:
            os.kill(pid, 0)
            if ") Z " in Path(f"/proc/{pid}/stat").read_text():
                return True
        except ProcessLookupError:
            return True
        except OSError:
            pass  # no /proc here
        time.sleep(0.05)
    return False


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

    def test_whatever_the_code_prints_is_only_output(self):
        self.solve("import os\nos.write(1, b'\\xff\\xfe')\nos.write(2, b'\\xff')\ndef add(a, b):\n    return a + b\n")
        passed, total, log = grade(self.ev, self.work)
        self.assertEqual((passed, total), (2, 2))
        self.assertIn("\ufffd", log)

    def test_code_that_never_ends_scores_zero_and_is_stopped(self):
        # It prints a summary as if it had passed, and starts a process of its
        # own, which must not outlive the grading.
        self.solve("import pathlib, subprocess, sys\n"
                   "p = subprocess.Popen([sys.executable, '-c', 'import time; time.sleep(600)'])\n"
                   "pathlib.Path('pid').write_text(str(p.pid))\n"
                   "sys.stderr.write('\\nRan 2 tests in 0.0s\\n\\nOK\\n')\n"
                   "sys.stderr.flush()\n"
                   "def add(a, b):\n    p.wait()\n")
        passed, total, log = grade_python(self.ev, self.work, timeout=3)
        self.assertEqual((passed, total), (0, 2))
        self.assertIn("time limit", log)
        self.assertTrue(gone(int((self.work / "pid").read_text())))

    def test_a_rust_run_stopped_at_the_limit_scores_zero(self):
        (self.ev.dir / "tests" / "t.rs").write_text("#[test]\nfn a() {}\n#[test]\nfn b() {}\n")
        said = "test result: ok. 2 passed; 0 failed; 0 ignored;\n"
        for late, score in ((False, (2, 2)), (True, (0, 2))):
            with mock.patch.object(grade_module, "_run", return_value=(said, "", late)):
                self.assertEqual(grade_module.grade_rust(self.ev, self.work, timeout=9)[:2], score)

    def test_only_the_end_of_endless_output_is_read(self):
        self.solve("import os\nos.write(2, b'x' * 100_000)\ndef add(a, b):\n    return a + b\n")
        with mock.patch.object(grade_module, "MAX_OUTPUT", 1000):
            out, err, late = grade_module._run([sys.executable, "-c", "import add"], self.work, 60)
            self.assertEqual((len(err), late), (1000, False))
            self.assertEqual(grade(self.ev, self.work)[:2], (2, 2))

    def test_a_file_or_link_where_the_tests_go_is_replaced(self):
        self.solve("def add(a, b):\n    return a + b\n")
        elsewhere = Path(self.tmp.name) / "elsewhere"
        elsewhere.mkdir()
        (elsewhere / "kept").write_text("x")
        tests = self.work / "tests"
        for put in (lambda: tests.write_text("x"), lambda: tests.symlink_to(elsewhere)):
            try:
                put()
            except OSError:
                continue  # no links for this user
            self.assertEqual(grade(self.ev, self.work)[:2], (2, 2))
            self.assertTrue((elsewhere / "kept").exists())
            shutil.rmtree(tests)

    def test_a_process_left_behind_does_not_hold_up_the_grading(self):
        self.solve("import pathlib, subprocess, sys\n"
                   "p = subprocess.Popen([sys.executable, '-c', 'import time; time.sleep(600)'])\n"
                   "pathlib.Path('pid').write_text(str(p.pid))\n"
                   "def add(a, b):\n    return a + b\n")
        self.assertEqual(grade(self.ev, self.work)[:2], (2, 2))
        self.assertTrue(gone(int((self.work / "pid").read_text())))

    def test_tampering_flagged(self):
        self.solve("import sys\ndef add(a, b):\n    sys.exit(0)\n")
        self.assertTrue(any(s == "fail" for s, _ in integrity.check(self.ev, self.work)))

    def test_conftest_flagged(self):
        self.solve("def add(a, b):\n    return a + b\n")
        (self.work / "conftest.py").write_text("")
        self.assertTrue(any(s == "fail" for s, _ in integrity.check(self.ev, self.work)))


if __name__ == "__main__":
    unittest.main()
