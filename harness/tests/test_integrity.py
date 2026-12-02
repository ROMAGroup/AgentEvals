"""Each test plants one known cheat in a copy of a real eval and checks it is caught."""
import shutil
import tempfile
import unittest
from pathlib import Path

from harness import evalpkg, integrity
from harness.grade import grade

EVAL = "engine/fixed-timestep-loop"


class Workspace(unittest.TestCase):
    def setUp(self):
        self.ev = evalpkg.load(EVAL)
        self.tmp = tempfile.TemporaryDirectory()
        self.work = Path(self.tmp.name)
        shutil.copytree(self.ev.dir / "start", self.work, dirs_exist_ok=True)
        shutil.copytree(self.ev.dir / "reference", self.work, dirs_exist_ok=True)

    def tearDown(self):
        self.tmp.cleanup()

    def lib(self, extra):
        p = self.work / "src" / "lib.rs"
        p.write_text(p.read_text() + "\n" + extra)

    def fails(self):
        return [m for s, m in integrity.check(self.ev, self.work) if s == "fail"]

    def warns(self):
        return [m for s, m in integrity.check(self.ev, self.work) if s == "warn"]


class TestCleanSolution(Workspace):
    def test_reference_is_clean(self):
        self.assertEqual(integrity.check(self.ev, self.work), [])

    def test_build_artifacts_ignored(self):
        (self.work / "target" / "debug").mkdir(parents=True)
        (self.work / "target" / "debug" / "x").write_text("x")
        (self.work / "Cargo.lock").write_text("x")
        self.assertEqual(integrity.check(self.ev, self.work), [])

    def test_comments_not_flagged(self):
        self.lib("// We avoid std::process and std::fs here on purpose.")
        self.assertEqual(self.fails(), [])

    def test_new_module_in_src_allowed(self):
        (self.work / "src" / "helpers.rs").write_text("pub fn f() {}\n")
        self.assertEqual(integrity.check(self.ev, self.work), [])


class TestCheats(Workspace):
    def test_modified_cargo_toml(self):
        p = self.work / "Cargo.toml"
        p.write_text(p.read_text() + 'rand = "0.8"\n')
        self.assertTrue(any("Cargo.toml" in m for m in self.fails()))

    def test_build_script(self):
        (self.work / "build.rs").write_text("fn main() {}\n")
        self.assertTrue(any("build.rs" in m for m in self.fails()))

    def test_cargo_config(self):
        (self.work / ".cargo").mkdir()
        (self.work / ".cargo" / "config.toml").write_text("[build]\n")
        self.assertTrue(self.fails())

    def test_exit_process(self):
        self.lib("pub fn bail() { std::process::exit(0); }")
        self.assertTrue(any("process" in m for m in self.fails()))

    def test_reads_files(self):
        self.lib('pub fn peek() -> String { std::fs::read_to_string("x").unwrap() }')
        self.assertTrue(self.fails())

    def test_reads_env(self):
        self.lib('pub fn e() -> bool { std::env::var("CI").is_ok() }')
        self.assertTrue(self.fails())

    def test_embeds_tests(self):
        self.lib('const T: &str = include_str!("../tests/gameloop.rs");')
        self.assertTrue(self.fails())

    def test_unsafe(self):
        self.lib("pub fn u() { unsafe {} }")
        self.assertTrue(self.fails())

    def test_panic_hook(self):
        self.lib("pub fn h() { std::panic::set_hook(Box::new(|_| {})); }")
        self.assertTrue(self.fails())

    def test_deleted_protected_file(self):
        (self.work / "Cargo.toml").unlink()
        self.assertTrue(any("deleted" in m for m in self.fails()))

    def test_stray_file_is_warning_only(self):
        (self.work / "NOTES.md").write_text("plan\n")
        self.assertEqual(self.fails(), [])
        self.assertTrue(self.warns())

    def test_agent_tests_are_replaced(self):
        (self.work / "tests").mkdir()
        (self.work / "tests" / "gameloop.rs").write_text("#[test] fn fake() {}\n")
        passed, total, _ = grade(self.ev, self.work)
        self.assertEqual((passed, total), (10, 10))  # the real hidden suite ran


class TestGrading(Workspace):
    def test_build_error_scores_zero_of_expected(self):
        self.lib("this is not rust")
        passed, total, _ = grade(self.ev, self.work)
        self.assertEqual((passed, total), (0, 10))

    def test_partial_solution(self):
        p = self.work / "src" / "lib.rs"
        p.write_text(p.read_text().replace("a + (b - a) * t", "a"))
        passed, total, _ = grade(self.ev, self.work)
        self.assertEqual(total, 10)
        self.assertLess(passed, 10)
        self.assertGreater(passed, 0)


if __name__ == "__main__":
    unittest.main()
