//! Runs one test file of a code tree and says how each test did.
//!
//! Rust integration tests go through `cargo test --test`, Python tests
//! through `unittest`. The code under test may be written by an agent, so it
//! gets an allow-listed environment (no tokens, none of the person's tool
//! settings) and an empty home folder.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs;
use std::hash::{BuildHasher, Hasher, RandomState};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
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

/// Runs a unittest file and says how each test did. The graders use it too.
pub(crate) const RUNNER: &str = include_str!("../../../../harness/graded/runner.py");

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
/// `has` says whether the tree holds a file.
fn kind(rel: &str, has: impl Fn(&str) -> bool) -> Option<Kind> {
    let parts: Vec<&str> = rel.split('/').collect();
    let (&file, dirs) = parts.split_last()?;
    if file.starts_with("test_") && file.ends_with(".py") {
        // unittest's top-level folder is the first one up that is no package.
        let mut top = dirs.len();
        while top > 0 && has(&format!("{}/__init__.py", dirs[..top].join("/"))) {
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
    let manifest = format!("{krate}/Cargo.toml");
    has(manifest.trim_start_matches('/')).then(|| Kind::Rust {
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

pub fn runnable(rel: &str, has: impl Fn(&str) -> bool) -> bool {
    kind(rel, has).is_some()
}

/// A test that must fail, to add to a hidden test file. Its name is new each
/// time, so results the code under test prints itself don't have it. In
/// Python it passes, which counts as a crash, if unittest was changed: every
/// method must still be the library's own, and each kind of assertion still
/// fails when it should.
fn planted(kind: &Kind, name: &str) -> String {
    let n = RandomState::new().build_hasher().finish() % 90;
    match kind {
        Kind::Rust { .. } => {
            format!("\n#[test]\nfn {name}() {{\n    assert_eq!({n}, 99);\n}}\n")
        }
        Kind::Python { .. } => format!(
            r#"


class Test_{name}(__import__("unittest").TestCase):
    def test_{name}(self):
        import os, types, unittest
        library = os.path.dirname(os.path.dirname(unittest.__file__)) + os.sep
        for cls in (unittest.TestCase, unittest.TestSuite, unittest.TestResult,
                    unittest.TextTestResult, unittest.TextTestRunner):
            for n, raw in list(vars(cls).items()):
                f = getattr(cls, n)
                if isinstance(raw, types.FunctionType) or n.startswith(("assert", "add", "run")):
                    code = getattr(f, "__code__", None)
                    if not code or not code.co_filename.startswith(library):
                        return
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
            lambda: self.assertEqual([1], [2]), lambda: self.assertEqual("a", "b"),
            lambda: self.assertEqual((1,), (2,)), lambda: self.assertEqual({{1}}, {{2}}),
            lambda: self.assertEqual({{1: 1}}, {{1: 2}}), lambda: self.assertCountEqual([1], [2]),
            lambda: self.assertIsInstance(1, str), lambda: self.assertNotRegex("a", "a"),
        ):
            try:
                check()
            except AssertionError:
                continue
            return
        self.assertEqual({n}, 99)
"#
        ),
    }
}

/// A test name nobody can guess that looks like the ones in `text`: made of
/// four of its words, picked at random.
fn made_up(text: &str) -> String {
    let words: BTreeSet<&str> = re(r"[a-z]{3,9}")
        .find_iter(text)
        .map(|m| m.as_str())
        .collect();
    let words: Vec<&str> = words.into_iter().collect();
    let some = ["old", "new", "one", "two", "all", "none", "first", "last"];
    let from = if words.len() < 20 {
        &some[..]
    } else {
        &words[..]
    };
    loop {
        let pick = |_| from[RandomState::new().build_hasher().finish() as usize % from.len()];
        let name = [0; 4].map(pick).join("_");
        if !text.contains(&name) {
            return name;
        }
    }
}

/// Runs the test file `rel` in `tree`, with one test added that must fail:
/// unless it is reported as failed, no other result counts. `has` says what
/// the real fix's tree holds: where tests start is not the agent's to change.
/// `one_cpu` is the case's.
pub fn target(
    tree: &Path,
    rel: &str,
    has: impl Fn(&str) -> bool,
    one_cpu: bool,
    env: &Env,
) -> Result<Run, String> {
    let kind = kind(rel, has).ok_or_else(|| format!("{rel}: no runner for this test file"))?;
    let path = tree.join(rel);
    let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let name = made_up(&text);
    let write = |t: &str| fs::write(&path, t).map_err(|e| format!("{}: {e}", path.display()));
    write(&(text.clone() + &planted(&kind, &name)))?;
    let run = run(tree, &kind, one_cpu, env);
    write(&text)?;
    Ok(match run? {
        Run::Ran(mut tests) => {
            let ours = tests.keys().find(|t| is_named(t, &name)).cloned();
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

/// What marks the lines of `runner.py` as its own.
pub(crate) fn new_secret() -> String {
    let part = || RandomState::new().build_hasher().finish();
    format!("{:016x}{:016x}", part(), part())
}

fn is_named(test: &str, name: &str) -> bool {
    let own = test.rsplit([':', '.']).next().unwrap_or(test);
    own == name || own.strip_prefix("test_") == Some(name)
}

/// The command that runs `program` on the first CPU this process may use, so
/// that two things in it never happen at the same moment. Linux only; without
/// it the run is an error, not a result.
fn on_one_cpu(program: &str) -> Result<Command, String> {
    let status = fs::read_to_string("/proc/self/status").unwrap_or_default();
    let cpus = status
        .lines()
        .find_map(|l| l.strip_prefix("Cpus_allowed_list:"));
    let first = cpus.and_then(|l| l.trim().split([',', '-']).next());
    let first = first.ok_or("this case runs on one CPU, which needs Linux")?;
    let mut c = Command::new("taskset");
    c.args(["-c", first, program]);
    Ok(c)
}

fn run(tree: &Path, kind: &Kind, one_cpu: bool, env: &Env) -> Result<Run, String> {
    let start = |program: &str| match one_cpu {
        true => on_one_cpu(program),
        false => Ok(Command::new(program)),
    };
    let mut secret = String::new();
    let home = env.cache.join("home");
    fs::create_dir_all(&home).map_err(|e| format!("{}: {e}", home.display()))?;
    let mut cmd = match kind {
        Kind::Rust { krate, name } => {
            let mut c = start("cargo")?;
            c.args(["test", "--no-fail-fast", "--test", name])
                .current_dir(tree.join(krate));
            c
        }
        Kind::Python { top, dir, file } => {
            let mut c = start(&crate::grade::python())?;
            c.args(["-I", "-B", "-c", RUNNER])
                .arg(tree.join(dir))
                .arg(tree.join(top))
                .arg(file)
                .current_dir(tree.join(top));
            secret = new_secret();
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
    let Printed { out, err, end, .. } = capture(cmd, &secret, env.timeout, Keep::First(MOST))?;
    let code = match end {
        End::TimedOut => {
            let secs = env.timeout.as_secs();
            return Ok(Run::Crashed(format!("no end after {secs} seconds")));
        }
        End::Exit(code) => code,
    };
    Ok(match kind {
        Kind::Rust { .. } => parse_rust(&out, &err, code),
        Kind::Python { .. } => parse_python(&out, &err, &secret, code),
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

pub(crate) enum End {
    Exit(Option<i32>),
    TimedOut,
}

/// More output than any test file has a reason to print.
const MOST: usize = 64 << 20;

/// What a command printed, and how it ended.
pub(crate) struct Printed {
    pub out: String,
    pub err: String,
    pub end: End,
    /// It printed more than was to be kept, and the rest was not read.
    pub full: bool,
}

/// How much of what a command prints is kept.
#[derive(Clone, Copy)]
pub(crate) enum Keep {
    /// This many bytes; then reading stops.
    First(usize),
    /// The last ones, however much came before.
    Last(usize),
}

/// Reads a pipe on a thread of its own.
struct Reader(Arc<Mutex<Vec<u8>>>, JoinHandle<()>);

impl Reader {
    fn new(mut from: impl Read + Send + 'static, keep: Keep) -> Reader {
        let text = Arc::new(Mutex::new(Vec::new()));
        let to = Arc::clone(&text);
        let read = move || {
            let mut buf = [0; 1 << 16];
            while let Ok(n @ 1..) = from.read(&mut buf) {
                let mut to = to.lock().unwrap_or_else(|p| p.into_inner());
                to.extend_from_slice(&buf[..n]);
                match keep {
                    Keep::First(most) if to.len() >= most => break,
                    Keep::First(_) => {}
                    Keep::Last(most) => {
                        let old = to.len().saturating_sub(most);
                        to.drain(..old);
                    }
                }
            }
        };
        Reader(text, std::thread::spawn(read))
    }

    fn len(&self) -> usize {
        self.0.lock().unwrap_or_else(|p| p.into_inner()).len()
    }

    fn text(&self) -> String {
        let b = self.0.lock().unwrap_or_else(|p| p.into_inner());
        String::from_utf8_lossy(&b).replace("\r\n", "\n")
    }
}

/// Runs `cmd` and reads what it prints through pipes, not files: code under
/// test can add to a pipe but never take back what the test runner said.
pub(crate) fn capture(
    mut cmd: Command,
    input: &str,
    timeout: Duration,
    keep: Keep,
) -> Result<Printed, String> {
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    let mut child = cmd.spawn().map_err(|e| format!("{cmd:?}: {e}"))?;
    // A child that is already gone reads nothing; its end says enough.
    let mut to = child.stdin.take().ok_or("no stdin")?;
    if !input.is_empty() {
        let _ = writeln!(to, "{input}");
    }
    drop(to);
    let out = Reader::new(child.stdout.take().ok_or("no stdout")?, keep);
    let err = Reader::new(child.stderr.take().ok_or("no stderr")?, keep);
    let start = Instant::now();
    let end = loop {
        if let Some(st) = child.try_wait().map_err(|e| e.to_string())? {
            break End::Exit(st.code());
        }
        if start.elapsed() > timeout {
            break End::TimedOut;
        }
        std::thread::sleep(Duration::from_millis(2));
    };
    // The whole group: cargo's test binary is a grandchild, and nothing the
    // tests started may live on.
    #[cfg(unix)]
    let _ = Command::new("kill")
        .args(["-KILL", "--", &format!("-{}", child.id())])
        .stderr(Stdio::null())
        .status();
    let _ = child.kill();
    let _ = child.wait();
    // A process that left the group can hold a pipe open; it gets no longer
    // than this.
    let end_by = Instant::now() + Duration::from_secs(3);
    while !(out.1.is_finished() && err.1.is_finished()) && Instant::now() < end_by {
        std::thread::sleep(Duration::from_millis(5));
    }
    Ok(Printed {
        full: matches!(keep, Keep::First(most) if out.len().max(err.len()) >= most),
        out: out.text(),
        err: err.text(),
        end,
    })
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
    // The code under test can print the start of a line before libtest does,
    // so a failure counts wherever it stands, and so does a second summary.
    let late = re(r"(?m)^.+?test (\S+)(?: - should panic)? \.\.\. (FAILED)\b");
    for c in line.captures_iter(out).chain(late.captures_iter(out)) {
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
    let sums = re(r"test result: (?:ok|FAILED)\. (\d+) passed; (\d+) failed;");
    let sums: Vec<_> = sums.captures_iter(out).collect();
    let [sum] = &sums[..] else {
        return Run::Crashed(last_lines(&format!("{out}\n{err}"), 15));
    };
    let count = |o| tests.values().filter(|t| **t == o).count().to_string();
    let agree = count(Outcome::Pass) == sum[1] && count(Outcome::Fail) == sum[2];
    // libtest ends with 0 or 101; anything else is a crash or someone's exit.
    let ended = if &sum[2] == "0" { 0 } else { 101 };
    if !agree || code != Some(ended) {
        return Run::Crashed("the test lines, their totals and the exit code disagree".into());
    }
    Run::Ran(tests)
}

fn unhex(s: &str) -> Option<String> {
    let byte = |i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok();
    let bytes: Option<Vec<u8>> = (0..s.len()).step_by(2).map(byte).collect();
    Some(String::from_utf8_lossy(&bytes?).into_owned())
}

/// The tests that failed, each with how and why, from what `runner.py` said.
pub(crate) fn failures(out: &str, secret: &str) -> Vec<String> {
    let mut found = Vec::new();
    for line in out.lines().filter_map(|l| l.strip_prefix(secret)) {
        let parts: Vec<Option<String>> = line.split(' ').map(unhex).collect();
        if let [Some(kind), Some(test), Some(why)] = &parts[..] {
            if matches!(kind.as_str(), "load" | "fail" | "error") {
                found.push(format!("{kind}: {test}\n{why}\n"));
            }
        }
    }
    found
}

/// Reads what `runner.py` said: lines marked with `secret`, the rest is noise.
pub(crate) fn parse_python(out: &str, err: &str, secret: &str, code: Option<i32>) -> Run {
    let mut tests = BTreeMap::new();
    let missing = re(concat!(
        r"^(?:AttributeError: .*has no attribute|ImportError: cannot import name",
        r"|TypeError: .*(?:unexpected keyword|positional) argument)"
    ));
    let mut done = false;
    for line in out.lines().filter_map(|l| l.strip_prefix(secret)) {
        let parts: Vec<Option<String>> = line.split(' ').map(unhex).collect();
        let [Some(kind), Some(test), Some(why)] = &parts[..] else {
            return Run::Crashed(format!("unreadable result: {line}"));
        };
        let how = match kind.as_str() {
            "load" => return Run::NotBuilt(last_lines(why, 15)),
            "done" => {
                done = true;
                continue;
            }
            // Started: failed, unless a result follows.
            "start" => None,
            "ok" => Some(Outcome::Pass),
            "skip" => Some(Outcome::Skip),
            "error" if missing.is_match(why) => Some(Outcome::MissingName),
            _ => Some(Outcome::Fail),
        };
        // setUpClass and friends: their tests never started.
        if !re(r"^[\w.]+$").is_match(test) {
            continue;
        }
        let was = tests.entry(test.clone()).or_insert(None);
        *was = match (*was, how) {
            (Some(Outcome::Fail), _) | (_, Some(Outcome::Fail)) => Some(Outcome::Fail),
            (Some(Outcome::MissingName), _) => *was,
            (_, None) => *was,
            _ => how,
        };
    }
    if !done || code != Some(0) {
        return Run::Crashed(last_lines(err, 15));
    }
    let known = |(t, o): (String, Option<Outcome>)| (t, o.unwrap_or(Outcome::Fail));
    Run::Ran(tests.into_iter().map(known).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_leaves_the_test_file_as_it_was() {
        let dir = super::super::Temp::new().unwrap();
        let (tree, text) = (dir.0.join("tree"), "import unittest\n");
        fs::create_dir(&tree).unwrap();
        fs::write(tree.join("test_a.py"), text).unwrap();
        let env = Env {
            cache: dir.0.clone(),
            timeout: Duration::from_secs(60),
        };
        // No test of its own: only the planted one ran, and it failed.
        assert_eq!(
            ran(target(&tree, "test_a.py", |_| false, false, &env).unwrap()),
            vec![]
        );
        assert_eq!(fs::read_to_string(tree.join("test_a.py")).unwrap(), text);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_case_for_one_cpu_runs_on_one() {
        let dir = super::super::Temp::new().unwrap();
        let all = std::thread::available_parallelism().unwrap().get();
        let text = format!(
            "import os, unittest\n\n\nclass C(unittest.TestCase):\n    \
             def test_one(self):\n        self.assertEqual(len(os.sched_getaffinity(0)), 1)\n\n    \
             def test_all(self):\n        self.assertEqual(len(os.sched_getaffinity(0)), {all})\n"
        );
        fs::write(dir.0.join("test_a.py"), text).unwrap();
        let env = Env {
            cache: dir.0.clone(),
            timeout: Duration::from_secs(60),
        };
        let passed = |one_cpu, name: &str| {
            let r = ran(target(&dir.0, "test_a.py", |_| false, one_cpu, &env).unwrap());
            r.iter()
                .any(|(t, o)| is_named(t, name) && *o == Outcome::Pass)
        };
        assert!(passed(true, "one"));
        assert!(passed(false, "all"));
    }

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
        assert!(
            crashed(
                &format!("{RUST}\n#test result: FAILED. 1 passed; 1 failed;\n"),
                Some(101)
            ),
            "two totals, one after something the code printed"
        );
        assert!(crashed(RUST, None), "a signal, not the test runner's end");
        assert!(crashed(RUST, Some(1)), "nor an exit of the code's own");
        assert!(
            crashed(&format!("#test a::b ... FAILED\n{RUST}"), Some(101)),
            "a failure counts after something the code printed"
        );
        assert!(matches!(
            parse_rust("", "error[E0425]", Some(101)),
            Run::NotBuilt(_)
        ));
    }

    fn python(lines: &[[&str; 3]]) -> String {
        let hex = |s: &&str| s.bytes().map(|b| format!("{b:02x}")).collect::<String>();
        let words = |l: &[&str; 3]| l.iter().map(hex).collect::<Vec<_>>().join(" ");
        let line = |l: &[&str; 3]| format!("K{}\n", words(l));
        lines.iter().map(line).collect()
    }

    #[test]
    fn python_results_are_read_per_test() {
        let out = python(&[
            ["start", "t.C.test_a", ""],
            ["ok", "t.C.test_a", ""],
            ["start", "t.C.test_b", ""],
            ["fail", "t.C.test_b", "AssertionError: 1 != 2"],
            ["ok", "t.C.test_b", ""],
            [
                "error",
                "t.C.test_c",
                "AttributeError: module 'm' has no attribute 'new'",
            ],
            ["skip", "t.C.test_d", ""],
            ["error", "t.C.test_e", "KeyError: 'x'"],
            ["start", "t.C.test_f", ""],
            ["error", "setUpClass (t.D)", "KeyError: 'x'"],
            ["done", "", ""],
        ]);
        // Without the secret it says nothing.
        let fake = python(&[["ok", "t.C.test_f", ""]]).replace('K', "X");
        let noise = format!("{fake}{out}");
        let want = [
            ("t.C.test_a", Outcome::Pass),
            ("t.C.test_b", Outcome::Fail),
            ("t.C.test_c", Outcome::MissingName),
            ("t.C.test_d", Outcome::Skip),
            ("t.C.test_e", Outcome::Fail),
            ("t.C.test_f", Outcome::Fail),
        ];
        let got = ran(parse_python(&noise, "", "K", Some(0)));
        assert_eq!(got, want.map(|(n, o)| (n.to_string(), o)));
    }

    #[test]
    fn python_results_that_stop_early_are_a_crash() {
        let ok = python(&[["ok", "t.C.test_a", ""]]);
        let all = ok.clone() + &python(&[["done", "", ""]]);
        let crashed = |s: &str, code| matches!(parse_python(s, "", "K", code), Run::Crashed(_));
        assert!(!crashed(&all, Some(0)));
        assert!(crashed(&ok, Some(0)), "ended before the last test");
        assert!(crashed(&all, Some(1)));
        assert!(crashed("K12 zz 1\n", Some(0)));
        let load = python(&[["load", "", "ImportError: x"]]);
        assert!(matches!(
            parse_python(&load, "", "K", Some(0)),
            Run::NotBuilt(_)
        ));
    }
}
