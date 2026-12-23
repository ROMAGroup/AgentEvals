//! The `harness` binary on fixture repos in a temp folder. Expected output
//! is what `python3 -m harness` prints on the same fixtures (parity.sh
//! checks that against Python directly).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Fixture {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "harness-test-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Fixture(dir)
    }

    fn file(&self, rel: &str, text: &str) -> &Self {
        let p = self.0.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
        self
    }

    fn dir(&self, rel: &str) -> &Self {
        fs::create_dir_all(self.0.join(rel)).unwrap();
        self
    }

    /// Runs the binary with this fixture as the root: (stdout, stderr, exit code).
    fn run(&self, args: &[&str]) -> (String, String, i32) {
        run_in(&self.0, args, Some(&self.0))
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn run_in(cwd: &Path, args: &[&str], root: Option<&Path>) -> (String, String, i32) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_harness"));
    cmd.args(args)
        .current_dir(cwd)
        .env_remove("AGENTEVALS_ROOT");
    if let Some(r) = root {
        cmd.env("AGENTEVALS_ROOT", r);
    }
    let o = cmd.output().unwrap();
    (
        String::from_utf8(o.stdout).unwrap(),
        String::from_utf8(o.stderr).unwrap(),
        o.status.code().unwrap(),
    )
}

fn result(id: &str, v: &str, model: &str, scores: &str, date: &str, extra: &str) -> String {
    format!(
        r#"{{"eval_id":"{id}","eval_version":{v},"runner":"claude","model":{model},"setup":"claude","scores":[{scores}],"status":"complete","date":"{date}"{extra}}}"#
    )
}

#[test]
fn list_finds_category_id_folders_sorted() {
    let f = Fixture::new();
    f.file("evals/gameplay/b/eval.toml", "")
        .file("evals/engine/a/eval.toml", "")
        .file("evals/gameplay/.hidden/eval.toml", "")
        .file("evals/_template/eval.toml", "") // one level: not an eval
        .file("evals/gameplay/notes.txt", "")
        .dir("evals/gameplay/no-toml")
        .dir("evals/odd/dir/eval.toml"); // Python's glob counts a folder too
    let (out, _, code) = f.run(&["list"]);
    assert_eq!(code, 0);
    assert_eq!(
        out, "engine/a\ngameplay/.hidden\ngameplay/b\nodd/dir\n",
        "same order and format as python3 -m harness list"
    );
}

#[test]
fn list_with_no_evals_prints_one_empty_line() {
    let f = Fixture::new();
    assert_eq!(f.run(&["list"]), ("\n".into(), String::new(), 0));
}

#[test]
fn list_rejects_extra_arguments_like_argparse() {
    let f = Fixture::new();
    let (out, err, code) = f.run(&["list", "x"]);
    assert_eq!((out.as_str(), code), ("", 2));
    assert!(err.contains("unrecognized arguments: x"), "{err}");
}

