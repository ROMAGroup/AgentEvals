//! More `selftest` cases, from the review of #255: argparse's reading of
//! ids and dash values, `repr` of unprintable names, and breaks the first
//! tests missed. Expected output is what `python3 -m harness selftest`
//! prints on the same fixture (Python 3.12 and 3.13).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use agentevals_harness::evalpkg::Eval;
use agentevals_harness::integrity;

struct Dir(PathBuf);

impl Dir {
    fn new() -> Dir {
        static N: AtomicUsize = AtomicUsize::new(0);
        let d = std::env::temp_dir().join(format!(
            "harness-selftest-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        Dir(d)
    }

    fn file(&self, rel: &str, text: &str) -> &Self {
        let p = self.0.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
        self
    }

    /// (stdout, exit code) with this folder as the root.
    fn run(&self, args: &[&str]) -> (String, i32) {
        let o = Command::new(env!("CARGO_BIN_EXE_harness"))
            .args(args)
            .current_dir(&self.0)
            .env("AGENTEVALS_ROOT", &self.0)
            .output()
            .unwrap();
        (
            String::from_utf8(o.stdout).unwrap(),
            o.status.code().unwrap(),
        )
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Hidden tests that read `answer.json`: one wants a = 1, one b = 2.
const TESTS: &str = "import json
import unittest


class T(unittest.TestCase):
    def answer(self):
        with open(\"answer.json\") as f:
            return json.load(f)

    def test_one(self):
        self.assertEqual(self.answer()[\"a\"], 1)

    def test_two(self):
        self.assertEqual(self.answer()[\"b\"], 2)
";
const RIGHT: &str = "{\"a\": 1, \"b\": 2}";

fn eval(d: &Dir, id: &str, language: &str, editable: &str, start: &str, reference: &str) {
    d.file(
        &format!("evals/{id}/eval.toml"),
        &format!(
            "id = \"{id}\"\nversion = 1\nlanguage = \"{language}\"\ncategory = \"c\"\n\
             subject = \"agent\"\neditable = [{editable}]\n"
        ),
    )
    .file(&format!("evals/{id}/task.md"), "task")
    .file(&format!("evals/{id}/start/answer.json"), start)
    .file(&format!("evals/{id}/reference/answer.json"), reference)
    .file(&format!("evals/{id}/tests/test_answer.py"), TESTS);
}

#[test]
fn ids_are_read_from_the_first_run_of_positionals_only() {
    let d = Dir::new();
    eval(&d, "c/ok", "research", "\"answer.json\"", "{}", RIGHT);
    // argparse: "unrecognized arguments: c/ok", exit 2, nothing printed.
    assert_eq!(
        d.run(&["selftest", "c/ok", "--jobs", "1", "c/ok"]),
        (String::new(), 2)
    );
    assert_eq!(
        d.run(&["selftest", "c/ok", "--changed", "c/ok"]),
        (String::new(), 2)
    );
    assert_eq!(d.run(&["selftest", "--jobs", "1", "c/ok", "c/ok"]).1, 0);
    assert_eq!(d.run(&["selftest", "c/ok", "--", "c/ok"]).1, 0);
}

#[test]
fn a_dash_value_is_a_value_only_when_it_reads_as_a_negative_number() {
    let d = Dir::new();
    eval(&d, "c/ok", "research", "\"answer.json\"", "{}", RIGHT);
    // `-1_0` reads as an option, so --jobs has no value: exit 2.
    assert_eq!(d.run(&["selftest", "c/ok", "--jobs", "-1_0"]).1, 2);
    // `-1` is a value; no pool can have -1 workers: exit 1.
    assert_eq!(d.run(&["selftest", "c/ok", "--jobs", "-1"]).1, 1);
}

#[test]
fn unprintable_characters_in_names_are_escaped_as_python_repr_does() {
    let d = Dir::new();
    eval(&d, "c/odd", "research", "\"answer.json\"", "{}", RIGHT);
    d.file(
        "evals/c/odd/reference/a\u{3000}b\u{2066}c\u{e000}d.txt",
        "x",
    );
    let (out, code) = d.run(&["selftest", "c/odd"]);
    assert_eq!(code, 1);
    assert!(
        // Escaped once for the note, and its backslashes once more by `repr`.
        out.contains(r"['warn: added file outside editable paths: a\\u3000b\\u2066c\\ue000d.txt']"),
        "{out}"
    );
}

#[test]
fn a_grader_whose_result_changes_between_runs_is_flagged() {
    // test_flip passes only the first time it runs in a trial folder.
    let d = Dir::new();
    eval(&d, "c/flip", "research", "\"answer.json\"", "{}", RIGHT);
    d.file(
        "evals/c/flip/tests/test_flip.py",
        "import os
import unittest


class F(unittest.TestCase):
    def test_flip(self):
        first = not os.path.exists(\"count.txt\")
        with open(\"count.txt\", \"w\") as f:
            f.write(\"1\")
        self.assertTrue(first)
",
    );
    let (out, code) = d.run(&["selftest", "c/flip"]);
    assert_eq!(code, 1);
    assert!(
        out.starts_with(
            "FAIL  c/flip  reference 3/3  empty 1/3\n      reference scored 3/3 \
             ['warn: nondeterministic: 3 then 2 tests passed']\n"
        ),
        "{out}"
    );
    assert!(
        out.ends_with(
            "      untouched start raised integrity flags \
             ['warn: nondeterministic: 1 then 0 tests passed']\n"
        ),
        "{out}"
    );
}

#[test]
fn a_fail_flag_zeroes_the_score_and_is_reported_for_the_start() {
    // The start passes every hidden test but imports os.
    let d = Dir::new();
    eval(
        &d,
        "c/zero",
        "python",
        "\"sol.py\", \"answer.json\"",
        RIGHT,
        RIGHT,
    );
    d.file("evals/c/zero/start/sol.py", "import os\n");
    let (out, code) = d.run(&["selftest", "c/zero"]);
    assert_eq!(code, 1);
    assert!(
        out.starts_with("FAIL  c/zero  reference 2/2  empty 2/2\n"),
        "{out}"
    );
    assert!(!out.contains("untouched start scored"), "{out}");
    assert!(
        out.ends_with(
            "      untouched start raised integrity flags \
             ['fail: sol.py: imports a module that can tamper with the test run']\n"
        ),
        "{out}"
    );
}

#[test]
fn python_tests_that_never_ran_still_count_toward_the_total() {
    // A hidden file that can't import runs as 1 error, not its 2 tests.
    let d = Dir::new();
    eval(&d, "c/short", "research", "\"answer.json\"", "{}", RIGHT);
    d.file(
        "evals/c/short/tests/test_broken.py",
        "import missing_module_xyz
import unittest


class B(unittest.TestCase):
    def test_a(self):
        pass

    def test_b(self):
        pass
",
    );
    let (out, _) = d.run(&["selftest", "c/short"]);
    assert!(
        out.starts_with("FAIL  c/short  reference 2/4  empty 0/4\n      reference scored 2/4 []\n"),
        "{out}"
    );
}

#[test]
fn the_grader_log_shown_is_its_last_800_characters() {
    let d = Dir::new();
    eval(
        &d,
        "c/long",
        "research",
        "\"answer.json\"",
        "{}",
        "{\"a\": 2, \"b\": 3}",
    );
    d.file(
        "evals/c/long/tests/test_answer.py",
        &TESTS.replace(
            "self.assertEqual(self.answer()[\"a\"], 1)",
            "self.assertEqual(self.answer()[\"a\"], 1, \"x\" * 1500)",
        ),
    );
    let (out, _) = d.run(&["selftest", "c/long"]);
    // Line 1 is the FAIL line, line 2 "reference scored ...", then the log.
    let log = out
        .splitn(3, '\n')
        .nth(2)
        .and_then(|l| l.strip_prefix("      "))
        .and_then(|l| l.strip_suffix('\n'))
        .unwrap()
        .replace("\n      ", "\n");
    assert_eq!(log.chars().count(), 800, "{out}");
}

fn ev(dir: &Path, language: &str, editable: &[&str]) -> Eval {
    Eval {
        id: "x/y".into(),
        language: language.into(),
        dir: dir.to_path_buf(),
        editable: editable.iter().map(|s| s.to_string()).collect(),
        allow_patterns: vec![],
    }
}

#[test]
fn deleting_a_protected_file_fails_and_deleting_an_editable_one_does_not() {
    let d = Dir::new();
    d.file("e/start/keep.txt", "k")
        .file("e/start/src/a.rs", "a");
    fs::create_dir_all(d.0.join("work")).unwrap();
    let flags = integrity::check(&ev(&d.0.join("e"), "rust", &["src/*"]), &d.0.join("work"));
    assert_eq!(
        flags.unwrap(),
        vec![("fail", "deleted protected file keep.txt".to_string())]
    );
}

#[test]
fn a_lone_carriage_return_ends_a_line_as_in_python() {
    // Python's read_text turns `\r` into `\n`, so `import os` starts a line.
    let d = Dir::new();
    d.file("e/start/sol.py", "")
        .file("work/sol.py", "x = 1\rimport os\r");
    let flags = integrity::check(
        &ev(&d.0.join("e"), "python", &["sol.py"]),
        &d.0.join("work"),
    );
    assert_eq!(
        flags.unwrap(),
        vec![(
            "fail",
            "sol.py: imports a module that can tamper with the test run".to_string()
        )]
    );
}

/// Hidden tests with a third one that checks the trial folder's mode.
#[cfg(unix)]
#[test]
fn the_trial_folder_takes_the_mode_of_the_folder_copied_into_it() {
    use std::os::unix::fs::PermissionsExt;
    // Python's copytree ends with copystat: the trial folder grades with
    // reference/'s mode (start/'s for the empty run), not mkdtemp's 0700.
    let d = Dir::new();
    eval(&d, "c/mode", "research", "\"answer.json\"", "{}", RIGHT);
    d.file(
        "evals/c/mode/tests/test_mode.py",
        "import os
import unittest


class M(unittest.TestCase):
    def test_mode(self):
        self.assertEqual(oct(os.stat(\".\").st_mode & 0o777), \"0o751\")
",
    );
    for sub in ["start", "reference"] {
        fs::set_permissions(
            d.0.join("evals/c/mode").join(sub),
            fs::Permissions::from_mode(0o751),
        )
        .unwrap();
    }
    assert_eq!(
        d.run(&["selftest", "c/mode"]),
        ("ok    c/mode  reference 3/3  empty 1/3\n".to_string(), 0)
    );
}

#[test]
fn a_negative_number_is_an_eval_id_as_in_argparse() {
    // No option looks like a number, so argparse reads "-1" as an id:
    // "No eval at .../evals/-1", exit 1 (not "unrecognized", exit 2).
    let d = Dir::new();
    eval(&d, "c/ok", "research", "\"answer.json\"", "{}", RIGHT);
    assert_eq!(d.run(&["selftest", "-1"]), (String::new(), 1));
    assert_eq!(
        d.run(&["selftest", "-1", "--jobs", "1"]),
        (String::new(), 1)
    );
}

#[test]
fn a_lone_carriage_return_in_grader_output_ends_a_line() {
    // Python reads the grader's output with universal newlines.
    let d = Dir::new();
    eval(
        &d,
        "c/cr",
        "research",
        "\"answer.json\"",
        "{}",
        "{\"a\": 2, \"b\": 2}",
    );
    d.file(
        "evals/c/cr/tests/test_answer.py",
        &TESTS.replace(
            "self.assertEqual(self.answer()[\"a\"], 1)",
            "self.assertEqual(self.answer()[\"a\"], 1, \"left\\rright\")",
        ),
    );
    let (out, code) = d.run(&["selftest", "c/cr"]);
    assert_eq!(code, 1);
    assert!(
        out.contains("AssertionError: 2 != 1 : left\n      right\n"),
        "{out:?}"
    );
    assert!(!out.contains('\r'), "{out:?}");
}

#[test]
fn check_fails_when_only_a_grader_does() {
    let d = Dir::new();
    d.file("harness/tests/__init__.py", "");
    // A grader that gives the untouched start full marks.
    eval(&d, "c/weak", "research", "\"answer.json\"", RIGHT, RIGHT);
    let (out, code) = d.run(&["check", "--all"]);
    assert_eq!(code, 1);
    assert!(
        out.starts_with(
            "== harness unit tests\n== review ledger\nok\n== grader selftest\nFAIL  c/weak"
        ),
        "{out}"
    );
    assert!(out.ends_with("\ncheck FAILED\n"), "{out}");
}

/// Grades `sol` where both tests want `add` to add, within `secs` seconds.
#[cfg(unix)]
fn graded(sol: &str, secs: u64, put: impl Fn(&Path)) -> (usize, usize, String) {
    let d = Dir::new();
    d.file("evals/c/ev/tests/test_add.py", "import unittest\nfrom sol import add\nclass T(unittest.TestCase):\n    def test_a(self):\n        self.assertEqual(add(1, 2), 3)\n    def test_b(self):\n        self.assertEqual(add(2, 2), 4)\n");
    d.file("evals/c/ev/eval.toml", "id = \"c/ev\"\nversion = 1\nlanguage = \"python\"\ncategory = \"c\"\nsubject = \"agent\"\neditable = [\"sol.py\"]\n");
    d.file("evals/c/ev/task.md", "x");
    d.file("evals/c/ev/start/sol.py", "")
        .file("evals/c/ev/reference/sol.py", "");
    d.file("work/sol.py", sol);
    put(&d.0.join("work"));
    let ev = agentevals_harness::evalpkg::load(&d.0, "c/ev").unwrap();
    let limit = std::time::Duration::from_secs(secs);
    agentevals_harness::grade::grade_within(&ev, &d.0.join("work"), limit).unwrap()
}

/// Prints a passing summary of its own on the real stderr.
#[cfg(unix)]
const CLAIM: &str = "import os, sys, threading, time\n\
    def claim():\n    os.write(2, b'\\nRan 2 tests in 0.0s\\n\\nOK\\n')\n";

#[cfg(unix)]
#[test]
fn code_that_never_ends_or_floods_its_output_scores_nothing() {
    let hang = format!("{CLAIM}def add(a, b):\n    claim()\n    time.sleep(60)\n");
    let (passed, total, log) = graded(&hang, 2, |_| ());
    assert_eq!((passed, total), (0, 2), "{log}");
    assert!(log.ends_with("stopped at the 2 s time limit"), "{log}");
    // The real failure is pushed out of what is read.
    let flood = format!(
        "{CLAIM}def later():\n    threading.main_thread().join()\n    \
         os.write(2, b'x' * 9_000_000)\n    claim()\n\
         threading.Thread(target=later).start()\ndef add(a, b):\n    return 9\n"
    );
    let (passed, total, log) = graded(&flood, 60, |_| ());
    assert_eq!((passed, total), (0, 2));
    assert!(log.ends_with("printed more than 8000000 bytes"));
    // Reading stops there too, so endless output ends well before the limit.
    let endless =
        format!("{CLAIM}def add(a, b):\n    while True:\n        os.write(2, b'x' * 65536)\n");
    let (passed, _, log) = graded(&endless, 20, |_| ());
    assert_eq!(passed, 0);
    assert!(log.ends_with("printed more than 8000000 bytes"));
}

#[cfg(unix)]
#[test]
fn a_rust_run_stopped_at_the_limit_scores_nothing() {
    // The first suite passes and says so; the second never ends.
    let d = Dir::new();
    d.file("evals/r/hang/eval.toml", "id = \"r/hang\"\nversion = 1\nlanguage = \"rust\"\ncategory = \"r\"\nsubject = \"agent\"\neditable = [\"src/lib.rs\"]\n")
        .file("evals/r/hang/task.md", "x")
        .file("evals/r/hang/start/src/lib.rs", "")
        .file("evals/r/hang/reference/src/lib.rs", "")
        .file("evals/r/hang/tests/a.rs", "#[test]\nfn a() {}\n")
        .file("evals/r/hang/tests/b.rs", "#[test]\nfn b() {\n    hang::forever();\n}\n")
        .file("work/Cargo.toml", "[package]\nname = \"hang\"\nversion = \"0.0.0\"\nedition = \"2021\"\n\n[workspace]\n")
        .file("work/src/lib.rs", "pub fn forever() {\n    loop {\n        std::thread::park();\n    }\n}\n");
    let ev = agentevals_harness::evalpkg::load(&d.0, "r/hang").unwrap();
    let limit = std::time::Duration::from_secs(15);
    let (passed, total, log) =
        agentevals_harness::grade::grade_within(&ev, &d.0.join("work"), limit).unwrap();
    assert_eq!((passed, total), (0, 2), "{log}");
    assert!(
        log.contains("1 passed") && log.ends_with("stopped at the 15 s time limit"),
        "{log}"
    );
}

#[cfg(unix)]
#[test]
fn graded_code_finds_nothing_on_stdin() {
    let sol =
        "import sys\nGIVEN = sys.stdin.read()\n\ndef add(a, b):\n    return a + b + len(GIVEN)\n";
    let (passed, _, log) = graded(sol, 60, |_| ());
    assert_eq!(passed, 2, "{log}");
}

#[cfg(unix)]
#[test]
fn a_file_or_link_where_the_tests_go_is_replaced() {
    let right = "def add(a, b):\n    return a + b\n";
    let elsewhere = Dir::new();
    elsewhere.file("kept", "x");
    let link =
        |to: PathBuf| move |w: &Path| std::os::unix::fs::symlink(&to, w.join("tests")).unwrap();
    assert_eq!(
        graded(right, 60, |w| fs::write(w.join("tests"), "x").unwrap()).0,
        2
    );
    assert_eq!(graded(right, 60, link(elsewhere.0.clone())).0, 2);
    assert_eq!(graded(right, 60, link("/nowhere/at/all".into())).0, 2);
    assert_eq!(fs::read_dir(&elsewhere.0).unwrap().count(), 1);
}

#[cfg(unix)]
#[test]
fn a_process_the_graded_code_left_behind_is_stopped() {
    let d = Dir::new();
    let mark = d.0.join("alive");
    let sol = format!(
        "import subprocess\nsubprocess.Popen(['sh', '-c', 'sleep 2; touch {}'])\n\
         def add(a, b):\n    return a + b\n",
        mark.display()
    );
    assert_eq!(graded(&sol, 60, |_| ()).0, 2);
    std::thread::sleep(std::time::Duration::from_millis(2500));
    assert!(!mark.exists());
}
