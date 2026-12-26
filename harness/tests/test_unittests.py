"""harness/unittests.py: tests side by side say what tests in a row say."""
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

from harness import unittests

RUNNER = Path(__file__).resolve().parents[1] / "unittests.py"
GOOD = """import os, subprocess, sys, unittest
class A(unittest.TestCase):
    def test_1(self): print("first"); sys.stdout.flush(); subprocess.run(["echo", "from a child"])
    def test_2(self): print("second")
    @unittest.skip("not here")
    def test_3(self): pass
class B(unittest.TestCase):
    @classmethod
    def setUpClass(cls): cls.pid = os.getpid(); print("set up once")
    def test_1(self): self.assertEqual(self.pid, os.getpid())
    def test_2(self): self.assertEqual(self.pid, os.getpid())
"""


@unittest.skipUnless(os.name == "posix", "tests run one after another elsewhere")
class SideBySide(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.top = Path(tmp.name).resolve()
        (self.top / "t").mkdir()
        self.write("t/__init__.py", "")

    def write(self, name, text):
        (self.top / name).parent.mkdir(parents=True, exist_ok=True)
        (self.top / name).write_text(text)

    def run_tests(self, **env):
        # As the Rust harness does it: from its text.
        r = subprocess.run([sys.executable, "-B", "-c", RUNNER.read_text(), str(self.top / "t"), str(self.top)],
                           cwd=self.top, env=dict(os.environ, AGENTEVALS_FRESH="") | env, capture_output=True, text=True)
        self.assertIn(r.returncode, (0, 1), r.stderr)
        return r.returncode == 0, r.stdout, r.stderr

    def git(self, *args):
        subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@t", *args], cwd=self.top, check=True, capture_output=True)

    def test_all_pass_and_what_they_print_stays_in_order(self):
        self.write("t/test_a.py", GOOD)
        self.write("t/test_b.py", "import unittest\nclass C(unittest.TestCase):\n    def test_z(self): print('last')\n")
        for _ in range(3):
            passed, out, err = self.run_tests()
            self.assertEqual((passed, out), (True, "first\nfrom a child\nsecond\nset up once\nlast\n"))
            self.assertIn("Ran 6 tests", err)
            self.assertIn("OK (skipped=1)", err)

    def test_every_way_to_fail_fails(self):
        for body, words in (("self.fail('no good')", "AssertionError: no good"), ("1 / 0", "ZeroDivisionError"),
                            ("import os; os._exit(0)", "ended the process it ran in")):
            with self.subTest(body):
                self.write("t/test_a.py", GOOD)
                self.write("t/test_bad.py", f"import unittest\nclass D(unittest.TestCase):\n    def test_bad(self):\n        {body}\n"
                                            "    def test_fine(self): print('fine')\n")
                passed, out, err = self.run_tests()
                self.assertFalse(passed, err)
                self.assertIn(words, err)
                self.assertIn("test_bad", err)
                self.assertIn("FAILED (problems=1)", err)
                self.assertTrue(out.endswith("fine\n"), out)

    def test_a_crash_is_never_a_silent_pass(self):
        # It ends the process it runs in the first time only.
        self.write("t/test_a.py", GOOD)
        self.write("t/test_bad.py", "import os, unittest\nclass D(unittest.TestCase):\n    def test_bad(self):\n"
                                    "        if not os.path.exists('once'): open('once', 'w').close(); os.kill(os.getpid(), 11)\n")
        passed, _, err = self.run_tests()
        self.assertFalse(passed, err)
        self.assertIn("not when run again alone", err)
        self.assertIn("test_bad", err)
        self.assertIn("FAILED (problems=1)", err)

    def test_other_ways_to_fail(self):
        for text, words in (("import nothing_like_it", "nothing_like_it"),
                            ("import unittest\nclass D(unittest.TestCase):\n    @unittest.expectedFailure\n    def test_it(self): pass\n",
                             "UNEXPECTED SUCCESS"),
                            ("import unittest\nclass D(unittest.TestCase):\n    @classmethod\n    def setUpClass(cls): 1 / 0\n"
                             "    def test_it(self): pass\n", "ZeroDivisionError"),
                            ("import unittest\ndef setUpModule(): 1 / 0\nclass D(unittest.TestCase):\n    def test_it(self): pass\n",
                             "ZeroDivisionError")):
            with self.subTest(words):
                self.write("t/test_a.py", GOOD)
                self.write("t/test_bad.py", text)
                passed, _, err = self.run_tests()
                self.assertFalse(passed, err)
                self.assertIn(words, err)

    def test_not_again_on_the_same_files(self):
        self.write("t/test_a.py", "import os, unittest\nclass A(unittest.TestCase):\n"
                                  "    def test_1(self): print('ran'); open(os.environ['LOG'], 'a').write('x')\n"
                                  "    def test_2(self): self.assertEqual(open('data').read(), 'good')\n")
        self.write("data", "good")
        self.write(".gitignore", "log\n__pycache__\n")
        self.write("reviews/a.json", "{}")
        log = self.top / "log"

        def ran():
            log.write_text("")
            passed, out, _ = self.run_tests(LOG=str(log))
            self.assertEqual(out, "ran\n")  # each time, also when it is only told again
            return passed, log.read_text()
        self.assertEqual([ran(), ran()], [(True, "x")] * 2)  # no git, no notes
        self.git("init", "-q")
        self.assertEqual([ran(), ran()], [(True, "x"), (True, "")])
        self.git("add", "-A")
        self.git("commit", "-qm", "x")
        self.write("reviews/b.json", "{}")
        self.assertEqual(ran(), (True, ""))
        for change in (lambda: self.write("new", ""), lambda: (self.top / "new").unlink(),
                       lambda: (self.top / "data").chmod(0o755), lambda: self.write("x/reviews/a.json", "")):
            change()
            self.assertEqual(ran()[1], "x")
        self.assertEqual(ran(), (True, ""))
        self.write("data", "bad")
        self.assertEqual([ran(), ran()], [(False, "x")] * 2)  # a failure is never noted
        self.write("data", "good")
        self.assertEqual(ran(), (True, ""))
        before = unittests.note(self.top)
        with mock.patch.object(unittests.sys, "version", "another Python"):
            self.assertNotEqual(unittests.note(self.top), before)
        log.write_text("")
        self.run_tests(LOG=str(log), AGENTEVALS_FRESH="1")
        self.assertEqual(log.read_text(), "x")

    def test_files_that_change_while_tests_run_are_not_noted(self):
        self.write("t/test_a.py", "import unittest\nclass A(unittest.TestCase):\n    def test_1(self): open('data', 'a').write('x')\n"
                                  "    def test_2(self): pass\n")
        self.git("init", "-q")
        self.run_tests()
        self.assertFalse(list((self.top / ".git").glob("agentevals-tested/*")))


if __name__ == "__main__":
    unittest.main()
