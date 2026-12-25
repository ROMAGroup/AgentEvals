import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest import mock

from harness import evalpkg
from harness.grade import GRADERS


class TestEvalPackages(unittest.TestCase):
    def test_every_eval_loads(self):
        ids = evalpkg.all_ids()
        self.assertGreater(len(ids), 0)
        for eid in ids:
            ev = evalpkg.load(eid)
            self.assertIn(ev.language, GRADERS, "every eval language needs a grader")
            self.assertTrue(ev.prompt.strip())

    def test_ids_use_forward_slashes(self):
        # On Windows, str(Path) gave "engine\\x", which failed eval.toml's id
        # check and broke every harness command there.
        for eid in evalpkg.all_ids():
            self.assertNotIn("\\", eid)
            self.assertEqual(eid.count("/"), 1)

    def test_changed_file_with_non_ascii_name_selects_its_eval(self):
        # git quotes such paths ("evals/.../\\303\\251t\\303\\251.rs") unless told not to.
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            git = lambda *a: subprocess.run(["git", "-C", d, *a], check=True, capture_output=True)
            git("init", "-q")
            (root / "evals/engine/x/tests").mkdir(parents=True)
            (root / "evals/engine/x/eval.toml").write_text("")
            git("add", "-A")
            git("-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "base")
            (root / "evals/engine/x/tests/\u00e9t\u00e9.rs").write_text("")
            with mock.patch.object(evalpkg, "ROOT", root), \
                    mock.patch.object(evalpkg, "EVALS", root / "evals"):
                self.assertEqual(evalpkg.changed_ids("HEAD"), ["engine/x"])

    def test_a_new_rust_version_selects_every_eval(self):
        with tempfile.TemporaryDirectory() as d:
            git = lambda *a: subprocess.run(["git", "-C", d, *a], check=True, capture_output=True)
            git("init", "-q")
            git("-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "base", "--allow-empty")
            with mock.patch.object(evalpkg, "ROOT", Path(d)), \
                    mock.patch.object(evalpkg, "all_ids", lambda: ["engine/x", "engine/y"]):
                self.assertEqual(evalpkg.changed_ids("HEAD"), [])
                (Path(d) / "rust-toolchain.toml").write_text("")
                self.assertEqual(evalpkg.changed_ids("HEAD"), ["engine/x", "engine/y"])

    def test_template_is_not_an_eval(self):
        self.assertFalse(any(i.startswith("_") for i in evalpkg.all_ids()))


if __name__ == "__main__":
    unittest.main()
