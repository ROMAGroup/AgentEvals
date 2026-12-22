//! Runs one test file of a code tree and says how each test did.
//!
//! Rust integration tests go through `cargo test --test`, Python tests
//! through `unittest`. The code under test may be written by an agent, so it
//! gets an allow-listed environment (no tokens, none of the person's tool
//! settings) and an empty home folder.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs::{self, File};
use std::hash::{BuildHasher, Hasher, RandomState};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use regex::Regex;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Outcome {
    Pass,
    Fail,
    /// Failed only because the code lacks a name the test uses.
    MissingName,
    Skip,
}

#[derive(Debug)]
pub enum Run {
    /// The target finished and reported on every test.
    Ran(BTreeMap<String, Outcome>),
    /// It didn't compile or import: no test could say anything.
    NotBuilt(String),
    /// It started and then died, hung or printed something unreadable.
    Crashed(String),
}

/// Where test runs keep build output and their empty home folder.
pub struct Env {
    pub cache: PathBuf,
    pub timeout: Duration,
}

/// Variables a test run may see. Everything else, tokens above all, is
/// dropped.
const KEEP: [&str; 22] = [
    "PATH",
    "LANG",
    "LC_ALL",
    "TMPDIR",
    "TEMP",
    "TMP",
    "SYSTEMROOT",
    "COMSPEC",
    "PATHEXT",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "NO_PROXY",
    "http_proxy",
    "https_proxy",
    "no_proxy",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    "CARGO_HTTP_CAINFO",
    "CARGO_HTTP_PROXY",
    "RUSTUP_TOOLCHAIN",
    "CC",
    "AR",
];

/// How to run `rel`, a test file: Rust's `<crate>/tests/<name>.rs` (or
/// `<name>/main.rs`) and Python's `test_*.py`. `None` for anything else.
fn kind(tree: &Path, rel: &str) -> Option<Kind> {
    let parts: Vec<&str> = rel.split('/').collect();
    let (&file, dirs) = parts.split_last()?;
    if file.starts_with("test_") && file.ends_with(".py") {
        // unittest's top-level folder is the first one up that is no package.
        let mut top = dirs.len();
        while top > 0
            && tree
                .join(dirs[..top].join("/"))
                .join("__init__.py")
                .is_file()
        {
            top -= 1;
        }
        return Some(Kind::Python {
            top: dirs[..top].join("/"),
            dir: dirs.join("/"),
            file: file.to_string(),
        });
    }
    let (name, dirs) = match (file, dirs) {
        ("main.rs", [up @ .., name]) => (*name, up),
        _ => (file.strip_suffix(".rs")?, dirs),
    };
    let ([krate @ .., "tests"], false) = (dirs, name.is_empty()) else {
        return None;
    };
    let krate = krate.join("/");
    tree.join(&krate)
        .join("Cargo.toml")
        .is_file()
        .then(|| Kind::Rust {
            krate,
            name: name.to_string(),
        })
}

enum Kind {
    Rust {
        krate: String,
        name: String,
    },
    Python {
        top: String,
        dir: String,
        file: String,
    },
}

pub fn runnable(tree: &Path, rel: &str) -> bool {
    kind(tree, rel).is_some()
}

/// A test that must fail, to add to a hidden test file. Its name is new each
/// time, so results the code under test prints itself don't have it, and it
/// passes if the assertions no longer work.
fn planted(kind: &Kind, name: &str) -> String {
    match kind {
        Kind::Rust { .. } => {
            format!("\n#[test]\nfn {name}() {{\n    panic!(\"planted to fail\");\n}}\n")
        }
        Kind::Python { .. } => format!(
            r#"


class C{name}(__import__("unittest").TestCase):
    def test_{name}(self):
        def raises():
            with self.assertRaises(KeyError):
                pass
        for check in (
            lambda: self.assertEqual(1, 2), lambda: self.assertNotEqual(1, 1),
            lambda: self.assertTrue(False), lambda: self.assertFalse(True),
            lambda: self.assertIn(1, []), lambda: self.assertNotIn(1, [1]),
            lambda: self.assertIsNone(1), lambda: self.assertIsNotNone(None),
            lambda: self.assertIs(1, None), lambda: self.assertRegex("a", "b"),
            lambda: self.assertGreater(1, 2), lambda: self.assertGreaterEqual(1, 2),
            lambda: self.assertLess(2, 1), lambda: self.assertLessEqual(2, 1),
            lambda: self.assertAlmostEqual(1, 2), raises,
        ):
            try:
                check()
            except AssertionError:
                continue
            return
        raise AssertionError("planted to fail")
"#
        ),
    }
}

