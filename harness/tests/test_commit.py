"""A run records the harness commit it started on, and is marked -dirty if
harness/ or evals/ moved while it ran."""
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest import mock

from harness import __main__ as main


def git(repo, *args):
    return subprocess.run(["git", *args], cwd=repo, check=True, capture_output=True,
                          text=True).stdout.strip()


class TestCommitDuring(unittest.TestCase):
    def setUp(self):
        self.repo = Path(tempfile.mkdtemp())
        git(self.repo, "init", "-q")
        git(self.repo, "config", "user.email", "t@example.com")
        git(self.repo, "config", "user.name", "t")
        for d in ("harness", "evals", "results"):
            (self.repo / d).mkdir()
            (self.repo / d / "f").write_text("1")
        git(self.repo, "add", "-A")
        git(self.repo, "commit", "-qm", "one")
        self.start = git(self.repo, "rev-parse", "HEAD")
        patcher = mock.patch.object(main.evalpkg, "ROOT", self.repo)
        patcher.start()
        self.addCleanup(patcher.stop)

    def commit(self, path, text):
        (self.repo / path).write_text(text)
        git(self.repo, "add", "-A")
        git(self.repo, "commit", "-qm", "two")

    def test_unchanged_checkout_records_the_start(self):
        self.assertEqual(main.commit_during(self.start), self.start)

    def test_a_results_only_move_keeps_the_start(self):
        self.commit("results/f", "2")
        self.assertEqual(main.commit_during(self.start), self.start)

    def test_a_harness_move_marks_the_run_dirty(self):
        self.commit("harness/f", "2")
        self.assertEqual(main.commit_during(self.start), self.start + "-dirty")

    def test_an_eval_edit_left_uncommitted_marks_it_dirty(self):
        (self.repo / "evals" / "f").write_text("edited")
        self.assertEqual(main.commit_during(self.start), self.start + "-dirty")


if __name__ == "__main__":
    unittest.main()
