//! Language graders, as `harness/grade.py` runs them. Each returns
//! `(passed, total, log_tail)`. A build failure scores 0 of the expected
//! count.
//!
//! Grading happens in new folders that hold the answer's own files and
//! nothing else its folder held. Code from an answer never shares a process
//! with the tests: it runs in one of its own (`harness/graded/wire.rs`),
//! which can return values and has no way to say how a test went.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use regex::{Captures, Regex, RegexBuilder};

use crate::evalpkg::Eval;
use crate::fnmatch;
use crate::integrity::{IGNORE, snapshot};
use crate::replay::run::{
    End, Keep, Outcome, RUNNER, Run, capture, failures, new_secret, parse_python,
};
use crate::selftest::TempDir;

/// Seconds a grader may run, as in Python.
pub const TIMEOUT: Duration = Duration::from_secs(300);
/// Bytes of what a grader reads, as in Python.
const MAX_OUTPUT: usize = 8_000_000;
/// Bytes at the end of what it only shows.
const LOG: usize = 10_000;
const MAIN: &str = include_str!("../../../harness/graded/main.rs");
const WIRE: &str = include_str!("../../../harness/graded/wire.rs");
const GUARD: &str = include_str!("../../../harness/graded/guard.rs");
const RUST_TEST: &str = concat!(
    r"^\s*#\[test\](?:\s*(?:#\[[^\n]*\]|//[^\n]*))*",
    r"\s*(?:pub\s+)?fn\s+\w+\s*\(\s*\)\s*\{"
);
/// All that needs `unsafe`, and `extern` blocks, which can link in a file with
/// code that runs before main().
const LINTS: [&str; 2] = ["unsafe_code", "missing_unsafe_on_extern"];
const CONST: &str = concat!(
    r"^([A-Z][A-Z0-9_]*) (f32|f64|bool|[iu](?:8|16|32|64|size)) ",
    r"(-?[0-9]+(?:\.[0-9]+)?(?:e-?[0-9]+)?|true|false)$"
);

/// Why an answer has no results.
enum Stop {
    /// It can't be scored, and scores nothing: why.
    Unscored(String),
    /// The eval or this machine is broken.
    Broken(String),
}

impl From<String> for Stop {
    fn from(why: String) -> Stop {
        Stop::Broken(why)
    }
}

fn at<'a, E: std::fmt::Display>(path: &'a Path) -> impl Fn(E) -> String + 'a {
    move |e| format!("{}: {e}", path.display())
}

/// The last `n` characters of `s`, as Python's `s[-n:]`.
pub fn tail(s: &str, n: usize) -> String {
    let count = s.chars().count();
    s.chars().skip(count.saturating_sub(n)).collect()
}

fn lines_of(pattern: &str) -> Regex {
    RegexBuilder::new(pattern)
        .multi_line(true)
        .build()
        .expect("fixed pattern compiles")
}

/// The hidden test files with this start and end, sorted.
fn suites(tests: &Path, prefix: &str, suffix: &str) -> Result<Vec<PathBuf>, String> {
    let mut found: Vec<PathBuf> = fs::read_dir(tests)
        .map_err(|e| format!("{}: {e}", tests.display()))?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let name = p.file_name().unwrap_or_default().to_string_lossy();
            name.starts_with(prefix) && name.ends_with(suffix) && name.len() > suffix.len()
        })
        .collect();
    found.sort();
    Ok(found)
}

fn count_in(files: &[PathBuf], pattern: &str) -> usize {
    let pattern = lines_of(pattern);
    let text = |f| fs::read_to_string(f).unwrap_or_default();
    let count = |f| pattern.find_iter(&text(f)).count();
    files.iter().map(count).sum()
}

