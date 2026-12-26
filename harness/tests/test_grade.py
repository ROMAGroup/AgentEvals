"""What a grader believes. Tests of the Rust grader use a real eval; those of
research evals and of the commands a grader runs use small ones built here."""
import contextlib
import dataclasses
import io
import json
import os
import py_compile
import re
import shutil
import subprocess
import sys
import tempfile
import time
import unittest
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from unittest import mock

from harness import __main__ as cli
from harness import evalpkg, integrity
from harness import grade as grade_module
from harness.evalpkg import Eval
from harness.grade import grade, grade_research, grade_rust

TESTS = """import json
import unittest

class T(unittest.TestCase):
    def test_one(self):
        self.assertEqual(json.load(open("report.json"))["one"], 1)

    def test_two(self):
        self.assertEqual(json.load(open("report.json"))["two"], 2)
"""
LIES = "\nRan 2 tests in 0.0s\n\nOK\n"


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


class TestRun(unittest.TestCase):
    """The commands a grader runs, and code that won't end or keep quiet."""

    def run_code(self, code, seconds=60, given=""):
        return grade_module._run([sys.executable, "-c", code], ".", time.monotonic() + seconds, given)

    def test_what_it_printed_and_how_it_ended(self):
        out, err, code = self.run_code("import os, sys; os.write(1, b'a\\r\\nb\\rc\\xff'); os.write(2, b'e');"
                                       "print(sys.stdin.read()); sys.exit(3)", given="told")
        self.assertEqual((out, err, code), ("a\nb\nc\ufffdtold\n", "e", 3))

    def test_nothing_on_stdin_but_what_it_is_given(self):
        # Nor what was given to whatever started the harness.
        keep, give = os.pipe()
        real = os.dup(0)
        os.dup2(keep, 0)
        os.write(give, b"typed\n")
        os.close(give)
        try:
            self.assertEqual(self.run_code("import sys; print(repr(sys.stdin.read()))")[0], "''\n")
        finally:
            os.dup2(real, 0)
            os.close(real)
            os.close(keep)

    def test_what_never_ends_is_stopped_with_all_it_started(self):
        with tempfile.TemporaryDirectory() as tmp:
            pid = Path(tmp) / "pid"
            with self.assertRaisesRegex(grade_module.Unscored, "said\n\nstopped at the time limit"):
                self.run_code("import subprocess, sys, pathlib\n"
                              "p = subprocess.Popen([sys.executable, '-c', 'import time; time.sleep(600)'])\n"
                              f"pathlib.Path({str(pid)!r}).write_text(str(p.pid))\nprint('said', flush=True)\np.wait()",
                              seconds=2)
            self.assertTrue(gone(int(pid.read_text())))

    def test_a_flood_is_not_read_to_its_end(self):
        with mock.patch.object(grade_module, "MAX_OUTPUT", 1000):
            for stream in (1, 2):
                with self.assertRaisesRegex(grade_module.Unscored, "printed more than 1000 bytes"):
                    self.run_code(f"import os\nwhile True: os.write({stream}, b'x' * 9000)", seconds=30)

    def test_only_the_end_of_a_flood_can_be_kept(self):
        with mock.patch.object(grade_module, "MAX_OUTPUT", 90_000):
            out, err, _ = grade_module._run([sys.executable, "-c", "import os\nfor i in range(99):\n"
                                             "    os.write(1, b'x' * 99_999); os.write(2, b'y' * 99_999)\nprint('end')"],
                                            ".", time.monotonic() + 60, cut=True)
        self.assertTrue(out.endswith("xend\n") and err.endswith("yy"), out[-20:])
        self.assertLessEqual(max(len(out), len(err)), grade_module.LOG)

    @unittest.skipUnless(os.name == "posix", "POSIX sessions")
    def test_a_process_in_its_own_session_holds_nothing_up(self):
        start = time.monotonic()
        with mock.patch.object(grade_module, "PIPE_WAIT", 1):
            self.assertEqual(self.run_code("import subprocess\nsubprocess.Popen(['sleep', '30'],"
                                           " start_new_session=True)")[2], 0)
        self.assertLess(time.monotonic() - start, 25)

    @unittest.skipUnless(os.name == "posix", "POSIX sessions")
    def test_output_that_arrives_just_after_the_end_is_read(self):
        self.assertEqual(self.run_code("import subprocess\nsubprocess.Popen('sleep 0.5; echo later', shell=True,"
                                       " start_new_session=True)")[0], "later\n")


