//! Language graders, as `harness/grade.py` runs them. Each copies the
//! eval's hidden tests into the trial folder, runs only those, and returns
//! `(passed, total, log_tail)`. A build failure scores 0 of the expected
//! count.

use std::fs;
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use regex::{Regex, RegexBuilder};

use crate::evalpkg::Eval;

/// Seconds a grader may run, as in Python.
pub const TIMEOUT: Duration = Duration::from_secs(300);

/// The last `n` characters of `s`, as Python's `s[-n:]`.
pub fn tail(s: &str, n: usize) -> String {
    let count = s.chars().count();
    s.chars().skip(count.saturating_sub(n)).collect()
}

fn count_in(eval: &Eval, pattern: &str, suffix: &str, prefix: &str) -> usize {
    let re = RegexBuilder::new(pattern)
        .multi_line(true)
        .build()
        .expect("fixed pattern compiles");
    let Ok(rd) = fs::read_dir(eval.dir.join("tests")) else {
        return 0;
    };
    let mut n = 0;
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with(prefix) && name.ends_with(suffix) && name.len() > suffix.len() {
            if let Ok(text) = fs::read_to_string(e.path()) {
                n += re.find_iter(&text).count();
            }
        }
    }
    n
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

fn install_tests(eval: &Eval, work: &Path) -> Result<std::path::PathBuf, String> {
    let tests = work.join("tests");
    // Anything the agent wrote there is ignored.
    if tests.is_dir() {
        fs::remove_dir_all(&tests).map_err(|e| format!("{}: {e}", tests.display()))?;
    } else if tests.exists() {
        fs::remove_file(&tests).map_err(|e| format!("{}: {e}", tests.display()))?;
    }
    copy_tree(&eval.dir.join("tests"), &tests)?;
    Ok(tests)
}

/// Runs `cmd`, returning (stdout, stderr) as text; an error on timeout.
fn run(mut cmd: Command, timeout: Duration) -> Result<(String, String), String> {
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("{cmd:?}: {e}"))?;
    let mut so = child.stdout.take().expect("piped");
    let mut se = child.stderr.take().expect("piped");
    let ro = std::thread::spawn(move || {
        let mut b = Vec::new();
        let _ = so.read_to_end(&mut b);
        b
    });
    let re = std::thread::spawn(move || {
        let mut b = Vec::new();
        let _ = se.read_to_end(&mut b);
        b
    });
    let start = Instant::now();
    loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(_) => break,
            None if start.elapsed() > timeout => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!(
                    "Command {cmd:?} timed out after {} seconds",
                    timeout.as_secs()
                ));
            }
            None => std::thread::sleep(Duration::from_millis(20)),
        }
    }
    let out = ro.join().unwrap_or_default();
    let err = re.join().unwrap_or_default();
    // Python reads a grader's output as text with universal newlines.
    let text = |b: &[u8]| {
        String::from_utf8_lossy(b)
            .replace("\r\n", "\n")
            .replace('\r', "\n")
    };
    Ok((text(&out), text(&err)))
}

fn sum(re: &Regex, text: &str) -> usize {
    re.captures_iter(text)
        .filter_map(|c| c[1].parse::<usize>().ok())
        .sum()
}

fn grade_rust(eval: &Eval, work: &Path) -> Result<(usize, usize, String), String> {
    let tests = install_tests(eval, work)?;
    let mut hidden: Vec<String> = fs::read_dir(&tests)
        .map_err(|e| e.to_string())?
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            name.strip_suffix(".rs")
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        })
        .collect();
    hidden.sort();
    let mut cmd = Command::new("cargo");
    cmd.args(["test", "--offline", "--quiet"]).current_dir(work);
    // Run only the hidden suites, never the agent's own tests.
    for name in &hidden {
        cmd.args(["--test", name]);
    }
    let (so, se) = run(cmd, TIMEOUT)?;
    let out = so + &se;
    let passed = sum(
        &Regex::new(r"test result: \w+\. (\d+) passed").expect("compiles"),
        &out,
    );
    let failed = sum(&Regex::new(r"(\d+) failed;").expect("compiles"), &out);
    let expected = count_in(eval, r"^\s*#\[test\]", ".rs", "");
    // A build error, or a crash that hid tests.
    let total = (passed + failed).max(expected);
    Ok((passed, total, tail(&out, 2000)))
}

/// The interpreter for Python graders: `PYTHON`, or `python3`.
pub fn python() -> String {
    std::env::var("PYTHON").unwrap_or_else(|_| "python3".into())
}

fn grade_python(eval: &Eval, work: &Path) -> Result<(usize, usize, String), String> {
    let tests = install_tests(eval, work)?;
    fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(tests.join("__init__.py"))
        .map_err(|e| e.to_string())?;
    let mut cmd = Command::new(python());
    cmd.args(["-I", "-m", "unittest", "discover", "-s", "tests", "-t", "."])
        .current_dir(work);
    let (_, out) = run(cmd, TIMEOUT)?;
    let total = Regex::new(r"Ran (\d+) test")
        .expect("compiles")
        .captures(&out)
        .and_then(|c| c[1].parse::<usize>().ok())
        .unwrap_or(0);
    let bad = sum(
        &Regex::new(r"(?:failures|errors)=(\d+)").expect("compiles"),
        &out,
    );
    let expected = count_in(eval, r"^\s+def test_", ".py", "test_");
    let log = tail(&out, 2000);
    if total < expected {
        let passed = if total > 0 {
            total.saturating_sub(bad)
        } else {
            0
        };
        return Ok((passed, expected, log));
    }
    Ok((total.saturating_sub(bad), total, log))
}

/// Grades `work` with the eval's grader. Research evals' `report.json` is
/// checked by hidden Python tests, as Python evals are.
pub fn grade(eval: &Eval, work: &Path) -> Result<(usize, usize, String), String> {
    match eval.language.as_str() {
        "rust" => grade_rust(eval, work),
        "python" | "research" => grade_python(eval, work),
        other => Err(format!("no grader for language {other:?}")),
    }
}