/// Recursive copy that follows symlinks, merging into `to` (Python's
/// `shutil.copytree(..., dirs_exist_ok=True)` with its default settings).
pub fn copy_tree(from: &Path, to: &Path) -> Result<(), String> {
    fs::create_dir_all(to).map_err(|e| format!("{}: {e}", to.display()))?;
    let rd = fs::read_dir(from).map_err(|e| format!("{}: {e}", from.display()))?;
    for e in rd {
        let e = e.map_err(|e| format!("{}: {e}", from.display()))?;
        let (src, dst) = (e.path(), to.join(e.file_name()));
        if src.is_dir() {
            copy_tree(&src, &dst)?;
        } else {
            fs::copy(&src, &dst).map_err(|err| format!("{}: {err}", src.display()))?;
        }
    }
    // copytree ends with copystat: `to` takes `from`'s mode.
    let perms = fs::metadata(from)
        .map_err(|e| format!("{}: {e}", from.display()))?
        .permissions();
    fs::set_permissions(to, perms).map_err(|e| format!("{}: {e}", to.display()))?;
    Ok(())
}

/// Copies the answer to `to`: what start/ holds, with the files the agent may
/// edit as it left them. Only files that were scanned: no links, nothing
/// built, nothing from elsewhere in its folder. `only` is where the agent's
/// files must be.
fn copy_answer(eval: &Eval, work: &Path, to: &Path, only: &str) -> Result<(), String> {
    let (ignore, can_edit) = (fnmatch::compile(&IGNORE), fnmatch::compile(&eval.editable));
    for (source, editable) in [(&*eval.dir.join("start"), false), (work, true)] {
        for (rel, bytes) in snapshot(source, &ignore)? {
            let theirs = fnmatch::any(&rel, &can_edit) && rel.starts_with(only);
            if theirs == editable && !source.join(&rel).is_symlink() {
                let file = to.join(&rel);
                fs::create_dir_all(file.parent().unwrap_or(to)).map_err(at(&file))?;
                fs::write(&file, bytes).map_err(at(&file))?;
            }
        }
    }
    Ok(())
}

