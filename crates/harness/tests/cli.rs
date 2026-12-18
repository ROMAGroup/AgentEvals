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
    .file("results/readme.txt", "not a result");
    let (out, _, code) = f.run(&["report"]);
    assert_eq!(code, 0);
    let want = "\
eval  v  runner  model  setup            n  mean  sd    flagged  partial
x/y   1  claude  m      claude           3  0.50  0.50  0        0      
x/z   2  claude  None   claude isolated  1  1.00  0.00  0        0      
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
        "run", "selftest", "check", "prs", "defects", "system", "learn", "audit", "sessions",
        "frame",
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
