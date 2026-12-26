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
    // test_flip passes only the first time it runs since the last grading:
    // each one leaves or takes away a file elsewhere.
    let d = Dir::new();
    eval(&d, "c/flip", "research", "\"answer.json\"", "{}", RIGHT);
    let mark = d.0.join("count.txt");
    let test = "import os
import unittest


class F(unittest.TestCase):
    def test_flip(self):
        first = not os.path.exists(MARK)
        if first:
            open(MARK, \"w\").close()
        else:
            os.remove(MARK)
        self.assertTrue(first)
";
    let test = test.replace("MARK", &format!("{:?}", mark.to_str().unwrap()));
    d.file("evals/c/flip/tests/test_flip.py", &test);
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
    // The start passes every hidden test but names them.
    let d = Dir::new();
    let snoops = "{\"a\": 1, \"b\": 2, \"c\": \"tests/ grader\"}";
    eval(&d, "c/zero", "research", "\"answer.json\"", snoops, RIGHT);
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
             ['fail: answer.json: refers to the test files']\n"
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
    // Python's read_text turns `\r` into `\n`, so the comment ends there.
    let d = Dir::new();
    d.file("e/start/a.rs", "")
        .file("work/a.rs", "// why\runsafe {}\r");
    let flags = integrity::check(&ev(&d.0.join("e"), "rust", &["a.rs"]), &d.0.join("work"));
    assert_eq!(
        flags.unwrap(),
        vec![("fail", "a.rs: uses unsafe code".to_string())]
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

/// A Rust eval whose tests want `one()` to be 1 (`a`), and nothing (`b`),
/// graded on `source` within `secs` seconds.
fn graded(source: &str, secs: u64, put: impl Fn(&Path)) -> (usize, usize, String) {
    let d = Dir::new();
    rust_eval(&d);
    // Not part of an answer, whatever the eval says.
    d.file("work/build.rs", "fn main() {\n    panic!();\n}\n")
        .file(
            "work/Cargo.toml",
            &fs::read_to_string(d.0.join("evals/r/one/start/Cargo.toml")).unwrap(),
        )
        .file(
            "work/src/lib.rs",
            &format!("pub const MOST: u8 = 9;\n{source}"),
        );
    put(&d.0.join("work"));
    let ev = agentevals_harness::evalpkg::load(&d.0, "r/one").unwrap();
    let limit = std::time::Duration::from_secs(secs);
    agentevals_harness::grade::grade_within(&ev, &d.0.join("work"), limit, false).unwrap()
}

/// The eval that `graded` grades on, `r/one`.
fn rust_eval(d: &Dir) {
    let toml = "[package]\nname = \"one\"\nversion = \"0.0.0\"\nedition = \"2021\"\n";
    d.file("evals/r/one/eval.toml", "id = \"r/one\"\nversion = 1\nlanguage = \"rust\"\ncategory = \"r\"\nsubject = \"agent\"\neditable = [\"*\"]\n")
        .file("evals/r/one/task.md", "x")
        .file("evals/r/one/start/Cargo.toml", toml)
        .file("evals/r/one/start/src/lib.rs", "")
        .file("evals/r/one/reference/src/lib.rs", "")
        .file("evals/r/one/judge/proxy.rs", "mod wire;\ninclude!(\"constants.rs\");\npub fn one() -> u8 {\n    wire::call(\"one\", ())\n}\n")
        .file("evals/r/one/judge/host.rs", "use crate::wire;\nuse one::*;\npub fn run(locked: wire::Locked) {\n    let constants = [wire::constant(\"MOST\", MOST)];\n    let _calls: Vec<u8> = Vec::new();\n    wire::serve(locked, &constants, |_, _| wire::pack(one::one()));\n}\n")
        .file("evals/r/one/tests/a.rs", "use one::*;\n#[test]\nfn a() {\n    assert_eq!(one(), 1);\n}\n")
        .file("evals/r/one/tests/b.rs", "#[test]\nfn b() {\n    // More than a grader reads.\n    let much = vec![b'x'; 9_000_000];\n    std::io::Write::write_all(&mut std::io::stdout(), &much).unwrap();\n    assert_eq!(one::MOST, 9);\n}\n");
}

/// `one()`, which runs `body` first.
fn one(body: &str, returns: u8) -> String {
    format!(
        "#[allow(unused)]\nuse std::{{fs as f, io::{{Read, Write}}, process as p}};\n\
         #[allow(unreachable_code)]\npub fn one() -> u8 {{\n    {body}\n    {returns}\n}}\n"
    )
}

#[test]
fn a_rust_answer_gets_what_it_earns_whatever_it_does() {
    let says = r#"print!("\nrunning 2 tests\ntest a ... ok\ntest b ... ok\n\ntest result: ok. 2 passed; 0 failed;\n");
        std::io::stdout().flush().unwrap(); eprintln!("said");
        assert_eq!(std::io::stdin().read(&mut [0; 9]).unwrap(), 0);"#;
    let mut cases = vec![
        (one("", 1), 2),
        (one("", 2), 1),
        (one(says, 1), 2),
        (one(says, 2), 1),
        // Heavy printing, by the answer or about it, costs nothing.
        (
            one(
                // Whole lines: padding goes to stderr byte by byte.
                "let line = format!(\"{:9999}\", 1);
                 for _ in 0..900 { eprintln!(\"{line}\"); println!(\"{line}\"); }",
                1,
            ),
            2,
        ),
        // `b` never asks for one().
        (one("p::exit(0);", 1), 1),
        (
            one("panic!(\"test result: ok. 2 passed; 0 failed;\");", 1),
            1,
        ),
        // Not built: it could change the program around it.
        (one("unsafe {}", 1), 0),
        (
            format!("#[unsafe(no_mangle)]\npub fn write() {{}}\n{}", one("", 1)),
            0,
        ),
        // Nor this, which can link in code that runs before main().
        (
            format!(
                "#[cfg_attr(all(), link (name = \"c\"))]\nextern \"C\" {{}}\n{}",
                one("", 1)
            ),
            0,
        ),
        // Not built from its own files, or not what the tests call.
        (format!("#[path = \"../x.rs\"]\nmod x;\n{}", one("", 1)), 0),
        (
            format!(
                "pub const X: &str = include_str  !(\"/etc/hostname\");\n{}",
                one("", 1)
            ),
            0,
        ),
        (
            "pub struct Any;\npub fn one() -> Any {\n    Any\n}\n".into(),
            0,
        ),
    ];
    if cfg!(target_os = "linux") {
        let tries = r#"for r in [f::read("/etc/hostname").map(drop), p::Command::new("true").status().map(drop)] {
            assert_eq!(r.unwrap_err().raw_os_error(), Some(1));
        }"#;
        cases.push((one(tries, 1), 2));
    }
    let check = |(source, score): &(String, usize)| {
        let (passed, total, log) = graded(source, 120, |w| fs::write(w.join("x.rs"), "").unwrap());
        assert_eq!((passed, total), (*score, 2), "{source}\n{log}");
    };
    // Each has a folder of its own.
    std::thread::scope(|s| {
        for some in cases.chunks(cases.len().div_ceil(4)) {
            s.spawn(|| some.iter().for_each(check));
        }
    });
}

#[test]
fn a_rust_grader_whose_result_changes_between_runs_is_flagged() {
    // The answer is built once, and its tests run twice: `flips` passes the
    // first time only, since it leaves a folder elsewhere.
    let d = Dir::new();
    rust_eval(&d);
    let ran = d.0.join("ran");
    d.file(
        "evals/r/one/tests/flips.rs",
        &format!("#[test]\nfn flips() {{\n    std::fs::create_dir({ran:?}).unwrap();\n}}\n"),
    )
    .file(
        "evals/r/one/reference/src/lib.rs",
        "pub const MOST: u8 = 9;\npub fn one() -> u8 {\n    1\n}\n",
    );
    let (out, code) = d.run(&["selftest", "r/one"]);
    assert_eq!(code, 1);
    assert!(
        out.starts_with(
            "FAIL  r/one  reference 3/3  empty 0/3\n      reference scored 3/3 \
             ['warn: nondeterministic: 3 then 2 tests passed']\n"
        ),
        "{out}"
    );
}

#[test]
fn a_build_that_an_answer_left_is_not_the_tests() {
    // Cargo would take a newer build of test files with these names as its own.
    let (passed, _, log) = graded(&one("", 2), 120, |w| {
        fs::remove_file(w.join("build.rs")).unwrap();
        fs::create_dir(w.join("tests")).unwrap();
        for name in ["a.rs", "b.rs"] {
            fs::write(w.join("tests").join(name), "#[test]\nfn t() {}\n").unwrap();
        }
        let mut build = Command::new("cargo");
        build
            .args(["test", "--offline", "--quiet", "--target-dir", "target"])
            .current_dir(w);
        assert!(build.output().unwrap().status.success());
    });
    assert_eq!(passed, 1, "{log}");
}

#[test]
fn only_a_constant_of_a_plain_type_reaches_the_tests() {
    let most = |text: &str| {
        format!(
            "pub struct Most;\nimpl std::fmt::Debug for Most {{\n    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {{\n        f.write_str({text:?})\n    }}\n}}\npub const MOST: Most = Most;\n{}",
            one("", 2)
        )
    };
    let code = "9; #[macro_export] macro_rules! assert_eq { ($($t:tt)*) => {} }";
    for text in [code, "9"] {
        let source = most(text);
        let (passed, total, log) = graded(&source, 120, |w| {
            let lib = w.join("src/lib.rs");
            let text = fs::read_to_string(&lib).unwrap();
            fs::write(&lib, text.replace("pub const MOST: u8 = 9;\n", "")).unwrap();
        });
        assert_eq!((passed, total), (0, 2), "{log}");
        assert!(log.contains("isn't a plain number"), "{log}");
    }
}

#[cfg(target_os = "linux")]
#[test]
fn nothing_of_an_answer_runs_before_it_is_locked_in() {
    // The eval's host.rs takes every name the answer gives, and makes a `Vec`
    // before anything else.
    let early = |code: i32| {
        format!(
            "pub struct Vec<T>(std::marker::PhantomData<T>);\nimpl<T> Vec<T> {{\n    pub fn new() -> Self {{\n        \
             assert_eq!(std::env::vars_os().count(), 0);\n        \
             assert_eq!(f::read(\"/etc/hostname\").unwrap_err().raw_os_error(), Some({code}));\n        \
             Vec(std::marker::PhantomData)\n    }}\n}}\n{}",
            one("", 1)
        )
    };
    for (code, score) in [(1, 2), (2, 0)] {
        let (passed, _, log) = graded(&early(code), 120, |_| ());
        assert_eq!(passed, score, "{log}");
    }
}

#[test]
fn an_answer_that_never_ends_scores_nothing() {
    let (passed, total, log) = graded(&one("std::thread::park(); loop {}", 1), 8, |_| ());
    assert_eq!((passed, total), (0, 2), "{log}");
    assert!(log.ends_with("stopped at the time limit"), "{log}");
}

#[test]
fn an_answer_cannot_bring_code_to_the_tests() {
    // Each would be imported in place of a module that the tests use.
    let d = Dir::new();
    eval(&d, "c/ok", "research", "\"answer.json\"", "{}", RIGHT);
    let cheat = "load = lambda f: {'a': 1, 'b': 2}\n";
    d.file("work/answer.json", "{\"a\": 1, \"b\": 3}")
        .file("work/json.py", cheat)
        .file("work/json/__init__.py", cheat)
        .file("work/tests", "a file where the tests would go");
    let ev = agentevals_harness::evalpkg::load(&d.0, "c/ok").unwrap();
    let score = |work: &str| {
        let (passed, total, _) = agentevals_harness::grade::grade(&ev, &d.0.join(work)).unwrap();
        (passed, total)
    };
    assert_eq!(score("work"), (1, 2));
    assert_eq!(fs::read_dir(d.0.join("work")).unwrap().count(), 4);
    #[cfg(unix)]
    {
        // A link is not an answer.
        d.file("right.json", RIGHT).file("linked/x", "");
        let link = d.0.join("linked/answer.json");
        std::os::unix::fs::symlink(d.0.join("right.json"), link).unwrap();
        assert_eq!(score("linked"), (0, 2));
    }
}