/// `text` with every kind of line end as a newline.
fn lines(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// What a command printed by the time `end`, as (stdout, stderr, exit code).
fn run(cmd: Command, input: &str, end: Instant) -> Result<(String, String, Option<i32>), Stop> {
    run_and_keep(cmd, input, end, Keep::First(MAX_OUTPUT + 1))
}

/// As [`run`], keeping this much of it.
fn run_and_keep(
    cmd: Command,
    input: &str,
    end: Instant,
    keep: Keep,
) -> Result<(String, String, Option<i32>), Stop> {
    let left = end.saturating_duration_since(Instant::now());
    let p = capture(cmd, input, left.max(Duration::from_secs(1)), keep)?;
    let (out, err) = (lines(&p.out), lines(&p.err));
    let why = match p.end {
        End::TimedOut => "stopped at the time limit".to_string(),
        End::Exit(_) if p.full => format!("printed more than {MAX_OUTPUT} bytes"),
        End::Exit(code) => return Ok((out, err, code)),
    };
    Err(Stop::Unscored(format!(
        "{}\n{why}",
        tail(&(out + &err), 1900)
    )))
}

/// Cargo on one of the packages here, with its own build folder: a shared one,
/// or one the answer left, can hold somebody else's build.
fn cargo(command: &str, folder: &Path) -> Command {
    let mut cmd = Command::new("cargo");
    cmd.args([command, "--offline", "--quiet", "--target-dir", "target"])
        .env_remove("CARGO_BUILD_TARGET")
        .current_dir(folder);
    cmd
}

/// Makes every test of a hidden Rust file say how it ended, in a file of the
/// tests' own, and returns how many tests there are after the first `n`. What
/// the test program prints can hold text from the answer.
fn guard(file: &Path, n: usize) -> Result<usize, String> {
    let e = |e| format!("{}: {e}", file.display());
    let text = fs::read_to_string(file).map_err(e)?;
    let test = lines_of(RUST_TEST);
    let all = lines_of(r"^\s*#\[test\]").find_iter(&text).count();
    if test.find_iter(&text).count() != all || text.contains("should_panic") {
        return Err(format!(
            "{}: write each hidden test as `#[test] fn name() {{`, without should_panic",
            file.file_name().unwrap_or_default().to_string_lossy()
        ));
    }
    let name = format!("ended_{}", &new_secret()[..16]);
    let mut i = n;
    let text = test.replace_all(&text, |m: &Captures| {
        i += 1;
        format!("{} let _{name} = crate::{name}::Ended({i});", &m[0])
    });
    let guard = GUARD.replace("NAME", &name);
    fs::write(file, text.into_owned() + &guard).map_err(e)?;
    Ok(i)
}

/// A new Rust package of these files: each one's name in src/ and its text.
fn package(folder: &Path, name: &str, files: &[(&str, &str)], more: &str) -> Result<(), String> {
    let manifest = format!(
        "[package]\nname = \"{name}\"\nversion = \"0.0.0\"\nedition = \"2024\"\n\n[workspace]\n\n\
         [profile.dev]\ndebug = false\nincremental = false\n{more}"
    );
    let src = folder.join("src");
    fs::create_dir_all(&src).map_err(at(&src))?;
    fs::write(folder.join("Cargo.toml"), manifest).map_err(at(folder))?;
    for (to, text) in files.iter().chain(&[("wire.rs", WIRE)]) {
        fs::write(src.join(to), text).map_err(at(&src))?;
    }
    Ok(())
}

fn text_of(file: &Path) -> Result<String, String> {
    fs::read_to_string(file).map_err(at(file))
}

/// Builds the answer into a program of its own that runs what the tests call.
/// Returns its path and the answer's name.
fn build_answer(
    eval: &Eval,
    work: &Path,
    tmp: &Path,
    end: Instant,
) -> Result<(PathBuf, String), Stop> {
    let (answer, host) = (tmp.join("answer"), tmp.join("host"));
    copy_answer(eval, work, &answer, "src/")?;
    let manifest = answer.join("Cargo.toml");
    let text = fs::read_to_string(&manifest).map_err(at(&manifest))?;
    let meta: toml::Table = text.parse().map_err(at(&manifest))?;
    let name = meta.get("package").and_then(|p| p.get("name")?.as_str());
    let name = name.ok_or_else(|| format!("{}: no name", manifest.display()))?;
    // The compiler refuses what could change the program around the answer.
    let forbid: String = LINTS.map(|l| format!("{l} = \"forbid\"\n")).concat();
    let strict = format!("{text}\n[lints.rust]\n{forbid}");
    knows(&LINTS, tmp, end)?;
    fs::write(&manifest, strict).map_err(at(&manifest))?;
    let needs = format!("\n[dependencies]\n{name} = {{ path = \"../answer\" }}\n");
    let run_it = text_of(&eval.dir.join("judge/host.rs"))?;
    let files = [("main.rs", MAIN), ("host.rs", &*run_it)];
    package(&host, "graded-answer", &files, &needs)?;
    let (out, err, code) = run(cargo("build", &host), "", end)?;
    if code != Some(0) {
        return Err(Stop::Unscored(tail(&(out + &err), 2000)));
    }
    let debug = host.join("target/debug");
    let src = answer.join("src").canonicalize().map_err(at(&answer))?;
    own_files_only(&debug, name, &host, &src)?;
    let program = debug.join(format!("graded-answer{}", std::env::consts::EXE_SUFFIX));
    Ok((program, name.into()))
}

/// An error if this Rust doesn't know these lints: it only warns about one it
/// doesn't know, which it then doesn't apply.
fn knows(lints: &[&str], tmp: &Path, end: Instant) -> Result<(), Stop> {
    let mut rustc = Command::new("rustc");
    rustc.args(lints.iter().map(|l| format!("-F{l}")));
    rustc.args(["--crate-type=lib", "--emit=metadata", "-"]);
    rustc.current_dir(tmp);
    let (out, err, code) = run(rustc, "", end)?;
    let said = out + &err;
    if code == Some(0) && said.is_empty() {
        return Ok(());
    }
    let why = said.lines().next().unwrap_or_default();
    Err(Stop::Broken(format!(
        "can't lock an answer in: this Rust can't refuse unsafe code: {why}"
    )))
}

/// Refuses an answer that was built from files outside its `src`, going by
/// the record of them that cargo leaves in `debug`; relative ones are in `host`.
fn own_files_only(debug: &Path, name: &str, host: &Path, src: &Path) -> Result<(), Stop> {
    // Where in it the record is depends on cargo's version.
    let mut records = Vec::new();
    named(
        debug,
        &format!("{}-", name.replace('-', "_")),
        ".d",
        &mut records,
    )?;
    if records.is_empty() {
        let why = "can't lock an answer in: cargo left no record of the files it built it from";
        return Err(Stop::Broken(why.into()));
    }
    let used = lines_of(r"^(.+):$");
    for made in records {
        let text = fs::read_to_string(&made).map_err(at(&made))?;
        for c in used.captures_iter(&text) {
            let file = host.join(&c[1]).canonicalize();
            if !file.is_ok_and(|f| f.starts_with(src)) {
                let why = "not scored: the answer is built from files outside its src/";
                return Err(Stop::Unscored(why.into()));
            }
        }
    }
    Ok(())
}

/// The files with this start and end in this folder and all those in it.
fn named(dir: &Path, start: &str, end: &str, found: &mut Vec<PathBuf>) -> Result<(), String> {
    for e in fs::read_dir(dir).map_err(at(dir))? {
        let path = e.map_err(at(dir))?.path();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if path.is_dir() {
            named(&path, start, end, found)?;
        } else if name.starts_with(start) && name.ends_with(end) {
            found.push(path);
        }
    }
    Ok(())
}

/// The constants that tests read, as Rust. The answer's program says first
/// whether it is locked down, before any of the answer's code can run.
fn constants(program: &Path, tmp: &Path, end: Instant, unprotected: bool) -> Result<String, Stop> {
    let mut cmd = Command::new(program);
    cmd.arg("constants").current_dir(tmp).env_clear();
    if unprotected {
        cmd.arg("unprotected");
    }
    let out = match run(cmd, "", end) {
        Ok((out, _, _)) => out,
        Err(Stop::Broken(_)) => String::new(), // the system can't start it
        Err(stop) => return Err(stop),
    };
    let mut said = out.lines();
    let state = said.next().unwrap_or_default();
    match state.strip_prefix("unprotected: ") {
        Some(_) if unprotected => {}
        Some(why) => return Err(Stop::Broken(format!("can't lock an answer in: {why}"))),
        None if state == "protected" => {}
        // Not this machine's doing, so not left ungraded.
        None => {
            let why = "not scored: the answer's program ended before it was locked in";
            return Err(Stop::Unscored(why.into()));
        }
    }
    let constant = Regex::new(CONST).expect("compiles");
    said.filter(|line| !line.is_empty())
        .map(|line| {
            let c = constant.captures(line).ok_or_else(|| {
                let why = "not scored: a constant that tests read isn't a plain number or bool";
                Stop::Unscored(why.into())
            })?;
            Ok(format!("pub const {}: {} = {};\n", &c[1], &c[2], &c[3]))
        })
        .collect()
}

/// What grading gives, for each time the tests ran: up to `runs` times on one
/// build. The first that can't be scored is the last.
fn grade_rust(
    eval: &Eval,
    work: &Path,
    runs: usize,
    timeout: Duration,
    unprotected: bool,
) -> Result<Vec<Marks>, String> {
    let end = Instant::now() + timeout;
    let tests = eval.dir.join("tests");
    let total = count_in(&suites(&tests, "", ".rs")?, r"^\s*#\[test\]");
    let tmp = TempDir::new()?;
    let mut done = Vec::new();
    let mut judged = || -> Result<(), Stop> {
        // The hidden tests come after the answer is built.
        let (program, name) = build_answer(eval, work, &tmp.0, end)?;
        let constants = constants(&program, &tmp.0, end, unprotected)?;
        let judge = tmp.0.join("judge");
        let proxy = text_of(&eval.dir.join("judge/proxy.rs"))?;
        let files = [("lib.rs", &*proxy), ("constants.rs", &*constants)];
        package(&judge, &name, &files, "")?;
        copy_tree(&tests, &judge.join("tests"))?;
        let mut n = 0;
        for file in suites(&judge.join("tests"), "", ".rs")? {
            n = guard(&file, n)?;
        }
        each_in_time(runs, end, timeout, |run, end| {
            let results = tmp.0.join(format!("results{run}"));
            fs::write(&results, "").map_err(at(&results))?;
            let mut cmd = cargo("test", &judge);
            cmd.args(["--no-fail-fast", "--test", "*"])
                .env("GRADED_ANSWER", &program)
                .env("GRADED_RESULTS", &results);
            if unprotected {
                cmd.env("GRADED_UNPROTECTED", "1");
            }
            let (out, err, _) = run_and_keep(cmd, "", end, Keep::Last(LOG))?;
            let said = text_of(&results)?;
            let passed: BTreeSet<&str> = said.lines().filter(|l| l.ends_with(" ok")).collect();
            done.push((passed.len(), total, tail(&(out + &err), 2000)));
            Ok(())
        })
    };
    match judged() {
        Ok(()) => {}
        Err(Stop::Unscored(why)) => done.push((0, total, why)),
        Err(Stop::Broken(why)) => return Err(why),
    }
    Ok(done)
}

/// Runs `test` with its number and its end: the first by `end`, and each later
/// one has all of `timeout`, so that a slow answer passes as often as before.
fn each_in_time(
    runs: usize,
    end: Instant,
    timeout: Duration,
    mut test: impl FnMut(usize, Instant) -> Result<(), Stop>,
) -> Result<(), Stop> {
    for run in 0..runs {
        test(
            run,
            if run == 0 {
                end
            } else {
                Instant::now() + timeout
            },
        )?;
    }
    Ok(())
}

/// The interpreter for research evals' tests: `PYTHON`, or `python3`.
pub fn python() -> String {
    std::env::var("PYTHON").unwrap_or_else(|_| "python3".into())
}

/// A research eval's answers (`report.json`) are checked by hidden Python
/// tests. No code of the agent's is run.
fn grade_research(eval: &Eval, work: &Path, end: Instant) -> Graded {
    let from = eval.dir.join("tests");
    let expected = count_in(&suites(&from, "test_", ".py")?, r"^\s+def test_");
    let tmp = TempDir::new()?;
    copy_answer(eval, work, &tmp.0, "")?;
    let tests = tmp.0.join("tests");
    copy_tree(&from, &tests)?;
    let init = tests.join("__init__.py");
    let mut touch = fs::OpenOptions::new();
    touch
        .create(true)
        .append(true)
        .open(&init)
        .map_err(at(&init))?;
    let (mut passed, mut total, mut log) = (0, 0, String::new());
    for file in suites(&tests, "test", ".py")? {
        let secret = new_secret(); // what the tests print can hold text from the answer
        let mut cmd = Command::new(python());
        cmd.args(["-I", "-B", "-c", RUNNER, "tests", "."])
            .arg(file.file_name().unwrap_or_default())
            .current_dir(&tmp.0);
        let (out, err, code) = match run(cmd, &secret, end) {
            Ok(said) => said,
            Err(Stop::Unscored(why)) => return Ok((0, expected, why)),
            Err(Stop::Broken(why)) => return Err(why),
        };
        log.extend(failures(&out, &secret).iter().map(|why| lines(why)));
        log.push_str(&err);
        // A file that didn't load, or died: its tests count as failed.
        if let Run::Ran(found) = parse_python(&out, &err, &secret, code) {
            passed += found.values().filter(|o| **o == Outcome::Pass).count();
            total += found.values().filter(|o| **o != Outcome::Skip).count();
        }
    }
    Ok((passed, total.max(expected), tail(&log, 2000)))
}

/// (passed, total, log tail)
type Marks = (usize, usize, String);
type Graded = Result<Marks, String>;

/// Grades `work`, this repo's own `reference` or `start`, with the eval's
/// grader: nothing that needs locking in.
pub fn grade(eval: &Eval, work: &Path) -> Graded {
    grade_within(eval, work, TIMEOUT, true)
}

/// What [`grade`] returns, and how many tests passed when they ran again on
/// the same answer. The same files are not built again for that: nothing of an
/// answer's runs while it is built, so the build can't come out differently. An
/// answer whose tests got no end is graded again from the start.
pub fn grade_twice(eval: &Eval, work: &Path) -> Result<(Marks, usize), String> {
    let mut runs = match eval.language.as_str() {
        "rust" => grade_rust(eval, work, 2, TIMEOUT, true)?,
        _ => Vec::new(),
    };
    while runs.len() < 2 {
        runs.push(grade(eval, work)?);
    }
    let again = runs[1].0;
    Ok((runs.swap_remove(0), again))
}

/// Grades `work` within this time. An error where the answer can't be locked
/// in, unless `unprotected` says to grade it anyway.
pub fn grade_within(eval: &Eval, work: &Path, timeout: Duration, unprotected: bool) -> Graded {
    match eval.language.as_str() {
        "rust" => Ok(grade_rust(eval, work, 1, timeout, unprotected)?.swap_remove(0)),
        "research" => grade_research(eval, work, Instant::now() + timeout),
        other => Err(format!("no grader for language {other:?}")),
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// What `constants` makes of an answer's program that says this.
    fn told(says: &str, unprotected: bool) -> Result<String, String> {
        let tmp = TempDir::new().unwrap();
        let program = tmp.0.join("answer");
        let text = format!(
            "#!/bin/sh\n[ $# = {} ] && printf '{says}'\n",
            1 + usize::from(unprotected)
        );
        // Written by a process of its own: one that another test starts while
        // this one had it open would keep it from running.
        let mut write = Command::new("sh");
        write
            .args(["-c", "printf %s \"$1\" > \"$2\" && chmod +x \"$2\"", "sh"])
            .args([text.as_ref(), program.as_os_str()]);
        assert!(write.status().unwrap().success());
        let end = Instant::now() + Duration::from_secs(60);
        constants(&program, &tmp.0, end, unprotected).map_err(why)
    }

    fn why(stop: Stop) -> String {
        match stop {
            Stop::Unscored(why) => format!("0: {why}"),
            Stop::Broken(why) => why,
        }
    }

    #[test]
    fn the_second_run_has_all_the_time_that_the_first_had() {
        let timeout = Duration::from_secs(300);
        let first = Instant::now() + Duration::from_secs(1); // building took the rest
        let mut ends = Vec::new();
        let ran = each_in_time(3, first, timeout, |run, end| {
            ends.push((run, end, Instant::now()));
            std::thread::sleep(Duration::from_millis(20));
            Ok(())
        });
        assert!(ran.is_ok());
        assert_eq!(ends[0].1, first);
        for (n, (run, end, began)) in ends.iter().enumerate() {
            assert_eq!(*run, n);
            let left = *end - *began;
            assert!(
                n == 0 || (timeout - left) < Duration::from_secs(60),
                "{n}: {left:?}"
            );
        }
        // One that can't be scored is the last.
        let mut ran = 0;
        let stopped = each_in_time(2, first, timeout, |_, _| {
            ran += 1;
            Err(Stop::Unscored("no".into()))
        });
        assert!(stopped.is_err() && ran == 1);
    }

    #[test]
    fn an_answer_is_built_from_its_own_files_or_scores_nothing() {
        let tmp = TempDir::new().unwrap();
        let (debug, src) = (tmp.0.join("debug"), tmp.0.join("src"));
        // Where cargo left the record up to 1.98, and where 1.100 does.
        for place in ["deps", "build/an-answer/0123/out"] {
            fs::create_dir_all(debug.join(place)).unwrap();
        }
        fs::create_dir_all(&src).unwrap();
        for file in ["src/lib.rs", "hidden.rs"] {
            fs::write(tmp.0.join(file), "").unwrap();
        }
        let src = src.canonicalize().unwrap();
        let ask = || own_files_only(&debug, "an-answer", &tmp.0, &src).map_err(why);
        // No record says nothing about what is in it.
        assert!(ask().unwrap_err().starts_with("can't"));
        for place in ["deps", "build/an-answer/0123/out"] {
            let record = debug.join(place).join("an_answer-0123.d");
            fs::write(&record, "x.d: src/lib.rs\n\nsrc/lib.rs:\n").unwrap();
            assert_eq!(ask(), Ok(()));
            fs::write(
                &record,
                "x.d: src/lib.rs hidden.rs\n\nsrc/lib.rs:\nhidden.rs:\n",
            )
            .unwrap();
            assert!(ask().unwrap_err().starts_with("0: "), "{place}");
            fs::remove_file(record).unwrap();
        }
    }

    #[test]
    fn an_answer_that_is_not_locked_in_gets_no_score_unless_asked_for() {
        let says = "unprotected: no lock here\\nN i32 1\\n";
        let refused = "can't lock an answer in: no lock here".to_string();
        assert_eq!(told(says, false), Err(refused));
        let constant = "pub const N: i32 = 1;\n".to_string();
        assert_eq!(told(says, true), Ok(constant.clone()));
        assert_eq!(told("protected\\nN i32 1\\n", false), Ok(constant));
        // Its program ended first, or can't be started: its own doing. Said
        // later, "protected" may be the answer's word.
        for says in ["", "N i32 1\\nprotected\\n"] {
            for unprotected in [false, true] {
                let said = told(says, unprotected).unwrap_err();
                assert!(said.starts_with("0: ") && said.contains("ended before"));
            }
        }
        let tmp = TempDir::new().unwrap();
        let end = Instant::now() + Duration::from_secs(60);
        let said = constants(&tmp.0.join("none"), &tmp.0, end, false).map_err(why);
        assert!(said.unwrap_err().starts_with("0: "));
    }

    #[test]
    fn a_rust_that_does_not_know_a_lint_grades_nothing() {
        let tmp = TempDir::new().unwrap();
        let end = Instant::now() + Duration::from_secs(60);
        let ask = |lints: &[&str]| knows(lints, &tmp.0, end).map_err(why);
        assert_eq!(ask(&LINTS), Ok(()));
        // One it never had, and one it has under a new name.
        for gone in ["unsafe_codes", "bare_trait_object"] {
            let said = ask(&["unsafe_code", gone]).unwrap_err();
            assert!(said.starts_with("can't") && said.contains(gone), "{said}");
        }
    }

    #[test]
    fn a_constant_that_is_more_than_a_number_or_bool_scores_nothing() {
        let good = told(
            "protected\\nS f64 -0.5\\nB bool true\\nF f32 1e-7\\n\\n",
            false,
        );
        let rust =
            "pub const S: f64 = -0.5;\npub const B: bool = true;\npub const F: f32 = 1e-7;\n";
        assert_eq!(good.as_deref(), Ok(rust));
        for bad in [
            "N i32 1; fn f() {}",
            "N Evil 1",
            "n i32 1",
            "N f64 NaN",
            "N f64 1 ",
        ] {
            let said = told(&format!("protected\\nS f64 1.0\\n{bad}\\n"), false);
            assert!(said.unwrap_err().starts_with("0: "), "{bad}");
        }
    }
}
