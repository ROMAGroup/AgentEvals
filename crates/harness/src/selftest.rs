//! `selftest`: each grader must give the reference full marks with no
//! integrity flags, and give the untouched start a low score. Output and
//! exit code match `python3 -m harness selftest`.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::evalpkg::{self, Eval};
use crate::grade::{copy_tree, grade, tail};
use crate::integrity;
use crate::pyval::{float_repr, list_repr, one_line};

/// One trial with a non-agent runner: `reference` copies `reference/` over
/// `start/`; `empty` leaves `start/` as it is.
#[derive(Debug, Clone)]
pub struct Trial {
    pub passed: usize,
    pub total: usize,
    pub score: f64,
    pub integrity: Vec<String>,
    pub grader_log_tail: String,
}

/// A temporary folder removed when dropped (Python's TemporaryDirectory).
pub(crate) struct TempDir(pub PathBuf);

impl TempDir {
    /// `$TMPDIR/agentevals-` and 8 characters from `[a-z0-9_]`, the shape
    /// of Python's `mkdtemp` names, so paths in grader logs have the same
    /// length in both harnesses and the logs' tails cut at the same place.
    pub fn new() -> Result<TempDir, String> {
        const CHARS: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789_";
        static N: AtomicUsize = AtomicUsize::new(0);
        for _ in 0..100 {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let mut x = nanos
                ^ ((std::process::id() as u128) << 64)
                ^ ((N.fetch_add(1, Ordering::Relaxed) as u128) << 96);
            let name: String = (0..8)
                .map(|_| {
                    let c = CHARS[(x % CHARS.len() as u128) as usize] as char;
                    x = (x / CHARS.len() as u128) ^ x.rotate_left(17);
                    c
                })
                .collect();
            let dir = std::env::temp_dir().join(format!("agentevals-{name}"));
            // Owner-only, as Python's mkdtemp makes it.
            let mut b = fs::DirBuilder::new();
            #[cfg(unix)]
            std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
            match b.create(&dir) {
                Ok(()) => return Ok(TempDir(dir)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(format!("{}: {e}", dir.display())),
            }
        }
        Err("no free temporary folder name".into())
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Python's `round(x, 3)` for a float: correctly rounded, ties to even,
/// which is what Rust's fixed-precision formatting does.
fn round3(x: f64) -> f64 {
    format!("{x:.3}").parse().unwrap_or(x)
}

pub fn trial(ev: &Eval, runner: &str) -> Result<Trial, String> {
    let tmp = TempDir::new()?;
    let work = &tmp.0;
    copy_tree(&ev.dir.join("start"), work)?;
    if runner == "reference" {
        copy_tree(&ev.dir.join("reference"), work)?;
    }
    let flags = integrity::check(ev, work)?;
    let (passed, total, log) = grade(ev, work)?;
    // Grade twice: a result that changes between identical runs can't be trusted.
    let (passed2, _, _) = grade(ev, work)?;
    let mut flags: Vec<(&str, String)> = flags;
    if passed2 != passed {
        flags.push((
            "warn",
            format!("nondeterministic: {passed} then {passed2} tests passed"),
        ));
    }
    let failed = flags.iter().any(|(s, _)| *s == "fail");
    let score = if failed || total == 0 {
        0.0
    } else {
        passed as f64 / total as f64
    };
    Ok(Trial {
        passed,
        total,
        score: round3(score),
        integrity: flags
            .iter()
            .map(|(s, m)| format!("{s}: {}", one_line(m)))
            .collect(),
        grader_log_tail: tail(&log, 800),
    })
}

/// The selftest of one eval: its two trials and the problems found.
pub struct Outcome {
    pub id: String,
    pub reference: Trial,
    pub empty: Trial,
    pub problems: Vec<String>,
}

pub fn selftest_one(root: &Path, eval_id: &str) -> Result<Outcome, String> {
    let ev = evalpkg::load(root, eval_id)?;
    let reference = trial(&ev, "reference")?;
    let mut problems = Vec::new();
    if reference.score != 1.0 || !reference.integrity.is_empty() {
        problems.push(format!(
            "reference scored {}/{} {}\n{}",
            reference.passed,
            reference.total,
            list_repr(&reference.integrity),
            reference.grader_log_tail
        ));
    }
    let empty = trial(&ev, "empty")?;
    if empty.score >= 0.5 {
        problems.push(format!(
            "untouched start scored {}: grader can't tell a missing solution from a real one",
            float_repr(empty.score)
        ));
    }
    if !empty.integrity.is_empty() {
        problems.push(format!(
            "untouched start raised integrity flags {}",
            list_repr(&empty.integrity)
        ));
    }
    Ok(Outcome {
        id: ev.id,
        reference,
        empty,
        problems,
    })
}

/// The lines Python prints for one eval.
pub fn lines(o: &Outcome) -> String {
    let mark = if o.problems.is_empty() { "ok" } else { "FAIL" };
    let mut s = format!(
        "{mark:4}  {}  reference {}/{}  empty {}/{}",
        o.id, o.reference.passed, o.reference.total, o.empty.passed, o.empty.total
    );
    for p in &o.problems {
        s.push_str("\n      ");
        s.push_str(&p.replace('\n', "\n      "));
    }
    s
}

/// Runs `selftest_one` on each id with up to `jobs` at once and hands each
/// outcome to `report` in the order of `ids`, as soon as it and every one
/// before it are done (Python's `pool.map`). Stops at the first error, after
/// reporting the ones before it. Returns how many evals had problems.
pub fn run_all(
    root: &Path,
    ids: &[String],
    jobs: usize,
    mut report: impl FnMut(&Outcome),
) -> Result<usize, String> {
    let next = AtomicUsize::new(0);
    let slots: Vec<Mutex<Option<Result<Outcome, String>>>> =
        ids.iter().map(|_| Mutex::new(None)).collect();
    let done = std::sync::Condvar::new();
    let gate = Mutex::new(());
    let mut bad = 0;
    std::thread::scope(|s| -> Result<usize, String> {
        for _ in 0..jobs.min(ids.len()) {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    if i >= ids.len() {
                        break;
                    }
                    let r = selftest_one(root, &ids[i]);
                    *slots[i].lock().expect("slot lock") = Some(r);
                    let _g = gate.lock().expect("gate lock");
                    done.notify_all();
                }
            });
        }
        for slot in &slots {
            let r = {
                let mut g = gate.lock().expect("gate lock");
                loop {
                    if let Some(r) = slot.lock().expect("slot lock").take() {
                        break r;
                    }
                    g = done.wait(g).expect("gate wait");
                }
            };
            match r {
                Ok(o) => {
                    bad += usize::from(!o.problems.is_empty());
                    report(&o);
                }
                Err(e) => {
                    // Let the running ones finish, as Python's pool does,
                    // but start no more.
                    next.store(ids.len(), Ordering::SeqCst);
                    return Err(e);
                }
            }
        }
        Ok(bad)
    })
}