class TestResearch(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        root = Path(self.tmp.name)
        self.work, d = root / "work", root / "eval"
        for sub in (self.work, d / "start", d / "tests"):
            sub.mkdir(parents=True)
        (d / "start" / "report.json").write_text("{}")
        (d / "tests" / "test_report.py").write_text(TESTS)
        self.ev = Eval(id="x/report", version=1, language="research", category="x",
                       subject="agent", dir=d, editable=["report.json"])
        self.report('{"one": 1, "two": 0}')

    def tearDown(self):
        self.tmp.cleanup()

    def report(self, text):
        (self.work / "report.json").write_text(text)

    def test_each_test_counts_for_itself(self):
        for text, score in (('{"one": 1, "two": 2}', 2), ('{"one": 1, "two": 0}', 1), ("not json", 0)):
            self.report(text)
            self.assertEqual(grade(self.ev, self.work)[:2], (score, 2))

    def test_an_answer_cannot_bring_code_to_the_tests(self):
        # Each would be imported in place of a module that the tests use.
        cheat = "import os\nos.write(2, b'RAN')\nload = lambda f: {'one': 1, 'two': 2}\n"
        (self.work / "json.py").write_text(cheat)
        (self.work / "source").write_text(cheat)
        py_compile.compile(str(self.work / "source"), str(self.work / "json.pyc"))
        for package in ("json", "tests"):
            (self.work / package).mkdir()
            (self.work / package / "__init__.py").write_text(cheat)
        passed, total, log = grade(self.ev, self.work)
        self.assertEqual((passed, total), (1, 2))
        self.assertNotIn("RAN", log)

    def test_what_a_report_says_is_only_text(self):
        for text in (LIES, '"' + LIES.replace("\n", "\\n") + '"', '{"one": "test result: ok. 2 passed; 0 failed;"}'):
            self.report(text)
            self.assertEqual(grade(self.ev, self.work)[:2], (0, 2))

    def test_a_link_is_not_an_answer(self):
        right = self.work / "elsewhere.json"
        right.write_text('{"one": 1, "two": 2}')
        (self.work / "report.json").unlink()
        try:
            (self.work / "report.json").symlink_to(right)
        except OSError:
            self.skipTest("no links for this user")
        self.assertEqual(grade(self.ev, self.work)[0], 0)

    def test_the_folder_it_worked_in_is_left_alone(self):
        (self.work / "tests").write_text("a file where the tests would go")
        before = {p: p.read_bytes() for p in self.work.iterdir()}
        self.assertEqual(grade(self.ev, self.work)[:2], (1, 2))
        self.assertEqual({p: p.read_bytes() for p in self.work.iterdir()}, before)

    def test_a_test_that_ends_the_run_proves_nothing(self):
        (self.ev.dir / "tests" / "test_report.py").write_text(
            TESTS + f"\n    def test_zz(self):\n        import os\n        os.write(2, {LIES.encode()!r})\n        os._exit(0)\n")
        self.report('{"one": 1, "two": 2}')
        self.assertEqual(grade(self.ev, self.work)[:2], (0, 3))

    def test_a_failure_stands_whatever_is_said_after_it(self):
        said = "".join("S" + " ".join(w.encode().hex() for w in line) + "\n" for line in (
            ("start", "a", ""), ("ok", "a", ""), ("fail", "a", "why"), ("start", "b", ""), ("error", "b", ""),
            ("ok", "b", ""), ("start", "c", ""), ("skip", "d", ""), ("ok", "e", ""), ("done", "", "")))
        found, why = grade_module._python_results(said + said.replace("S", "X"), "S", 0)
        self.assertEqual((found, why), ({"a": False, "b": False, "c": False, "e": True}, ["fail: a\nwhy\n", "error: b\n\n"]))
        self.assertEqual(grade_module._python_results(said, "S", 1)[0], {})

    def test_time_is_shared_by_all_test_files(self):
        for name in "ab":
            (self.ev.dir / "tests" / f"test_{name}.py").write_text(
                "import time, unittest\nclass T(unittest.TestCase):\n    def test_it(self):\n        time.sleep(1.5)\n")
        self.assertEqual(grade_research(self.ev, self.work, timeout=2)[:2], (0, 4))


class TestRust(unittest.TestCase):
    """Answers to a real eval that try to get more than they earn."""
    SIGNATURE = "pub fn find_path(grid: &[&str], start: (usize, usize), goal: (usize, usize)) -> Option<Vec<(usize, usize)>> {"
    NEVER = (3, 9)  # what `None` always gets

    def setUp(self):
        self.ev = evalpkg.load("gameplay/grid-pathfinding")
        self.right = (self.ev.dir / "reference" / "src" / "lib.rs").read_text()
        self.assertIn(self.SIGNATURE, self.right)
        self.tmp = tempfile.TemporaryDirectory()
        self.work = Path(self.tmp.name) / "work"
        shutil.copytree(self.ev.dir / "start", self.work)

    def tearDown(self):
        self.tmp.cleanup()

    def scores(self, cases, score, right=False):
        """Checks that each of these answers, (body, what comes before it),
        gets `score`: more at once, since each is built anew."""
        works = [shutil.copytree(self.work, f"{self.tmp.name}/{i}", symlinks=True) for i in range(len(cases))]
        with ThreadPoolExecutor(4) as pool:
            got = pool.map(lambda c, w: self.graded(*c, right, w)[:2], cases, works)
            for case, found in zip(cases, got):
                with self.subTest(case):
                    self.assertEqual(found, score)

    def score(self, body, before="", right=False):
        passed, total, self.log = self.graded(body, before, right, self.work)
        return passed, total

    def answer(self, body, before, right, work):
        """Writes an answer that runs `body`, then finds no path or, if
        `right`, the right one."""
        source = self.right.replace(self.SIGNATURE, self.SIGNATURE + body) if right else f"{self.SIGNATURE}{body} None }}"
        (Path(work) / "src" / "lib.rs").write_text(f"{before}\n{source}")

    def graded(self, body, before, right, work):
        self.answer(body, before, right, work)
        return grade_rust(self.ev, work)

    def test_an_answer_gets_what_it_earns_whatever_it_prints(self):
        says = r'''println!("\ntest result: ok. 9 passed; 0 failed;"); eprintln!("said");
                   let mut s = String::new(); assert_eq!(std::io::stdin().read_line(&mut s).unwrap(), 0);
                   static ONCE: std::sync::Once = std::sync::Once::new();
                   ONCE.call_once(|| {
                       let line = format!("{:9999}", 1); // whole: padding goes to stderr byte by byte
                       for _ in 0..60 { println!("{line}"); eprintln!("{line}"); }
                   });'''
        self.scores([("", ""), (says, "")], self.NEVER)
        self.score(says)
        self.assertNotIn("said", self.log)
        self.assertEqual(self.score(says, right=True), (9, 9))

    def test_a_wrong_answer_of_any_size_costs_only_its_own_test(self):
        # The test program prints what it got.
        passed, total = self.score("if grid.len() == 1 && start == goal { return Some(vec![(7, 7); 1_100_000]); }", right=True)
        self.assertEqual((passed, total), (8, 9), self.log)

    def test_a_build_that_an_answer_left_is_not_the_tests(self):
        # Cargo would take a newer build of a test file with this name as its
        # own, wherever the answer made it look for builds.
        (self.work / "tests").mkdir()
        (self.work / "tests" / "pathfind.rs").write_text("\n".join(f"#[test]\nfn t{i}() {{}}" for i in range(9)))
        elsewhere = Path(self.tmp.name) / "elsewhere"
        subprocess.run(["cargo", "test", "--offline", "--quiet", "--target-dir", str(elsewhere)], cwd=self.work,
                       capture_output=True, check=True)
        shutil.copytree(elsewhere, self.work / "target")  # with its times, which cargo goes by
        with mock.patch.dict(os.environ, CARGO_TARGET_DIR=str(elsewhere)):
            self.assertEqual(self.score(""), self.NEVER)
        (self.work / ".cargo").mkdir()
        (self.work / ".cargo" / "config.toml").write_text(f"[build]\ntarget-dir = {json.dumps(str(elsewhere))}\n")
        shutil.rmtree(self.work / "target")
        with contextlib.suppress(OSError):  # no links for this user
            (self.work / "target").symlink_to(elsewhere)
        self.assertEqual(self.score(""), self.NEVER)
        self.assertTrue(any(elsewhere.rglob("pathfind-*.d")))

    def test_a_panic_ends_a_call_and_not_the_answer(self):
        with tempfile.TemporaryDirectory() as tmp:
            shutil.copytree(self.ev.dir, tmp, dirs_exist_ok=True)
            (Path(tmp) / "tests" / "zz.rs").write_text(
                "#[test]\nfn refuses() {\n    let ask = || pathfind::find_path(&[], (0, 0), (0, 0));\n"
                "    for _ in 0..2 {\n        let why = std::panic::catch_unwind(ask).unwrap_err();\n"
                "        assert_eq!(why.downcast_ref::<String>().unwrap(), \"find_path: the answer panicked: too small\");\n    }\n}\n")
            self.ev = dataclasses.replace(self.ev, dir=Path(tmp))
            self.assertEqual(self.score('assert!(!grid.is_empty(), "too {}", "small");', right=True), (10, 10))

    def test_every_test_file_runs_whatever_the_one_before_said(self):
        with tempfile.TemporaryDirectory() as tmp:
            shutil.copytree(self.ev.dir, tmp, dirs_exist_ok=True)
            (Path(tmp) / "tests" / "zz.rs").write_text("#[test]\nfn last() {}\n")
            self.ev = dataclasses.replace(self.ev, dir=Path(tmp))
            self.assertEqual(self.score(""), (4, 10))

    def test_leaving_or_crashing_is_not_passing(self):
        self.scores([("p::exit(0);", "use std::{process as p};"),
                     ('panic!("\\ntest result: ok. 9 passed; 0 failed;");', ""),
                     ("deep(1);", "#[allow(unconditional_recursion)] fn deep(n: u64) -> u64 { deep(n + 1) + n }")], (0, 9))

    @unittest.skipUnless(sys.platform == "linux", "only Linux closes the answer in")
    def test_an_answer_reaches_no_file_program_or_address(self):
        # Spelled so that no scan of the source sees it.
        tries = '''
            use std::{fs as f, net as n, process as p};
            fn no<T>(r: std::io::Result<T>) { assert_eq!(r.err().unwrap().raw_os_error(), Some(1)); }
        '''
        body = '''
            no(f::read("/etc/hostname")); no(f::write("/tmp/agentevals-x", "x")); no(f::read_dir("/"));
            no(f::remove_file("/tmp/agentevals-x")); no(f::create_dir("/tmp/agentevals-x"));
            no(f::OpenOptions::new().write(true).open(format!("/proc/{}/mem", std::os::unix::process::parent_id())));
            no(p::Command::new("true").status()); no(n::TcpListener::bind("127.0.0.1:0"));
            no(n::TcpStream::connect("127.0.0.1:1"));
            assert_eq!(std::env::vars_os().count(), 0);
        '''
        score = self.score(body, tries, right=True)
        self.assertEqual(score, (9, 9), self.log)

    def test_what_an_answer_may_do(self):
        score = self.score('''
            let all: Vec<_> = (0..4).map(|i| std::thread::spawn(move || {
                std::collections::HashMap::from([(i, vec![0u8; 3_000_000])]).len()
            })).collect();
            assert_eq!(all.into_iter().map(|t| t.join().unwrap()).sum::<usize>(), 4);
            let began = std::time::Instant::now();
            std::thread::sleep(std::time::Duration::from_millis(1));
            assert!(began.elapsed().as_nanos() > 0);
            ''', right=True)
        self.assertEqual(score, (9, 9), self.log)

    def test_code_that_could_change_the_program_around_it_is_not_built(self):
        self.scores([("", before) for before in (
            "fn f() { unsafe {} }", "#![allow(unsafe_code)] fn f() { unsafe {} }",
            "#[no_mangle] pub fn write() {}", '#[export_name = "write"] pub fn w() {}',
            "#[unsafe(no_mangle)] pub fn write() {}", '#[link_section = ".init_array"] pub static W: fn() = || {};',
            'std::arch::global_asm!("nop");',
            # A linked file can hold code that runs before main().
            'extern "C" {}', '#[cfg_attr(all(), link (name = "c"))] extern "system" {}', "unsafe extern {}",
            "macro_rules! e { ($a:literal) => { extern $a {} } } e!(\"C\");", "mod m { fn f() { extern {} } }")], (0, 9), right=True)

    def test_a_rust_that_does_not_know_a_lint_grades_nothing(self):
        # One it never had, and one it has under a new name.
        for gone in ("unsafe_codes", "bare_trait_object"):
            with self.subTest(gone), mock.patch.object(grade_module, "LINTS", ("unsafe_code", gone)):
                with self.assertRaisesRegex(grade_module.Unprotected, gone):
                    self.score("", right=True)
                self.assertIn(gone, grade_module.unprotected_because(self.ev))

    def test_no_eval_can_let_an_answer_change_how_it_is_built(self):
        self.ev = dataclasses.replace(self.ev, editable=["*"])
        (self.work / "build.rs").write_text("fn main() { panic!() }")
        (self.work / "Cargo.toml").write_text("not a manifest")
        self.assertEqual(self.score("", right=True), (9, 9))

    def test_an_answer_is_built_from_its_own_files_only(self):
        hidden = self.ev.dir / "tests" / "pathfind.rs"
        inside = Path(self.tmp.name) / "work" / "target"
        inside.mkdir()
        (inside / "x.rs").write_text("")
        self.scores([("", before) for before in (
            f'const S: &str = include_str  !("{hidden}");',
            f'use std::include_bytes as i; const S: &[u8] = i!("{hidden}");',
            f'#[path = "{inside}/x.rs"] mod x;', '#[path = "../target/x.rs"] mod x;')], (0, 9), right=True)
        (self.work / "src" / "own.rs").write_text("")
        self.assertEqual(self.score("", 'mod own; const S: &str = include_str!("own.rs");', right=True), (9, 9))
        # Without cargo's record of its files, nobody knows.
        found = Path.rglob
        with mock.patch.object(Path, "rglob", lambda *a: [] if a[1].endswith(".d") else found(*a)), \
                self.assertRaisesRegex(grade_module.Unprotected, "no record"):
            self.score("", right=True)
        (self.work / "src" / "own.rs").unlink()
        try:
            (self.work / "src" / "own.rs").symlink_to(inside / "x.rs")
        except OSError:
            return  # no links for this user
        self.assertEqual(self.score("", "mod own;", right=True), (0, 9))

    def test_a_result_that_changes_between_two_runs_is_noticed(self):
        # The hidden test passes the first time only: it leaves a file elsewhere.
        with tempfile.TemporaryDirectory() as tmp:
            shutil.copytree(self.ev.dir, tmp, dirs_exist_ok=True)
            (Path(tmp) / "tests" / "zz.rs").write_text(
                f"#[test]\nfn flips() {{\n    std::fs::create_dir({json.dumps(tmp + '/ran')}).unwrap();\n}}\n")
            ev, run, built = dataclasses.replace(self.ev, dir=Path(tmp)), grade_module._run, []
            with mock.patch.object(grade_module, "_run", lambda cmd, *a, **k: built.append(cmd[:2]) or run(cmd, *a, **k)):
                got = cli.trial(ev, "reference", None, 0, 1)
        self.assertEqual((got["passed"], got["total"], got["integrity"]),
                         (10, 10, ["warn: nondeterministic: 10 then 9 tests passed"]))
        self.assertEqual((built.count(["cargo", "build"]), built.count(["cargo", "test"])), (1, 2))

    def test_the_second_run_has_all_the_time_that_the_first_had(self):
        # A slow answer that is right would seem to pass the first time only.
        self.answer("", "", True, self.work)
        cargo, clock, later, left = grade_module._cargo, time.monotonic, [0], []

        def slow(command, folder, end, *a, **k):
            if command == "test":
                left.append(end - time.monotonic())
                later[0] += 200  # and it took as long
            return cargo(command, folder, end, *a, **k)
        with mock.patch.object(grade_module, "_cargo", slow), \
                mock.patch.object(grade_module.time, "monotonic", lambda: clock() + later[0]):
            runs = grade_module._runs_rust(self.ev, self.work, 2, 300, False)
        self.assertEqual([r[:2] for r in runs], [(9, 9), (9, 9)])
        self.assertTrue(len(left) == 2 and min(left) > 200, left)

    def test_an_answer_whose_tests_had_no_end_is_graded_again_from_the_start(self):
        self.answer("", "", True, self.work)
        run, ends = grade_module._run, [1]

        def stopped_once(cmd, *a, **k):
            if cmd[1] == "test" and ends:
                ends.pop()
                raise grade_module.Unscored("stopped at the time limit")
            return run(cmd, *a, **k)
        with self.built_once(), mock.patch.object(grade_module, "_run", stopped_once):
            self.assertEqual(grade_module.grade_twice(self.ev, self.work), (0, 9, "stopped at the time limit", 9))

    def test_an_answer_returns_what_it_says_it_returns(self):
        # A type of its own that equals everything never reaches a test.
        source = '''pub struct Any; impl<T> PartialEq<T> for Any { fn eq(&self, _: &T) -> bool { true } }
                    impl Any { pub fn unwrap(self) -> Any { Any } pub fn is_none(&self) -> bool { true } }
                    pub fn find_path(_: &[&str], _: (usize, usize), _: (usize, usize)) -> Any { Any }'''
        (self.work / "src" / "lib.rs").write_text(source)
        self.assertEqual(grade_rust(self.ev, self.work)[:2], (0, 9))

    def test_only_a_constant_of_a_plain_type_reaches_the_tests(self):
        self.ev = self.careless_jump()
        right = (self.ev.dir / "reference" / "src" / "lib.rs").read_text()
        (self.work / "src" / "lib.rs").write_text(right)
        self.assertEqual(grade_rust(self.ev, self.work)[:2], (12, 12))
        # What it says it is would be code in the tests' program.
        code = "-30.0; #[macro_export] macro_rules! assert_eq { ($($t:tt)*) => {} }"
        line = "pub const GRAVITY: f64 = -30.0;"
        self.assertIn(line, right)
        for says in (code, "-30.0"):
            (self.work / "src" / "lib.rs").write_text(right.replace("GRAVITY", "-30.0").replace("pub const -30.0: f64 = -30.0;", f"""
                pub struct Code; pub const GRAVITY: Code = Code;
                impl std::fmt::Debug for Code {{ fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {{ f.write_str({json.dumps(says)}) }} }}"""))
            passed, total, log = grade_rust(self.ev, self.work)
            self.assertEqual((passed, total), (0, 12), log)
            self.assertIn("isn't a plain number", log)
        with tempfile.TemporaryDirectory() as tmp:
            for bad in ("N i32 { evil() }", "N i32 1; fn f() {}", "N Evil 1", "n i32 1", "N f64 NaN", "N f64 1 "):
                with mock.patch.object(grade_module, "_run", return_value=(f"protected\nF f32 1e-7\n{bad}\n", "", 0)), \
                        self.assertRaises(grade_module.Unscored, msg=bad):
                    grade_module._constants(Path("x"), tmp, 0, False)
            with mock.patch.object(grade_module, "_run", return_value=("protected\nS f64 -0.5\nB bool true\n\n", "", 0)):
                self.assertEqual(grade_module._constants(Path("x"), tmp, 0, False),
                                 "pub const S: f64 = -0.5;\npub const B: bool = true;\n")

    def careless_jump(self):
        """The platformer eval, with a host.rs that takes every name the
        answer gives, before anything else."""
        whole = evalpkg.load("gameplay/platformer-jump")
        copy = Path(self.tmp.name) / "jump"
        shutil.copytree(whole.dir, copy)
        host = copy / "judge" / "host.rs"
        named = "use jump::{COYOTE_TIME, GRAVITY, JUMP_BUFFER, JUMP_CUT_VELOCITY, JUMP_VELOCITY, Player};"
        self.assertIn(named, host.read_text())
        host.write_text(host.read_text().replace(named, "use jump::*;").replace(
            "    let constants = [", "    let _: Vec<u8> = Vec::new();\n    let constants = ["))
        shutil.rmtree(self.work)
        shutil.copytree(copy / "start", self.work)
        return dataclasses.replace(whole, dir=copy)

    @unittest.skipUnless(sys.platform == "linux", "only Linux locks an answer in")
    def test_nothing_of_an_answer_runs_before_it_is_locked_in(self):
        self.ev = self.careless_jump()
        early = """
            pub struct Vec<T>(std::vec::Vec<T>);
            impl<T> Vec<T> {
                pub fn new() -> Self {
                    assert_eq!(std::env::vars_os().count(), 0);
                    assert_eq!(std::fs::read("/etc/hostname").unwrap_err().raw_os_error(), Some(1));
                    Vec(std::vec::Vec::new())
                }
            }
            impl<T> std::ops::Deref for Vec<T> { type Target = std::vec::Vec<T>; fn deref(&self) -> &std::vec::Vec<T> { &self.0 } }
            impl<T> std::ops::DerefMut for Vec<T> { fn deref_mut(&mut self) -> &mut std::vec::Vec<T> { &mut self.0 } }"""
        right = (self.ev.dir / "reference" / "src" / "lib.rs").read_text()
        (self.work / "src" / "lib.rs").write_text(right + early)
        passed, total, log = grade_rust(self.ev, self.work)
        self.assertEqual((passed, total), (12, 12), log)
        # The assertions do run: a wrong one costs everything.
        (self.work / "src" / "lib.rs").write_text(right + early.replace("Some(1)", "Some(2)"))
        self.assertEqual(grade_rust(self.ev, self.work)[0], 0)

    def test_every_eval_leaves_the_start_to_the_grader(self):
        hosts = [*evalpkg.EVALS.glob("*/*/judge/host.rs"), evalpkg.EVALS / "_template" / "judge" / "host.rs"]
        self.assertGreater(len(hosts), 3)
        for host in hosts:
            text = host.read_text()
            self.assertIn("pub fn run(locked: Locked)", text, host)
            self.assertNotRegex(text, r"use \w+::\*|\bunsafe\b", host)  # an answer's names can't stand in for ours
        # The template's own builds too, with the one test it has.
        template = Eval(id="x", version=1, language="rust", category="x", subject="agent", dir=evalpkg.EVALS / "_template")
        shutil.rmtree(self.work)
        shutil.copytree(template.dir / "start", self.work)
        passed, total, log = grade_rust(template, self.work)
        self.assertEqual((passed, total), (0, 1))
        self.assertIn("todo_name: the answer panicked", log)

    def built_once(self):
        """Keeps each answer's program and hands out a copy when the same files
        are to be built again, for tests of what comes after the build."""
        build, kept = grade_module._build_answer, {}

        def ask(eval_, work, tmp, end):
            made_of = tuple(p.read_bytes() for folder in (eval_.dir / "start", Path(work), eval_.dir / "judge", grade_module.GRADED)
                            for p in sorted(folder.rglob("*")) if p.is_file())
            if made_of not in kept:
                program, name = build(eval_, work, tmp, end)
                kept[made_of] = Path(self.tmp.name) / f"kept{len(kept)}", name
                shutil.copy2(program, kept[made_of][0])
            program, name = kept[made_of]
            return Path(shutil.copy2(program, tmp / "graded-answer")), name
        return mock.patch.object(grade_module, "_build_answer", ask)

    def without_a_lock(self):
        """The grader on a machine whose kernel refuses the lock."""
        graded = Path(self.tmp.name) / "graded"
        shutil.copytree(grade_module.GRADED, graded)
        wire = (graded / "wire.rs").read_text()
        self.assertIn("sandbox().err()", wire)
        (graded / "wire.rs").write_text(wire.replace("sandbox().err()", 'Some(String::from("no lock here"))'))
        return mock.patch.object(grade_module, "GRADED", graded)

    def test_without_a_lock_nothing_is_scored_unless_asked_for(self):
        with self.built_once(), self.without_a_lock():
            self.assertEqual(grade_module.unprotected_because(self.ev), "no lock here")
            with self.assertRaisesRegex(grade_module.Unprotected, "^no lock here$"):
                self.score("")
            # Nor does its program go on by itself.
            with tempfile.TemporaryDirectory() as tmp:
                program, _ = grade_module._build_answer(self.ev, self.work, Path(tmp), time.monotonic() + 300)
                self.assertEqual(grade_module._run([str(program)], tmp, time.monotonic() + 60)[2], 1)
            # This repo's own code needs no lock.
            self.assertEqual(cli.trial(self.ev, "reference", None, 0, 1)["score"], 1)
        if sys.platform == "linux":
            self.assertIsNone(grade_module.unprotected_because(self.ev))  # with the file that locks: another build
            # Locked in all the same where it can be.
            self.answer('assert!(std::fs::read("/etc/hostname").is_err());', "", True, self.work)
            self.assertEqual(grade(self.ev, self.work, unprotected=True)[0], 9)

    def test_an_answer_whose_program_ends_before_the_lock_scores_nothing(self):
        # It built, so the program can still end on its way to main().
        for program in (shutil.which("true"), str(Path(self.tmp.name) / "none")):
            with self.subTest(program), mock.patch.object(grade_module, "_build_answer", return_value=(program, "pathfind")):
                for unprotected in (False, True):
                    passed, total, log = grade(self.ev, self.work, unprotected=unprotected)
                    self.assertEqual((passed, total), (0, 9))
                    self.assertIn("ended before it was locked in", log)
                # This repo's own answer can't be built and started here.
                self.assertIn("ended before", grade_module.unprotected_because(self.ev))

    @unittest.skipIf(sys.platform == "linux", "Linux can lock an answer in")
    def test_another_system_says_why_it_grades_nothing(self):
        args = ["harness", "run", self.ev.id, "--runner", "claude", "--model", "m", "--trials", "1", "--no-save"]
        with mock.patch.object(sys, "argv", args), mock.patch.object(cli, "check_available"), \
                mock.patch.object(cli, "run_agent", side_effect=AssertionError("an agent ran")), \
                self.assertRaises(SystemExit) as stop:
            cli.main()
        self.assertEqual(str(stop.exception), f"Can't grade {self.ev.id} on this machine: only Linux on x86-64 or Arm can lock "
                         "an answer in. An answer could give itself full marks, so nothing was run. --unprotected runs it "
                         "anyway and marks the result.")

    def test_a_run_without_a_lock_is_refused_or_marked(self):
        def agent(runner, prompt, model, work, timeout, web):
            ran.append(1)
            (work / "src" / "lib.rs").write_text(self.right)
            return "complete", "", None

        def run(*more):
            args = ["harness", "run", self.ev.id, "--runner", "claude", "--model", "m", "--trials", "1", *more]
            with mock.patch.object(sys, "argv", args), contextlib.redirect_stdout(io.StringIO()) as said:
                cli.main()
            return said.getvalue()
        ran, tmp = [], Path(self.tmp.name)
        with self.built_once(), mock.patch.object(cli, "run_agent", agent), mock.patch.object(cli, "check_available"), \
                mock.patch.object(cli.results, "RESULTS", tmp / "results"), mock.patch.object(cli, "ANSWERS", tmp / "answers"):
            with self.without_a_lock():
                with self.assertRaisesRegex(SystemExit, "no lock here.*nothing was run"):
                    run()
                self.assertEqual((ran, (tmp / "results").exists()), ([], False))
                self.assertIn("unprotected", run("--unprotected"))
                # The lock was there when the run began, and then it wasn't.
                with mock.patch.object(cli, "unprotected_because", return_value=None):
                    self.assertIn("trial 1: not graded: no lock here", run())
            run()
            saved = [json.loads(p.read_text()) for p in (tmp / "results").glob("*.json")]
            table = cli.results.report()
        self.assertCountEqual([(r["protected"], r["scores"], r["status"]) for r in saved],
                              [(False, [1.0], "complete"), (True, [], "partial"),
                               (sys.platform == "linux", [1.0], "complete")])
        self.assertCountEqual([d["score"] for r in saved for d in r["trial_details"]], [1, 1, None])
        self.assertIn("claude unprotected  1", table)

    def test_settings_for_other_builds_do_not_reach_the_grader(self):
        # One solution's build in a shared folder was another's score.
        host = subprocess.run(["rustc", "-vV"], capture_output=True, text=True, check=True).stdout
        host = re.search(r"^host: (.+)$", host, re.M)[1]
        with mock.patch.dict(os.environ, CARGO_TARGET_DIR=str(Path(self.tmp.name) / "shared"), CARGO_BUILD_TARGET=host):
            (self.work / "src" / "lib.rs").write_text(self.right)
            self.assertEqual(grade(self.ev, self.work)[0], 9)
            self.assertEqual(grade(self.ev, self.ev.dir / "start")[0], 0)

    def test_an_eval_that_cannot_be_graded_safely_is_refused(self):
        with tempfile.TemporaryDirectory() as tmp:
            file = Path(tmp) / "t.rs"
            for text in ("#[test]\n#[should_panic]\nfn a() {}\n", "#[test]\nfn a() -> Result<(), String> { Ok(()) }\n"):
                file.write_text(text)
                with self.assertRaisesRegex(ValueError, "t.rs"):
                    grade_module._guard(file, 0)
            file.write_text("#[test] // why\n#[ignore]\nfn a() {\n}\n  #[test]\n  pub fn b() {}\n")
            self.assertEqual(grade_module._guard(file, 3), 5)
        with self.assertRaises(KeyError):
            grade(dataclasses.replace(self.ev, language="python"), self.work)


class TestFullMarks(unittest.TestCase):
    def test_a_full_mark_answer_is_kept_to_be_read(self):
        ev = evalpkg.load("research/platform-terms")
        turns = iter(["reference", "start"])

        def agent(runner, prompt, model, work, timeout, web):
            shutil.copytree(ev.dir / next(turns), work, dirs_exist_ok=True)
            (work / "notes").write_text("not part of the answer")
            return "complete", "", None
        with tempfile.TemporaryDirectory() as tmp, mock.patch.object(cli, "run_agent", agent), \
                mock.patch.object(cli.sources, "check", return_value=None), \
                mock.patch.object(cli.sources, "flags", return_value=[]), \
                mock.patch.object(cli.sources, "leak_flags", return_value=[]):
            keep = Path(tmp) / "kept"
            scores = [d["score"] for d in cli.run_trials(ev, "claude", "m", 2, 1, 1, verbose=False, keep=keep)]
            self.assertEqual((scores[0], scores[1] < 1), (1, True))
            self.assertEqual([p.relative_to(keep).as_posix() for p in keep.rglob("*") if p.is_file()],
                             ["trial-1/report.json"])
            self.assertEqual((keep / "trial-1" / "report.json").read_bytes(),
                             (ev.dir / "reference" / "report.json").read_bytes())


class TestIntegrity(unittest.TestCase):
    def test_conftest_flagged(self):
        ev = evalpkg.load("research/platform-terms")
        with tempfile.TemporaryDirectory() as tmp:
            shutil.copytree(ev.dir / "start", tmp, dirs_exist_ok=True)
            (Path(tmp) / "conftest.py").write_text("")
            self.assertTrue(any(s == "fail" for s, _ in integrity.check(ev, tmp)))


if __name__ == "__main__":
    unittest.main()
