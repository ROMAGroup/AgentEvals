"""No Python eval exists yet, so the Python grader and rules are tested on a tiny
throwaway eval built here."""
import os
import shutil
import subprocess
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


class TestRustGrader(unittest.TestCase):
    def test_a_shared_build_folder_lends_no_solution_anothers_score(self):
        root = Path(__file__).parents[2]
        with tempfile.TemporaryDirectory() as shared:
            out = subprocess.run(
                [sys.executable, "-m", "harness", "selftest", "gameplay/platformer-jump"], cwd=root,
                env={**os.environ, "CARGO_TARGET_DIR": shared}, capture_output=True, text=True).stdout
        self.assertRegex(out, r"^ok .*empty 1/12")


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
        for out, err, void, score in ((said, "", None, (2, 2)), ("", said, None, (2, 2)),
                                      (said, "", "stopped", (0, 2))):
            with mock.patch.object(grade_module, "_run", return_value=(out, err, void)):
                self.assertEqual(grade_module.grade_rust(self.ev, self.work, timeout=9)[:2], score)

    def test_flooded_output_scores_zero_and_is_not_kept(self):
        # A failure pushed out of what is read, with a summary printed after it.
        self.solve("import logging, threading\nsay = logging.lastResort.stream.write\n"
                   "def later():\n    threading.main_thread().join()\n"
                   "    say('x' * 9000 + '\\nRan 2 tests in 0.0s\\n\\nOK\\n')\n"
                   "threading.Thread(target=later).start()\ndef add(a, b):\n    return 0\n")
        with mock.patch.object(grade_module, "MAX_OUTPUT", 1000):
            for stream in (1, 2):
                said = grade_module._run([sys.executable, "-c", f"import os; os.write({stream}, b'x' * 900_000)"],
                                         self.work, 60)
                self.assertLess(len(said[stream - 1]), 1000 + 65537)
                self.assertIn("more than 1000 bytes", said[2])
            self.assertEqual(grade(self.ev, self.work)[:2], (0, 2))

    def test_graded_code_finds_nothing_on_stdin(self):
        # Nor what was given to whatever started the harness.
        keep, give = os.pipe()
        real = os.dup(0)
        os.dup2(keep, 0)
        os.write(give, b"typed\n")
        os.close(give)
        try:
            self.solve("import sys\nGIVEN = sys.stdin.read()\ndef add(a, b):\n    return a + b + len(GIVEN)\n")
            self.assertEqual(grade(self.ev, self.work)[:2], (2, 2))
        finally:
            os.dup2(real, 0)
            os.close(real)
            os.close(keep)

    def test_a_failure_already_printed_cannot_be_taken_back(self):
        self.solve("import logging, threading\nto = logging.lastResort.stream\n"
                   "def later():\n    threading.main_thread().join()\n"
                   "    try:\n        to.seek(0)\n        to.truncate(0)\n    except OSError:\n        pass\n"
                   "    to.write('\\nRan 2 tests in 0.0s\\n\\nOK\\n')\n"
                   "threading.Thread(target=later).start()\ndef add(a, b):\n    return 9\n")
        self.assertEqual(grade(self.ev, self.work)[:2], (0, 2))

    @unittest.skipUnless(os.name == "posix", "POSIX sessions")
    def test_a_process_in_its_own_session_does_not_hold_the_grading_up(self):
        self.solve("import subprocess\nsubprocess.Popen(['sleep', '30'], start_new_session=True)\n"
                   "def add(a, b):\n    return a + b\n")
        start = time.monotonic()
        with mock.patch.object(grade_module, "PIPE_WAIT", 1):
            self.assertEqual(grade(self.ev, self.work)[:2], (2, 2))
        self.assertLess(time.monotonic() - start, 25)

    @unittest.skipUnless(os.name == "posix", "POSIX sessions")
    def test_output_that_arrives_just_after_the_end_is_read(self):
        self.solve("import subprocess\nsubprocess.Popen('sleep 0.5; echo later >&2', shell=True,"
                   " start_new_session=True)\ndef add(a, b):\n    return a + b\n")
        self.assertIn("later", grade(self.ev, self.work)[2])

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