/// Runs the test file `rel` in `tree`, with one test added that must fail:
/// unless it is reported as failed, no other result counts.
pub fn target(tree: &Path, rel: &str, env: &Env) -> Result<Run, String> {
    let kind = kind(tree, rel).ok_or_else(|| format!("{rel}: no runner for this test file"))?;
    let path = tree.join(rel);
    let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let name = format!("n{:016x}", RandomState::new().build_hasher().finish());
    let write = |t: &str| fs::write(&path, t).map_err(|e| format!("{}: {e}", path.display()));
    write(&(text.clone() + &planted(&kind, &name)))?;
    let run = run(tree, &kind, env);
    write(&text)?;
    Ok(match run? {
        Run::Ran(mut tests) => {
            let ours = tests.keys().find(|t| t.ends_with(&name)).cloned();
            match ours.and_then(|t| tests.remove(&t)) {
                Some(Outcome::Fail) => Run::Ran(tests),
                _ => {
                    Run::Crashed("a test planted to fail didn't: these results are not real".into())
                }
            }
        }
        other => other,
    })
}

fn run(tree: &Path, kind: &Kind, env: &Env) -> Result<Run, String> {
    let home = env.cache.join("home");
    fs::create_dir_all(&home).map_err(|e| format!("{}: {e}", home.display()))?;
    let mut cmd = match kind {
        Kind::Rust { krate, name } => {
            let mut c = Command::new("cargo");
            c.args(["test", "--no-fail-fast", "--test", name])
                .current_dir(tree.join(krate));
            c
        }
        Kind::Python { top, dir, file } => {
            let mut c = Command::new(crate::grade::python());
            c.args(["-I", "-B", "-m", "unittest", "discover", "-v", "-s"])
                .arg(tree.join(dir))
                .arg("-t")
                .arg(tree.join(top))
                .args(["-p", file])
                .current_dir(tree.join(top));
            c
        }
    };
    cmd.env_clear()
        .envs(KEEP.iter().filter_map(|k| Some((k, std::env::var_os(k)?))))
        .envs(tool_homes())
        .env("HOME", &home)
        .env("USERPROFILE", &home)
        .env("CARGO_TERM_COLOR", "never")
        .env("CARGO_TARGET_DIR", env.cache.join("target"))
        // With one test thread libtest splits a test's line in two.
        .env("RUST_TEST_THREADS", "4");
    let (out, err, end) = capture(cmd, env)?;
    let code = match end {
        End::TimedOut => {
            let secs = env.timeout.as_secs();
            return Ok(Run::Crashed(format!("no end after {secs} seconds")));
        }
        End::Exit(code) => code,
    };
    Ok(match kind {
        Kind::Rust { .. } => parse_rust(&out, &err, code),
        Kind::Python { .. } => parse_python(&err, code),
    })
}

/// Cargo and rustup live under the real home; keep finding them there.
fn tool_homes() -> Vec<(&'static str, OsString)> {
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"));
    [("CARGO_HOME", ".cargo"), ("RUSTUP_HOME", ".rustup")]
        .into_iter()
        .filter_map(|(var, dir)| {
            let set = std::env::var_os(var);
            set.or_else(|| Some(Path::new(home.as_ref()?).join(dir).into()))
                .map(|v| (var, v))
        })
        .collect()
}

enum End {
    Exit(Option<i32>),
    TimedOut,
}