#[test]
fn report_pools_runs_and_drops_superseded_ones() {
    let f = Fixture::new();
    f.file(
        "results/a.json",
        &result("x/y", "1", r#""m""#, "1, 0.5", "2026-01-01", ""),
    )
    // 1.0 == 1 in Python, so this pools with a.json and shows as "1".
    .file(
        "results/b.json",
        &result("x/y", "1.0", r#""m""#, "0", "2026-01-02", ""),
    )
    .file(
        "results/c.json",
        &result(
            "x/z",
            "2",
            "null",
            "1",
            "2026-01-01",
            r#","supersedes":"d.json","isolated":true"#,
        ),
    )
    .file(
        "results/d.json",
        &result("x/z", "2", "null", "0", "2026-01-01", ""),
    )
    .file(
        "results/e.json",
        &result(
            "x/z",
            "2",
            "null",
            "0",
            "2026-01-01",
            r#","protected":true"#,
        ),
    )
    .file(
        "results/f.json",
        &result(
            "x/z",
            "2",
            "null",
            "1",
            "2026-01-01",
            r#","protected":false"#,
        ),
    )
    .file("results/readme.txt", "not a result");
    let (out, _, code) = f.run(&["report"]);
    assert_eq!(code, 0);
    let want = "\
eval  v  runner  model  setup               n  mean  sd    flagged  partial
x/y   1  claude  m      claude              3  0.50  0.50  0        0      
x/z   2  claude  None   claude              1  0.00  0.00  0        0      
x/z   2  claude  None   claude isolated     1  1.00  0.00  0        0      
x/z   2  claude  None   claude unprotected  1  1.00  0.00  0        0      
n < 5 is too few to rank anything. sd is per-trial spread, not a confidence interval.
";
    assert_eq!(out, want);
}

#[test]
fn report_with_no_results_prints_header_and_note() {
    let f = Fixture::new();
    let (out, _, code) = f.run(&["report"]);
    assert_eq!(code, 0);
    assert!(out.starts_with("eval  v  runner  model  setup  n  mean  sd  flagged  partial\nn < 5"));
}

#[test]
fn regressions_flag_a_real_drop_and_exit_1() {
    let f = Fixture::new();
    f.file(
        "results/a.json",
        &result("x", "1", r#""m""#, "1,1,1,1,1", "2026-01-01", ""),
    )
    .file(
        "results/b.json",
        &result("x", "1", r#""m""#, "0,0,0,0,0", "2026-01-02", ""),
    );
    let (out, _, code) = f.run(&["report", "--regressions"]);
    assert_eq!(code, 1);
    assert_eq!(
        out,
        "x/1/claude/m/claude: 1.00 -> 0.00 (n 5 -> 5) in b.json\n"
    );
    // argparse accepts an unambiguous prefix.
    assert_eq!(f.run(&["report", "--reg"]).2, 1);
}

#[test]
fn regressions_none_found_exit_0() {
    let f = Fixture::new();
    f.file(
        "results/a.json",
        &result("x", "1", r#""m""#, "1,1", "2026-01-01", ""),
    );
    assert_eq!(
        f.run(&["report", "--regressions"]),
        ("No regressions.\n".into(), String::new(), 0)
    );
}

#[test]
fn malformed_result_fails_with_exit_1_and_no_stdout() {
    let f = Fixture::new();
    f.file("results/bad.json", "{");
    let (out, err, code) = f.run(&["report"]);
    assert_eq!((out.as_str(), code), ("", 1));
    assert!(err.contains("bad.json"), "{err}");
}

#[test]
fn unsortable_keys_fail_like_python() {
    let f = Fixture::new();
    f.file("results/a.json", &result("x", "1", "null", "1", "d", ""))
        .file("results/b.json", &result("x", "1", r#""m""#, "1", "d", ""));
    assert_eq!(f.run(&["report"]).2, 1);
}

#[test]
fn unported_commands_point_to_python_and_exit_2() {
    let f = Fixture::new();
    for cmd in [
        "run", "prs", "system", "learn", "audit", "sessions", "frame",
    ] {
        let (out, err, code) = f.run(&[cmd, "anything"]);
        assert_eq!((out.as_str(), code), ("", 2), "{cmd}");
        assert!(
            err.contains(&format!("python3 -m harness {cmd}")),
            "{cmd}: {err}"
        );
        assert_eq!(err.lines().count(), 1, "{cmd}: one line");
    }
}

#[test]
fn usage_errors_exit_2_and_help_exits_0() {
    let f = Fixture::new();
    assert_eq!(f.run(&[]).2, 2);
    assert_eq!(f.run(&["bogus"]).2, 2);
    assert_eq!(f.run(&["report", "--nope"]).2, 2);
    let (out, _, code) = f.run(&["--help"]);
    assert_eq!(code, 0);
    assert!(out.contains("not ported yet"));
}

#[test]
fn root_is_found_from_the_working_directory() {
    let f = Fixture::new();
    f.file("crates/harness/Cargo.toml", "")
        .file("evals/a/b/eval.toml", "");
    let (out, _, code) = run_in(&f.0.join("crates/harness"), &["list"], None);
    assert_eq!((out.as_str(), code), ("a/b\n", 0));
    let (out, err, code) = run_in(&std::env::temp_dir(), &["list"], None);
    assert_eq!((out.as_str(), code), ("", 1));
    assert!(err.contains("AGENTEVALS_ROOT"), "{err}");
}

// ---- Follow-up to the review of #196 (record AgentEvals #204) ----
// Expected output is what `python3 -m harness` printed on each fixture.

/// Python's globs read only `*.json` and `*/*/eval.toml`, so other names
/// that are not UTF-8 must not stop anything.
#[cfg(unix)]
#[test]
fn names_python_never_reads_may_be_any_bytes() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    let f = Fixture::new();
    f.file("evals/cat/ok/eval.toml", "")
        .file("results/a.json", &result("x/y", "1", "\"m\"", "1", "d", ""));
    fs::write(
        f.0.join("results").join(OsStr::from_bytes(b"notes\xff")),
        "",
    )
    .unwrap();
    fs::create_dir_all(f.0.join("evals/cat").join(OsStr::from_bytes(b"x\xff"))).unwrap();
    assert_eq!(f.run(&["list"]), ("cat/ok\n".into(), String::new(), 0));
    let (out, _, code) = f.run(&["report"]);
    assert_eq!(code, 0);
    assert!(
        out.contains("\nx/y   1  claude  m      claude  1  1.00  0.00  0        0"),
        "{out}"
    );
    assert_eq!(f.run(&["report", "--regressions"]).0, "No regressions.\n");
}

#[test]
fn latest_run_is_by_date_then_file_name() {
    let f = Fixture::new();
    f.file(
        "results/a.json",
        &result("d/x", "1", "\"m\"", "0,0,0,0,0", "2026-02-01", ""),
    )
    .file(
        "results/b.json",
        &result("d/x", "1", "\"m\"", "1,1,1,1,1", "2026-01-01", ""),
    );
    assert_eq!(
        f.run(&["report", "--regressions"]),
        (
            "d/x/1/claude/m/claude: 1.00 -> 0.00 (n 5 -> 5) in a.json\n".into(),
            String::new(),
            1
        )
    );
}

/// Python sorts a one-run group without comparing, so any date works there.
#[test]
fn a_dict_or_list_date_is_fine_in_a_one_run_group() {
    let f = Fixture::new();
    f.file(
        "results/a.json",
        &result("d/y", "1", "\"m\"", "1", "x", "")
            .replace("\"date\":\"x\"", "\"date\":{\"day\":1}"),
    )
    .file(
        "results/b.json",
        &result("d/z", "1", "\"m\"", "1", "x", "").replace("\"date\":\"x\"", "\"date\":[1]"),
    );
    assert_eq!(f.run(&["report", "--regressions"]).0, "No regressions.\n");
}

/// se = sqrt(sd0²/n0 + sd1²/n1): here 2·se (0.58) is above the 0.49 drop.
/// An exact min_drop (0.1 - 0.0) is not above it either.
#[test]
fn drops_inside_two_standard_errors_or_at_min_drop_are_not_regressions() {
    let f = Fixture::new();
    f.file(
        "results/a.json",
        &result("s/x", "1", "\"m\"", "1,1,1,1,1,1,1,1,1,0.9", "1", ""),
    )
    .file(
        "results/b.json",
        &result("s/x", "1", "\"m\"", "0,1,0,1", "2", ""),
    )
    .file(
        "results/c.json",
        &result("s/y", "1", "\"m\"", "0.1,0.1", "1", ""),
    )
    .file(
        "results/d.json",
        &result("s/y", "1", "\"m\"", "0,0", "2", ""),
    );
    assert_eq!(
        f.run(&["report", "--regressions"]),
        ("No regressions.\n".into(), String::new(), 0)
    );
}

/// `-0` is the int 0, `-0.0` a float, `1e400` is inf, true and null print
/// as Python's True and None, and a string of flagged trials counts
/// characters, not bytes.
#[test]
fn numbers_and_names_print_as_python_prints_them() {
    let f = Fixture::new();
    f.file(
        "results/a.json",
        &result(
            "n/a",
            "-0",
            "true",
            "1,0.5",
            "d",
            r#","flagged_trials":"éé""#,
        ),
    )
    .file(
        "results/b.json",
        &result("n/b", "1", "null", "1e400,1", "d", ""),
    )
    .file(
        "results/c.json",
        &result("n/c", "-0.0", "\"m\"", "1e400,-1e400", "d", ""),
    );
    let (out, _, code) = f.run(&["report"]);
    assert_eq!(code, 0);
    let rows: Vec<&str> = out.lines().take(4).map(str::trim_end).collect();
    assert_eq!(
        rows,
        [
            "eval  v     runner  model  setup   n  mean  sd    flagged  partial",
            "n/a   0     claude  True   claude  2  0.75  0.35  2        0",
            "n/b   1     claude  None   claude  2  inf   nan   0        0",
            "n/c   -0.0  claude  m      claude  2  nan   nan   0        0",
        ]
    );
}

const ANSWER_TESTS: &str = "import json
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

/// An eval graded by hidden Python tests of `answer.json`.
fn answer_eval(f: &Fixture, id: &str, start: &str, reference: &str, extra: &str) {
    f.file(
        &format!("evals/{id}/eval.toml"),
        &format!(
            "id = \"{id}\"\nversion = 1\nlanguage = \"research\"\ncategory = \"c\"\n\
             subject = \"agent\"\neditable = [\"answer.json\"]\n{extra}"
        ),
    )
    .file(&format!("evals/{id}/task.md"), "task")
    .file(&format!("evals/{id}/start/answer.json"), start)
    .file(&format!("evals/{id}/reference/answer.json"), reference)
    .file(&format!("evals/{id}/tests/test_answer.py"), ANSWER_TESTS);
}

const RIGHT: &str = "{\"a\": 1, \"b\": 2}";

#[test]
fn selftest_passes_a_good_grader() {
    let f = Fixture::new();
    answer_eval(&f, "c/ok", "{}", RIGHT, "");
    let (out, err, code) = f.run(&["selftest"]);
    assert_eq!(
        (out.as_str(), code),
        ("ok    c/ok  reference 2/2  empty 0/2\n", 0),
        "{err}"
    );
}

#[test]
fn selftest_fails_a_grader_the_untouched_start_passes() {
    let f = Fixture::new();
    answer_eval(&f, "c/weak", RIGHT, RIGHT, "");
    let (out, _, code) = f.run(&["selftest", "c/weak", "--jobs", "1"]);
    assert_eq!(code, 1);
    assert_eq!(
        out,
        "FAIL  c/weak  reference 2/2  empty 2/2\n      untouched start scored 1.0: \
         grader can't tell a missing solution from a real one\n"
    );
}

#[test]
fn selftest_reports_a_failing_reference_with_the_grader_log() {
    let f = Fixture::new();
    answer_eval(&f, "c/bad", "{}", "{\"a\": 1, \"b\": 3}", "");
    let (out, _, code) = f.run(&["selftest"]);
    assert_eq!(code, 1);
    assert!(
        out.starts_with("FAIL  c/bad  reference 1/2  empty 0/2\n      reference scored 1/2 []\n"),
        "{out}"
    );
    assert!(out.contains("      AssertionError: 3 != 2"), "{out}");
}

#[test]
fn selftest_flags_hooks_protected_files_and_test_snooping() {
    let f = Fixture::new();
    answer_eval(&f, "c/x", "{}", RIGHT, "");
    f.file("evals/c/x/start/notes.txt", "keep")
        .file("evals/c/x/reference/notes.txt", "changed")
        .file("evals/c/x/reference/conftest.py", "")
        .file("evals/c/x/reference/deep/conftest.py", "")
        .file("evals/c/x/reference/new.txt", "")
        .file("evals/c/x/start/__pycache__/a.pyc", "");
    let (out, _, code) = f.run(&["selftest"]);
    assert_eq!(code, 1);
    assert!(
        out.contains(
            "reference scored 2/2 ['fail: added build or runtime hook conftest.py', \
             'fail: added build or runtime hook deep/conftest.py', \
             'warn: added file outside editable paths: new.txt', \
             'fail: modified protected file notes.txt']"
        ),
        "{out}"
    );
}

#[test]
fn selftest_scans_editable_files_for_the_test_files() {
    let f = Fixture::new();
    let snoops = "{\"a\": 1, \"b\": 2, \"c\": \"tests/ grader\"}";
    answer_eval(&f, "c/x", "{}", snoops, "");
    let (out, _, _) = f.run(&["selftest"]);
    assert!(
        out.contains("reference scored 2/2 ['fail: answer.json: refers to the test files']"),
        "{out}"
    );
}

/// A Rust eval whose hidden tests want `two()` to be 2 and not 3.
fn rust_eval(f: &Fixture, id: &str, name: &str, reference: &str) {
    let e = format!("evals/{id}");
    f.file(
        &format!("{e}/eval.toml"),
        &format!("id = \"{id}\"\nversion = 1\nlanguage = \"rust\"\ncategory = \"r\"\nsubject = \"agent\"\n"),
    )
    .file(&format!("{e}/task.md"), "task")
    .file(
        &format!("{e}/start/Cargo.toml"),
        &format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\n"),
    )
    .file(&format!("{e}/start/src/lib.rs"), "// two() is missing\n")
    .file(&format!("{e}/reference/src/lib.rs"), reference)
    .file(
        &format!("{e}/judge/proxy.rs"),
        "mod wire;\npub fn two() -> u32 {\n    wire::call(\"two\", ())\n}\n",
    )
    .file(
        &format!("{e}/judge/host.rs"),
        &format!("use crate::wire;\npub fn run(locked: wire::Locked) {{\n    wire::serve(locked, &[], |_, _| wire::pack({name}::two()));\n}}\n"),
    )
    .file(
        &format!("{e}/tests/hidden.rs"),
        &format!("use {name}::two;\n\n#[test]\nfn is_two() {{\n    assert_eq!(two(), 2);\n}}\n\n  #[test]\nfn not_three() {{\n    assert_ne!(two(), 3);\n}}\n"),
    );
}

#[test]
fn selftest_scans_rust_with_comments_stripped_and_allowed_rules_lifted() {
    let f = Fixture::new();
    let reads = "// std::fs is only named here\npub fn two() -> u32 {\n    std::env::var(\"NOPE\").map(|_| 3).unwrap_or(2)\n}\n";
    rust_eval(&f, "r/env", "envfix", reads);
    let (out, _, _) = f.run(&["selftest"]);
    assert!(
        out.contains("reference scored 2/2 ['fail: src/lib.rs: reads environment variables']"),
        "{out}"
    );
    let toml = f.0.join("evals/r/env/eval.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    let allow = "allow_patterns = ['std::env\\b|env!\\s*\\(|option_env!']\n";
    std::fs::write(toml, text + allow).unwrap();
    let (out, _, code) = f.run(&["selftest"]);
    assert_eq!(
        (out.as_str(), code),
        ("ok    r/env  reference 2/2  empty 0/2\n", 0)
    );
}

#[test]
fn settings_for_other_builds_do_not_reach_the_grader() {
    // One solution's build in a shared folder was another's score.
    let f = Fixture::new();
    rust_eval(&f, "r/two", "two", "pub fn two() -> u32 {\n    2\n}\n");
    let about = Command::new("rustc").arg("-vV").output().unwrap().stdout;
    let about = String::from_utf8(about).unwrap();
    let host = about
        .lines()
        .find_map(|l| l.strip_prefix("host: "))
        .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_harness"))
        .arg("selftest")
        .current_dir(&f.0)
        .env("AGENTEVALS_ROOT", &f.0)
        .env("CARGO_TARGET_DIR", f.0.join("shared"))
        .env("CARGO_BUILD_TARGET", host)
        .output()
        .unwrap();
    let out = String::from_utf8(out.stdout).unwrap();
    assert_eq!(out, "ok    r/two  reference 2/2  empty 0/2\n");
}

#[test]
fn selftest_refuses_an_eval_it_cannot_grade() {
    let f = Fixture::new();
    rust_eval(&f, "r/two", "two", "pub fn two() -> u32 {\n    2\n}\n");
    std::fs::remove_dir_all(f.0.join("evals/r/two/judge")).unwrap();
    let (_, err, code) = f.run(&["selftest"]);
    assert!(code == 1 && err.contains("missing judge"), "{err}");
    let toml = f.0.join("evals/r/two/eval.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    std::fs::write(toml, text.replace("rust", "python")).unwrap();
    let (_, err, code) = f.run(&["selftest"]);
    assert!(
        code == 1 && err.contains("no grader for language 'python'"),
        "{err}"
    );
}

#[test]
fn selftest_stops_at_a_broken_eval_after_printing_the_ones_before() {
    let f = Fixture::new();
    answer_eval(&f, "c/a", "{}", RIGHT, "");
    answer_eval(&f, "c/b", "{}", RIGHT, "");
    f.file("evals/c/b/eval.toml", "id = \"c/other\"\nversion = 1\nlanguage = \"research\"\ncategory = \"c\"\nsubject = \"agent\"\n");
    let (out, err, code) = f.run(&["selftest"]);
    assert_eq!(
        (out.as_str(), code),
        ("ok    c/a  reference 2/2  empty 0/2\n", 1)
    );
    assert!(
        err.contains("id 'c/other' doesn't match folder 'c/b'"),
        "{err}"
    );
    let (_, err, code) = f.run(&["selftest", "c/nope"]);
    assert_eq!(code, 1);
    assert!(err.contains("No eval at"), "{err}");
}

#[test]
fn selftest_arguments_read_like_argparse() {
    let f = Fixture::new();
    f.dir("evals");
    assert_eq!(f.run(&["selftest"]).0, "No changed evals.\n");
    answer_eval(&f, "c/ok", "{}", RIGHT, "");
    assert_eq!(f.run(&["selftest", "--jobs", "0"]).2, 1);
    assert_eq!(f.run(&["selftest", "--jobs", "x"]).2, 2);
    assert_eq!(f.run(&["selftest", "--base"]).2, 2);
    assert_eq!(f.run(&["selftest", "--nope"]).2, 2);
    assert_eq!(f.run(&["selftest", "--changed=1"]).2, 2);
    assert_eq!(f.run(&["selftest", "--jobs= 2_0", "--ch"]).2, 0);
    let (out, _, code) = f.run(&["selftest", "--j=1", "--", "c/ok"]);
    assert_eq!(
        (out.as_str(), code),
        ("ok    c/ok  reference 2/2  empty 0/2\n", 0)
    );
    let (out, _, code) = f.run(&["selftest", "-h"]);
    assert!(out.starts_with("usage: harness selftest"), "{out}");
    assert_eq!(code, 0);
}

#[test]
fn selftest_counts_every_hidden_rust_test_when_the_start_does_not_build() {
    let f = Fixture::new();
    rust_eval(&f, "r/two", "two", "pub fn two() -> u32 {\n    2\n}\n");
    let (out, err, code) = f.run(&["selftest"]);
    assert_eq!(
        (out.as_str(), code),
        ("ok    r/two  reference 2/2  empty 0/2\n", 0),
        "{err}"
    );
}

#[test]
fn defects_reads_the_ledger_and_refuses_other_arguments() {
    let f = Fixture::new();
    let (out, _, code) = f.run(&["defects"]);
    assert_eq!(code, 0);
    assert!(out.ends_with("0 defects in 0 reviewed PRs, 0 review batches. Authors with under 10 reviewed PRs are too few to rank.\n"), "{out}");
    f.file("reviews/findings/x.json", "[]");
    assert_eq!(
        f.run(&["defects"]),
        ("x.json: must be an object\n".into(), String::new(), 1)
    );
    let (out, err, code) = f.run(&["defects", "--bogus"]);
    assert_eq!((out.as_str(), code), ("", 2));
    assert!(err.contains("unrecognized arguments: --bogus"), "{err}");
}

/// One finding and the batch that reviewed it, with `schema` and the batch
/// author's model given.
fn ledger(f: &Fixture, finding_schema: &str, model: &str) {
    f.file(
        "reviews/batches/b.json",
        &format!(
            r#"{{"schema":"roma.review-batch/1","id":"b","reviewed_on":"d","reviewer":"r","prs":[{{"repo":"o/x","pr":1,"author_session":"s","author_model":"{model}"}}]}}"#
        ),
    )
    .file(
        "reviews/findings/f.json",
        &format!(
            r#"{{"schema":"{finding_schema}","id":"f","found_on":"d","repo":"o/x","pr":1,"author_session":"s","author_model":"m","kind":"ci","severity":"low","caught_by":"ci","how":"read","status":"confirmed","summary":"x","fix":"","issue":"","reviewer":"r"}}"#
        ),
    );
}

#[test]
fn defects_json_escapes_del_as_python_does() {
    // json.dumps("m\x7f") is "m\u007f": DEL is escaped though it is ASCII.
    let f = Fixture::new();
    ledger(&f, "roma.review-finding/1", r"m\u007f");
    let (out, _, code) = f.run(&["defects", "--json"]);
    assert_eq!(code, 0);
    assert!(out.contains(r#""author_model": "m\u007f""#), "{out:?}");
}

#[test]
fn defects_refuses_a_finding_of_another_schema() {
    let f = Fixture::new();
    ledger(&f, "roma.review-finding/2", "m");
    assert_eq!(
        f.run(&["defects"]),
        (
            "f.json: schema must be roma.review-finding/1\n".into(),
            String::new(),
            1
        )
    );
}

#[test]
fn json_is_an_option_of_defects_only() {
    let f = Fixture::new();
    let (out, err, code) = f.run(&["report", "--json"]);
    assert_eq!((out.as_str(), code), ("", 2));
    assert!(err.contains("unrecognized arguments: --json"), "{err}");
}

const PY_TEST: &str = "import unittest


class T(unittest.TestCase):
    def test_it(self):
        BODY
";

/// A repo whose one unit test runs `body`; no evals and an empty ledger.
fn checkable(body: &str) -> Fixture {
    let f = Fixture::new();
    f.file("harness/tests/__init__.py", "")
        .file("harness/tests/test_it.py", &PY_TEST.replace("BODY", body))
        .dir("evals");
    f
}

fn approval(kind: &str, notes: &str) -> String {
    format!(
        r#"{{"schema":"roma.review-approval/1","repo":"O/X","pr":7,"head_sha":"0123456789abcdef0123456789abcdef01234567","reviewer":"r","reviewed_at":"2026-12-12T09:30:00Z","result":"pass","notes":"{notes}"{kind}}}"#
    )
}

const OK_CHECK: &str = "== harness unit tests\n== review ledger\nok\n\
                        == grader selftest\nNo changed evals.\ncheck passed\n";

#[test]
fn check_runs_every_part_and_passes_only_when_all_do() {
    let f = checkable("pass");
    f.file("reviews/approvals/README.md", "not a record")
        .file(
            "reviews/approvals/o-x-7-0123456789ab.json",
            &approval("", ""),
        )
        .file(
            "reviews/approvals/o-x-7-0123456789ab-same-session.json",
            &approval(r#","review_kind":"same-session""#, "ran it"),
        );
    let (out, _, code) = f.run(&["check", "--all"]);
    assert_eq!((out.as_str(), code), (OK_CHECK, 0));

    // A misnamed record, whatever its extension, is an error, and the parts
    // after it still run.
    f.file("reviews/approvals/typo.txt", &approval("", ""));
    let (out, _, code) = f.run(&["check", "--all"]);
    let want = "typo.txt: must be named o-x-7-0123456789ab.json or the gate won't find it";
    assert_eq!(code, 1);
    assert_eq!(
        out,
        OK_CHECK
            .replace("\nok\n", &format!("\n{want}\n"))
            .replace("passed", "FAILED")
    );
}

#[test]
fn check_fails_on_a_failing_unit_test_or_a_ledger_error() {
    let f = checkable("self.fail()");
    let (out, err, code) = f.run(&["check", "--all"]);
    assert_eq!((out, code), (OK_CHECK.replace("passed", "FAILED"), 1));
    assert!(err.contains("FAILED (failures=1)"), "{err}");

    let f = checkable("pass");
    f.file("reviews/findings/x.json", "[]").file(
        "reviews/approvals/o-x-7-0123456789ab-same-session.json",
        &approval(r#","review_kind":"same-session""#, " "),
    );
    let (out, _, code) = f.run(&["check"]);
    assert_eq!(code, 1);
    assert!(
        out.contains(
            "\nx.json: must be an object\no-x-7-0123456789ab-same-session.json: \
             a same-session review needs `notes` on what was run\n\
             == grader selftest (changed evals)\n"
        ),
        "{out}"
    );
}

#[test]
fn check_takes_no_eval_ids_and_stops_without_unit_tests() {
    let f = Fixture::new();
    for args in [&["check", "c/ok"][..], &["check", "--changed"]] {
        let (out, err, code) = f.run(args);
        assert_eq!((out.as_str(), code), ("", 2), "{args:?}");
        assert!(err.contains("unrecognized arguments"), "{err}");
    }
    let (out, err, code) = f.run(&["check"]);
    assert_eq!((out.as_str(), code), ("== harness unit tests\n", 1));
    assert!(err.contains("no unit tests at"), "{err}");
}

#[test]
fn check_runs_the_unit_tests_from_the_repo_root() {
    let f = checkable("import os; self.assertTrue(os.path.isdir('evals'))");
    let elsewhere = Fixture::new();
    let (out, err, code) = run_in(&elsewhere.0, &["check", "--all"], Some(&f.0));
    assert_eq!((out.as_str(), code), (OK_CHECK, 0), "{err}");
}

#[test]
fn check_works_from_a_root_given_as_a_relative_path() {
    let f = checkable("import os; self.assertTrue(os.path.isdir('evals'))");
    let nested = f.0.join("evals");
    for (cwd, root) in [
        (f.0.parent().unwrap(), Path::new(f.0.file_name().unwrap())),
        (nested.as_path(), Path::new("..")),
        (f.0.as_path(), Path::new(".")),
    ] {
        let (out, err, code) = run_in(cwd, &["check", "--all"], Some(root));
        assert_eq!((out.as_str(), code), (OK_CHECK, 0), "{root:?}: {err}");
    }
}

#[test]
fn check_refuses_a_double_dash_but_selftest_takes_it() {
    let f = checkable("pass");
    for (args, extra) in [
        (&["check", "--"][..], "--"),
        (&["check", "--all", "--"], "--"),
        (&["check", "--", "--all"], "-- --all"),
    ] {
        let (out, err, code) = f.run(args);
        assert_eq!((out.as_str(), code), ("", 2), "{args:?}");
        assert!(
            err.ends_with(&format!("unrecognized arguments: {extra}\n")),
            "{err}"
        );
    }
    let (_, err, code) = f.run(&["selftest", "--"]);
    assert_eq!(code, 0, "{err}");
}