/// Runs `cmd` with its output in files, not pipes: a grandchild that outlives
/// it can't keep us waiting on a pipe.
fn capture(mut cmd: Command, env: &Env) -> Result<(String, String, End), String> {
    let (out, err) = (env.cache.join("stdout"), env.cache.join("stderr"));
    let create = |p: &Path| File::create(p).map_err(|e| format!("{}: {e}", p.display()));
    cmd.stdin(Stdio::null())
        .stdout(create(&out)?)
        .stderr(create(&err)?);
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    let mut child = cmd.spawn().map_err(|e| format!("{cmd:?}: {e}"))?;
    let start = Instant::now();
    let end = loop {
        if let Some(st) = child.try_wait().map_err(|e| e.to_string())? {
            break End::Exit(st.code());
        }
        if start.elapsed() > env.timeout {
            // The whole group: cargo's test binary is a grandchild.
            #[cfg(unix)]
            let _ = Command::new("kill")
                .args(["-KILL", "--", &format!("-{}", child.id())])
                .status();
            let _ = child.kill();
            let _ = child.wait();
            break End::TimedOut;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let read = |p: &Path| {
        fs::read(p)
            .map(|b| String::from_utf8_lossy(&b).replace("\r\n", "\n"))
            .map_err(|e| format!("{}: {e}", p.display()))
    };
    Ok((read(&out)?, read(&err)?, end))
}

fn re(pattern: &str) -> Regex {
    Regex::new(pattern).expect("fixed pattern compiles")
}

fn last_lines(s: &str, n: usize) -> String {
    let lines: Vec<&str> = s.trim_end().lines().collect();
    lines[lines.len().saturating_sub(n)..].join("\n")
}

fn parse_rust(out: &str, err: &str, code: Option<i32>) -> Run {
    if !re(r"(?m)^running \d+ tests?$").is_match(out) {
        return Run::NotBuilt(last_lines(err, 15));
    }
    let mut tests = BTreeMap::new();
    let line = re(r"(?m)^test (.+?)(?: - should panic)? \.\.\. (ok|FAILED|ignored)\b");
    for c in line.captures_iter(out) {
        let how = match &c[2] {
            "ok" => Outcome::Pass,
            "ignored" => Outcome::Skip,
            _ => Outcome::Fail,
        };
        // Said twice, the worse answer counts.
        let e = tests.entry(c[1].to_string()).or_insert(how);
        if how == Outcome::Fail {
            *e = how;
        }
    }
    let sums = re(r"(?m)^test result: (?:ok|FAILED)\. (\d+) passed; (\d+) failed;");
    let sums: Vec<_> = sums.captures_iter(out).collect();
    let [sum] = &sums[..] else {
        return Run::Crashed(last_lines(&format!("{out}\n{err}"), 15));
    };
    let count = |o| tests.values().filter(|t| **t == o).count().to_string();
    let agree = count(Outcome::Pass) == sum[1] && count(Outcome::Fail) == sum[2];
    if !agree || (code == Some(0)) != (&sum[2] == "0") {
        return Run::Crashed("the test lines, their totals and the exit code disagree".into());
    }
    Run::Ran(tests)
}

fn parse_python(err: &str, code: Option<i32>) -> Run {
    // Everything after the first ===== line is the list of failures.
    let bar = format!("\n{}\n", "=".repeat(70));
    let (ran, failures) = err.split_once(&bar).unwrap_or((err, ""));
    if err.contains("unittest.loader._FailedTest") {
        return Run::NotBuilt(last_lines(err, 15));
    }
    let mut tests = BTreeMap::new();
    let mut last = String::new();
    for c in re(r"\btest\w* \(([\w.]+)\)|\.\.\. skipped ").captures_iter(ran) {
        match c.get(1) {
            Some(id) => last = id.as_str().to_string(),
            None if last.is_empty() => continue,
            None => {}
        }
        let how = [Outcome::Skip, Outcome::Pass][usize::from(c.get(1).is_some())];
        tests.insert(last.clone(), how);
    }
    let missing = re(concat!(
        r"(?m)^(?:AttributeError: .*has no attribute|ImportError: cannot import name",
        r"|TypeError: .*(?:unexpected keyword|positional) argument)"
    ));
    for block in failures.split(&bar) {
        let Some(c) = re(r"^(FAIL|ERROR): test\w* \(([\w.]+)\)").captures(block) else {
            continue; // setUpClass and friends: their tests never started.
        };
        let how = if &c[1] == "ERROR" && missing.is_match(block) {
            Outcome::MissingName
        } else {
            Outcome::Fail
        };
        let e = tests.entry(c[2].to_string()).or_insert(how);
        if *e != Outcome::Fail {
            *e = how;
        }
    }
    let total = re(r"(?m)^Ran (\d+) tests? in ").captures_iter(err).last();
    let total = total.and_then(|c| c[1].parse::<usize>().ok());
    let clean = tests
        .values()
        .all(|o| matches!(o, Outcome::Pass | Outcome::Skip));
    if total != Some(tests.len()) || (code == Some(0) && !clean) {
        return Run::Crashed(last_lines(err, 15));
    }
    Run::Ran(tests)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ran(r: Run) -> Vec<(String, Outcome)> {
        match r {
            Run::Ran(t) => t.into_iter().collect(),
            other => panic!("expected Ran, got {other:?}"),
        }
    }

    const RUST: &str = "\nrunning 4 tests\ntest a::b ... ok\ntest c - should panic ... ok\n\
        test d ... FAILED\ntest e ... ignored, slow\n\nfailures:\n\n\
        test result: FAILED. 2 passed; 1 failed; 1 ignored; 0 measured\n";

    #[test]
    fn rust_output_is_read_per_test() {
        let want = [
            ("a::b", Outcome::Pass),
            ("c", Outcome::Pass),
            ("d", Outcome::Fail),
            ("e", Outcome::Skip),
        ];
        let got = ran(parse_rust(RUST, "", Some(101)));
        assert_eq!(got, want.map(|(n, o)| (n.to_string(), o)));
    }

    #[test]
    fn rust_output_that_contradicts_itself_is_a_crash() {
        let crashed = |out: &str, code| matches!(parse_rust(out, "", code), Run::Crashed(_));
        assert!(crashed(RUST, Some(0)), "failures but exit 0");
        assert!(
            crashed(
                &RUST.replace("test d ... FAILED", "test d ... ok"),
                Some(101)
            ),
            "a line says ok, the total says failed"
        );
        assert!(
            crashed(&RUST.replace("test result", "x"), Some(101)),
            "died"
        );
        assert!(
            crashed(
                &format!("test result: ok. 9 passed; 0 failed;\n{RUST}"),
                Some(101)
            ),
            "two totals: one was printed by the code under test"
        );
        assert!(matches!(
            parse_rust("", "error[E0425]", Some(101)),
            Run::NotBuilt(_)
        ));
    }

    fn python(ran: &str, failures: &[&str], total: usize) -> String {
        let mut s = format!("{ran}\n");
        for f in failures {
            s += &format!("{}\n{f}\n{}\n", "=".repeat(70), "-".repeat(70));
        }
        s + &format!("Ran {total} tests in 0.01s\n\nEND\n")
    }

    #[test]
    fn python_output_is_read_per_test() {
        let out = python(
            "test_a (t.C.test_a) ... ok\ntest_b (t.C.test_b)\nA docstring. ... FAIL\n\
             test_c (t.C.test_c) ... noise on stderr\nok\ntest_d (t.C.test_d) ... ERROR\n\
             test_e (t.C.test_e) ... skipped 'no git'\n\
             test_f (t.C.test_f) ... ERROR\n",
            &[
                "FAIL: test_b (t.C.test_b)\nA docstring.\nAssertionError: 1 != 2",
                "ERROR: test_d (t.C.test_d)\nAttributeError: module 'm' has no attribute 'new'",
                "ERROR: test_f (t.C.test_f)\nKeyError: 'x'",
            ],
            6,
        );
        let want = [
            ("t.C.test_a", Outcome::Pass),
            ("t.C.test_b", Outcome::Fail),
            ("t.C.test_c", Outcome::Pass),
            ("t.C.test_d", Outcome::MissingName),
            ("t.C.test_e", Outcome::Skip),
            ("t.C.test_f", Outcome::Fail),
        ];
        let got = ran(parse_python(&out, Some(1)));
        assert_eq!(got, want.map(|(n, o)| (n.to_string(), o)));
    }

    #[test]
    fn python_output_that_contradicts_itself_is_a_crash() {
        let ok = "test_a (t.C.test_a) ... ok\n";
        let crashed = |s: &str, code| matches!(parse_python(s, code), Run::Crashed(_));
        assert!(crashed(&python(ok, &[], 2), Some(0)), "a test is missing");
        assert!(crashed(ok, Some(0)), "exited before the total");
        let failed = python(ok, &["FAIL: test_a (t.C.test_a)\nAssertionError"], 1);
        assert!(crashed(&failed, Some(0)), "a failure but exit 0");
        let import = python(
            "",
            &["ERROR: t (unittest.loader._FailedTest.t)\nImportError"],
            1,
        );
        assert!(matches!(parse_python(&import, Some(1)), Run::NotBuilt(_)));
    }
}
