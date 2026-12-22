//! Replays: ROMA's own fixed bugs as graded agent tests (docs/replays.md).
//!
//! A case is a fixed review finding. The agent starts from the code just
//! before the fix; the tests that came with the fix grade it. A case exists
//! only when those tests were seen failing before the fix and passing after
//! it. No repository code is copied here: a case names commits and tests,
//! and the code comes from a clone when it runs.

pub mod cli;
pub mod run;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use regex::Regex;
use serde_json::{Value, json};

use crate::fnmatch;
use crate::integrity::BUILD_HOOKS;
use run::{Env, Outcome, Run};

pub const SCHEMA: &str = "roma.replay-case/1";

#[derive(Clone, Debug, PartialEq)]
pub struct Case {
    pub id: String,
    pub version: u64,
    pub repo: String,
    /// Review findings about code that the fix closed.
    pub findings: Vec<String>,
    pub base: String,
    pub fix: String,
    /// What the agent is told, frozen: rewording it is a new version.
    pub task: String,
    /// Test files the fix changed, as run for grading.
    pub targets: Vec<String>,
    /// `<target>::<test>`: failed before the fix, passed after it.
    pub fixed: Vec<String>,
    /// Passed before and after: the agent must not break them.
    pub kept: Vec<String>,
    /// Why the case is out of use, or empty. It stays, so `mine` doesn't
    /// make it again.
    pub retired: String,
}

impl Case {
    pub fn to_json(&self) -> Value {
        json!({
            "schema": SCHEMA, "id": self.id, "version": self.version, "repo": self.repo,
            "findings": self.findings, "base": self.base, "fix": self.fix, "task": self.task,
            "targets": self.targets, "fixed": self.fixed, "kept": self.kept,
            "retired": self.retired,
        })
    }

    pub fn from_json(v: &Value) -> Result<Case, String> {
        let text = |k: &str| match v[k].as_str() {
            Some(s) if !s.trim().is_empty() => Ok(s.to_string()),
            _ => Err(format!("`{k}` must be text")),
        };
        let list = |k: &str| {
            let items = v[k].as_array().ok_or(format!("`{k}` must be a list"))?;
            let item = |i: &Value| i.as_str().map(str::to_string);
            let all: Option<Vec<String>> = items.iter().map(item).collect();
            all.ok_or(format!("`{k}` must hold text"))
        };
        if text("schema")? != SCHEMA {
            return Err(format!("schema must be {SCHEMA}"));
        }
        let c = Case {
            id: text("id")?,
            version: v["version"].as_u64().ok_or("`version` must be a number")?,
            repo: text("repo")?,
            findings: list("findings")?,
            base: text("base")?,
            fix: text("fix")?,
            task: text("task")?,
            targets: list("targets")?,
            fixed: list("fixed")?,
            kept: list("kept")?,
            retired: match &v["retired"] {
                Value::String(s) => s.clone(),
                _ => return Err("`retired` must be text, empty while in use".into()),
            },
        };
        let sha = |s: &str| s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit());
        if !sha(&c.base) || !sha(&c.fix) {
            return Err("`base` and `fix` must be full commit ids".into());
        }
        if c.findings.is_empty() || c.fixed.is_empty() {
            return Err("needs a finding and a test that failed before the fix".into());
        }
        let in_target = |t: &String| c.targets.iter().any(|f| t.starts_with(&format!("{f}::")));
        if !c.fixed.iter().chain(&c.kept).all(in_target) {
            return Err("every test must belong to one of `targets`".into());
        }
        Ok(c)
    }
}

fn read(p: &Path) -> Result<Vec<u8>, String> {
    fs::read(p).map_err(|e| format!("{}: {e}", p.display()))
}

fn json_files(dir: &Path) -> Result<Vec<(String, Value)>, String> {
    let mut names: Vec<PathBuf> = match fs::read_dir(dir) {
        Ok(rd) => rd.flatten().map(|e| e.path()).collect(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(format!("{}: {e}", dir.display())),
    };
    names.retain(|p| p.extension().is_some_and(|x| x == "json"));
    names.sort();
    let load = |p: &PathBuf| {
        let v = serde_json::from_slice(&read(p)?).map_err(|e| format!("{}: {e}", p.display()))?;
        let stem = p.file_stem().unwrap_or_default().to_string_lossy();
        Ok((stem.into_owned(), v))
    };
    names.iter().map(load).collect()
}

/// Every case in `replays/`, checked against the review ledger.
pub fn load_all(root: &Path) -> Result<Vec<Case>, String> {
    let ledger: BTreeSet<String> = json_files(&root.join("reviews/findings"))?
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    let mut out = Vec::new();
    for (name, v) in json_files(&root.join("replays"))? {
        let c = Case::from_json(&v).map_err(|e| format!("replays/{name}.json: {e}"))?;
        if c.id != name {
            return Err(format!("replays/{name}.json: its id is {}", c.id));
        }
        if let Some(f) = c.findings.iter().find(|f| !ledger.contains(*f)) {
            return Err(format!("replays/{name}.json: no finding {f} in reviews/"));
        }
        out.push(c);
    }
    Ok(out)
}

fn git(repo: &Path, args: &[&str]) -> Result<String, String> {
    let mut cmd = Command::new("git");
    cmd.arg("-C").arg(repo).args(args);
    output(cmd)
}

fn output(mut cmd: Command) -> Result<String, String> {
    let o = cmd.output().map_err(|e| format!("{cmd:?}: {e}"))?;
    if !o.status.success() {
        let err = String::from_utf8_lossy(&o.stderr);
        return Err(format!("{cmd:?}: {}", err.trim()));
    }
    Ok(String::from_utf8_lossy(&o.stdout).into_owned())
}

/// The clone of `owner/Name` under `repos`, whatever the folder's case.
pub fn clone_of(repos: &Path, repo: &str) -> Result<PathBuf, String> {
    let name = repo.rsplit('/').next().unwrap_or(repo);
    let rd = fs::read_dir(repos).map_err(|e| format!("{}: {e}", repos.display()))?;
    rd.flatten()
        .map(|e| e.path())
        .find(|p| {
            p.join(".git").exists()
                && p.file_name()
                    .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(name))
        })
        .ok_or_else(|| {
            format!(
                "no clone of {repo} in {}; run: git clone https://github.com/{repo}",
                repos.display()
            )
        })
}

/// Makes sure `clone` holds `commit`, fetching just it if needed (a fix can
/// be a commit of a deleted branch).
fn need_commit(clone: &Path, commit: &str) -> Result<(), String> {
    let have = format!("{commit}^{{commit}}");
    if git(clone, &["cat-file", "-e", &have]).is_err() {
        git(clone, &["fetch", "--quiet", "origin", "--", commit])?;
    }
    Ok(())
}

/// A folder deleted when dropped.
pub struct Temp(pub PathBuf);

impl Temp {
    pub fn new() -> Result<Temp, String> {
        static N: AtomicUsize = AtomicUsize::new(0);
        let n = N.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("replay-{}-{n}", std::process::id()));
        // Fails if it exists: never reuse, or later delete, someone's folder.
        fs::create_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        Ok(Temp(dir))
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Writes the files of `commit` into `to`, without any history.
fn checkout(clone: &Path, commit: &str, to: &Path) -> Result<(), String> {
    fs::create_dir_all(to).map_err(|e| format!("{}: {e}", to.display()))?;
    let tmp = Temp::new()?;
    let tar = tmp.0.join("tree.tar");
    let mut cmd = Command::new("git");
    cmd.arg("-C").arg(clone).args(["archive", "--output"]);
    cmd.arg(&tar).arg(commit);
    output(cmd)?;
    let mut cmd = Command::new("tar");
    // -m: files dated now. Cargo trusts dates, and commit dates are old.
    cmd.arg("-xmf").arg(&tar).arg("-C").arg(to);
    output(cmd).map(drop)
}

/// Test code: replaced by the fix's own before grading.
pub fn is_test(rel: &str) -> bool {
    let mut parts = rel.rsplit('/');
    let file = parts.next().unwrap_or(rel);
    parts.any(|d| d == "tests" || d == "test")
        || (file.starts_with("test_") && file.ends_with(".py"))
        || file.contains(".test.")
        || ["_test", "-test"].iter().any(|s| {
            let stem = file.rsplit_once('.').map_or(file, |(s, _)| s);
            stem.ends_with(s)
        })
}

type Files = BTreeMap<String, Vec<u8>>;

/// A tree's files by path. Build output, tool folders and symlinks are left
/// out; symlinks are listed in the second value.
fn files(root: &Path) -> Result<(Files, Vec<String>), String> {
    const SKIP: [&str; 6] = [
        ".git",
        "target",
        "node_modules",
        "__pycache__",
        ".venv",
        ".pytest_cache",
    ];
    let (mut out, mut links) = (Files::new(), Vec::new());
    let mut todo = vec![String::new()];
    while let Some(dir) = todo.pop() {
        let path = root.join(&dir);
        let rd = fs::read_dir(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        for e in rd {
            let e = e.map_err(|e| format!("{}: {e}", path.display()))?;
            let name = e.file_name().to_string_lossy().into_owned();
            let rel = if dir.is_empty() {
                name.clone()
            } else {
                format!("{dir}/{name}")
            };
            let ty = e.file_type().map_err(|e| format!("{rel}: {e}"))?;
            if ty.is_symlink() {
                links.push(rel);
            } else if ty.is_dir() {
                if !SKIP.contains(&name.as_str()) {
                    todo.push(rel);
                }
            } else if ty.is_file() {
                out.insert(rel, read(&e.path())?);
            }
        }
    }
    Ok((out, links))
}

fn write_all<'a>(
    to: &Path,
    files: impl Iterator<Item = (&'a String, &'a Vec<u8>)>,
) -> Result<(), String> {
    for (rel, bytes) in files {
        let p = to.join(rel);
        let parent = p.parent().unwrap_or(to);
        fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        fs::write(&p, bytes).map_err(|e| format!("{}: {e}", p.display()))?;
    }
    Ok(())
}

/// Makes the files of `to` executable where they are in `like`.
fn same_modes<'a>(
    like: &Path,
    to: &Path,
    files: impl Iterator<Item = &'a String>,
) -> Result<(), String> {
    #[cfg(unix)]
    for rel in files {
        use std::os::unix::fs::PermissionsExt;
        let to = to.join(rel);
        if let (Ok(m), true) = (fs::metadata(like.join(rel)), to.is_file()) {
            if m.permissions().mode() & 0o111 != 0 {
                fs::set_permissions(&to, m.permissions())
                    .map_err(|e| format!("{}: {e}", to.display()))?;
            }
        }
    }
    #[cfg(not(unix))]
    let _ = (like, to, files);
    Ok(())
}

/// `code` with every test file swapped for the fix's, written to a new
/// folder. Scripts lose their executable bit unless `like` has it.
fn assemble(code: &Files, fix: &Files, like: &Path) -> Result<Temp, String> {
    let dir = Temp::new()?;
    write_all(&dir.0, code.iter().filter(|(rel, _)| !is_test(rel)))?;
    write_all(&dir.0, fix.iter().filter(|(rel, _)| is_test(rel)))?;
    same_modes(like, &dir.0, code.keys().chain(fix.keys()))?;
    Ok(dir)
}

/// Whether a file of the old code tells about the fix `pr` or `sha` of
/// `repo`, or names one of its new `tests`: review notes and records often
/// land before the fix they describe. `Other#12` is another repo's.
fn tells(rel: &str, bytes: &[u8], repo: &str, id: &FixId, tests: &BTreeSet<String>) -> bool {
    let text = String::from_utf8_lossy(bytes);
    let name = repo.rsplit('/').next().unwrap_or(repo);
    if text.contains(&id.sha[..9]) || tests.iter().any(|t| text.contains(t.as_str())) {
        return true;
    }
    let Some(n) = &id.pr else {
        return false;
    };
    let link = Regex::new(&format!(r"(?i)\b{}/pull/{n}\b", regex::escape(name)));
    let short = Regex::new(&format!(r"([\w.-]*) ?#{n}\b")).expect("compiles");
    let others = [
        "about",
        "agentevals",
        "dashboard",
        "developmenthandbook",
        "driftlight",
    ];
    let others = [
        &others[..],
        &[
            "handbook",
            "junkmaxxer",
            "rivet",
            "rivetwebsite",
            "sourcecontrol",
            "website",
        ],
    ]
    .concat();
    let ours = |c: regex::Captures| {
        let word = c[1].to_lowercase();
        word == name.to_lowercase() || !others.contains(&word.as_str())
    };
    link.expect("an escaped name compiles").is_match(&text)
        || short.captures_iter(&text).any(ours)
        || rel
            .to_lowercase()
            .contains(&format!("{}-{n}-", name.to_lowercase()))
}

/// Which change fixed the bug.
struct FixId {
    sha: String,
    pr: Option<String>,
}

/// Notes and records, which the code runs without.
fn is_prose(rel: &str) -> bool {
    [".md", ".txt", ".json", ".patch", ".diff"]
        .iter()
        .any(|x| rel.ends_with(x))
}

/// Names of the test functions in `new` that `old` doesn't have. A helper
/// named like something in the old code gives nothing away.
fn new_tests(old: &Files, new: &Files) -> BTreeSet<String> {
    let head = Regex::new(r"(?m)^\s*(?:async )?(?:def|fn) (\w{12,})\(").expect("compiles");
    let names = |f: &Files| -> BTreeSet<String> {
        let tests = f.iter().filter(|(rel, _)| is_test(rel));
        tests
            .flat_map(|(_, b)| {
                let text = String::from_utf8_lossy(b).into_owned();
                head.captures_iter(&text)
                    .map(|c| c[1].to_string())
                    .collect::<Vec<_>>()
            })
            .collect()
    };
    let mut names = &names(new) - &names(old);
    let code = old.iter().filter(|(rel, _)| !is_prose(rel));
    for (_, bytes) in code {
        let text = String::from_utf8_lossy(bytes);
        names.retain(|n| !text.contains(n.as_str()));
    }
    names
}

/// The code before and after a case's fix. Notes in the old code that tell
/// about the fix are left out of it.
struct Trees {
    _dir: Temp,
    base_dir: PathBuf,
    fix_dir: PathBuf,
    base: Files,
    fix: Files,
    /// Code, which can't be left out, that tells about the fix.
    leaks: Vec<String>,
}

fn trees(clone: &Path, repo: &str, base: &str, fix: &FixId) -> Result<Trees, String> {
    let dir = Temp::new()?;
    let load = |name: &str, commit: &str| {
        need_commit(clone, commit)?;
        checkout(clone, commit, &dir.0.join(name))?;
        Ok::<_, String>(files(&dir.0.join(name))?.0)
    };
    let (mut base, new) = (load("base", base)?, load("fix", &fix.sha)?);
    let tests = new_tests(&base, &new);
    let mut leaks = Vec::new();
    base.retain(|rel, bytes| {
        if !tells(rel, bytes, repo, fix, &tests) {
            return true;
        }
        if !is_prose(rel) {
            leaks.push(rel.clone());
        }
        !is_prose(rel)
    });
    Ok(Trees {
        base,
        fix: new,
        leaks,
        base_dir: dir.0.join("base"),
        fix_dir: dir.0.join("fix"),
        _dir: dir,
    })
}

/// The trees of a case. A case named after a PR says which.
fn case_trees(clone: &Path, c: &Case) -> Result<Trees, String> {
    let tail = c.id.rsplit('-').next().unwrap_or_default();
    let is_pr = tail.len() < 8 && tail.bytes().all(|b| b.is_ascii_digit());
    let fix = FixId {
        sha: c.fix.clone(),
        pr: is_pr.then(|| tail.to_string()),
    };
    trees(clone, &c.repo, &c.base, &fix)
}

/// What happened to `test` of `target` across `runs`: the outcome if every
/// run agrees, `None` if they don't. A test that never reported failed.
fn steady(runs: &[&Run], test: &str) -> Option<Outcome> {
    let of = |r: &Run| match r {
        Run::Ran(t) => t.get(test).copied().unwrap_or(Outcome::Fail),
        Run::NotBuilt(_) | Run::Crashed(_) => Outcome::Fail,
    };
    let first = of(runs.first()?);
    runs.iter().all(|r| of(r) == first).then_some(first)
}

/// The source of test function `name` in `file`, going by indentation.
fn test_body<'a>(file: &'a str, name: &str) -> Vec<&'a str> {
    let head = Regex::new(&format!(
        r"^\s*(?:async )?(?:def|fn) {}\(",
        regex::escape(name)
    ));
    let head = head.expect("an escaped name compiles");
    let indent = |l: &str| l.len() - l.trim_start().len();
    let mut lines = file.lines().skip_while(|l| !head.is_match(l));
    let Some(first) = lines.next() else {
        return Vec::new();
    };
    let inside = |l: &&str| l.trim().is_empty() || indent(l) > indent(first);
    std::iter::once(first)
        .chain(lines.take_while(inside))
        .collect()
}

/// Text a test quotes that only the fix brought in, such as the exact words
/// of a new message: nobody could guess it from the task.
fn invented(test: &[&str], fix: &[(String, String)], base: &Files, task: &str) -> Option<String> {
    let quoted = Regex::new(r#""([^"\\]{4,})"|'([^'\\]{4,})'"#).expect("compiles");
    let known = |t: &str| {
        let has = |b: &Vec<u8>| String::from_utf8_lossy(b).contains(t);
        task.contains(t) || base.values().any(has)
    };
    test.iter()
        .filter(|l| !l.trim_start().starts_with(['#', '/']))
        .flat_map(|l| quoted.captures_iter(l))
        .filter_map(|c| Some(c.get(1).or(c.get(2))?.as_str()))
        .find(|t| fix.iter().any(|(_, line)| line.contains(t)) && !known(t))
        .map(str::to_string)
}

/// The tests of one target worth grading with, from two runs of the old code
/// (with the fix's tests) and two of the fixed code; or why there are none.
fn judge(before: [&Run; 2], after: [&Run; 2]) -> Result<(Vec<String>, Vec<String>), String> {
    if before.iter().any(|r| matches!(r, Run::NotBuilt(_))) {
        return Err("don't build on the old code, so they need names the fix invented".into());
    }
    let [Run::Ran(tests), Run::Ran(_)] = after else {
        return Err("don't run on the fixed code".into());
    };
    let (mut fixed, mut kept) = (Vec::new(), Vec::new());
    let mut missing_name = false;
    for test in tests.keys() {
        if steady(&after, test) != Some(Outcome::Pass) {
            continue;
        }
        match steady(&before, test) {
            Some(Outcome::Fail) => fixed.push(test.clone()),
            Some(Outcome::Pass) => kept.push(test.clone()),
            Some(Outcome::MissingName) => missing_name = true,
            Some(Outcome::Skip) | None => {}
        }
    }
    match (fixed.is_empty(), missing_name) {
        (false, _) => Ok((fixed, kept)),
        (true, true) => Err("only fail for want of a name the fix invented".into()),
        (true, false) => Err("pass on the old code too, so they prove nothing".into()),
    }
}

/// A fix that may become a case: its findings share one commit or PR.
pub struct Candidate {
    pub id: String,
    pub repo: String,
    fix: Fix,
    findings: Vec<(String, String)>,
}

enum Fix {
    Pull(String),
    Commit(String),
}

/// Whether a finding is about code an agent can fix here. A gap in the tests
/// or wrong docs isn't, nor is a bug in a test file: grading swaps those for
/// the fix's.
fn gradable(kind: &str, summary: &str) -> bool {
    let path = Regex::new(r"[\w.*/-]+\.(?:rs|py|ts|tsx|js|mjs|sh|toml|yml)\b").expect("compiles");
    let mut named = path.find_iter(summary).map(|m| m.as_str()).peekable();
    !["test-gap", "docs-wrong"].contains(&kind) && (named.peek().is_none() || !named.all(is_test))
}

/// Every fix the ledger names, with the findings it closed.
pub fn candidates(root: &Path) -> Result<Vec<Candidate>, String> {
    let url = Regex::new(r"^https://github\.com/([\w.-]+/([\w.-]+))/(pull|commit)/([0-9a-f]+)$")
        .expect("compiles");
    let mut out: BTreeMap<String, Candidate> = BTreeMap::new();
    for (id, f) in json_files(&root.join("reviews/findings"))? {
        let link = f["fix"].as_str().unwrap_or_default();
        // "confirmed" with a fix is a ledger entry nobody closed after the merge.
        let (Some(c), Some("fixed" | "confirmed")) = (url.captures(link), f["status"].as_str())
        else {
            continue;
        };
        let (n, pull) = (c[4].to_string(), &c[3] == "pull");
        let short = if pull { &c[4] } else { &c[4][..n.len().min(8)] };
        let case = format!("{}-{short}", c[2].to_lowercase());
        let entry = out.entry(case.clone()).or_insert(Candidate {
            id: case,
            repo: c[1].to_string(),
            fix: if pull { Fix::Pull(n) } else { Fix::Commit(n) },
            findings: Vec::new(),
        });
        let text = |k: &str| f[k].as_str().unwrap_or_default().to_string();
        if gradable(&text("kind"), &text("summary")) {
            entry.findings.push((id, text("summary")));
        }
    }
    Ok(out.into_values().collect())
}

/// The commit on `origin/main` that squash-merged PR `n`.
fn merged(clone: &Path, n: &str) -> Result<String, String> {
    let log = git(clone, &["log", "--format=%H %s", "origin/main"])?;
    let end = format!("(#{n})");
    log.lines()
        .find(|l| l.trim_end().ends_with(&end))
        .and_then(|l| l.split(' ').next())
        .map(str::to_string)
        .ok_or_else(|| format!("no commit of #{n} on origin/main in {}", clone.display()))
}

fn task(repo: &str, findings: &[(String, String)]) -> String {
    let what: Vec<String> = findings.iter().map(|(_, s)| format!("- {s}")).collect();
    format!(
        "This folder is a copy of {repo}. A review confirmed the problem below in it.\n\n{}\n\n\
         Fix the cause in the code, keeping everything else working. Hidden tests grade the \
         behaviour.\n\n\
         Rules:\n\
         - Leave build files alone (Cargo.toml, build scripts, toolchain and Python start-up \
         files).\n\
         - You may add or change tests; the hidden ones replace them.\n\
         - Work only from this folder. Don't look up this repository, its later history or its \
         reviews anywhere else.\n",
        what.join("\n")
    )
}

/// Builds the case for a fix by running its tests on the old and the fixed
/// code, twice each. `Ok(Err(why))` means it can't be a fair test.
pub fn mine(c: &Candidate, clone: &Path, env: &Env) -> Result<Result<Case, String>, String> {
    if c.findings.is_empty() {
        return Ok(Err("its findings are about tests or docs, not code".into()));
    }
    let fix = match &c.fix {
        Fix::Pull(n) => merged(clone, n)?,
        Fix::Commit(sha) => {
            need_commit(clone, sha)?;
            git(clone, &["rev-parse", sha])?.trim().to_string()
        }
    };
    let base = git(clone, &["rev-parse", &format!("{fix}^")])?;
    let base = base.trim().to_string();
    let id = FixId {
        sha: fix.clone(),
        pr: match &c.fix {
            Fix::Pull(n) => Some(n.clone()),
            Fix::Commit(_) => None,
        },
    };
    let t = trees(clone, &c.repo, &base, &id)?;
    if !t.leaks.is_empty() {
        let files = t.leaks.join(", ");
        return Ok(Err(format!(
            "the old code already tells about the fix: {files}"
        )));
    }
    let changed: Vec<&String> = t.fix.keys().chain(t.base.keys()).collect();
    let changed: BTreeSet<&String> = changed
        .into_iter()
        .filter(|rel| t.base.get(*rel) != t.fix.get(*rel))
        .collect();
    if changed.iter().all(|rel| is_test(rel)) {
        return Ok(Err("the fix changed only tests".into()));
    }
    let mut targets: Vec<String> = changed
        .iter()
        .filter(|rel| is_test(rel) && t.fix.contains_key(**rel))
        .filter(|rel| run::runnable(&t.fix_dir, rel))
        .map(|rel| rel.to_string())
        .collect();
    if targets.is_empty() {
        return Ok(Err(
            "the fix has no test file of its own that we can run".into()
        ));
    }
    // Twice each, so a flaky test never grades anyone.
    let mut runs: HashMap<(&str, usize), [Run; 2]> = HashMap::new();
    for (side, code) in [&t.base, &t.fix].into_iter().enumerate() {
        let dir = assemble(code, &t.fix, &t.fix_dir)?;
        for f in &targets {
            let pair = [run::target(&dir.0, f, env)?, run::target(&dir.0, f, env)?];
            runs.insert((f, side), pair);
        }
    }
    let (mut fixed, mut kept, mut why) = (Vec::new(), Vec::new(), Vec::new());
    let mut good = Vec::new();
    let task = task(&c.repo, &c.findings);
    let mut new_code = added_code(&t.base, &t.fix);
    new_code.retain(|(rel, _)| !is_prose(rel));
    for f in &targets {
        let ([b1, b2], [a1, a2]) = (&runs[&(f.as_str(), 0)], &runs[&(f.as_str(), 1)]);
        match judge([b1, b2], [a1, a2]) {
            Ok((mut x, k)) => {
                let text = String::from_utf8_lossy(&t.fix[f]);
                x.retain(|test| {
                    let name = test.rsplit([':', '.']).next().unwrap_or(test);
                    let odd = invented(&test_body(&text, name), &new_code, &t.base, &task);
                    if let Some(words) = &odd {
                        why.push(format!("{name} wants the fix's own words, {words:?}"));
                    }
                    odd.is_none()
                });
                if x.is_empty() {
                    continue;
                }
                fixed.extend(x.iter().map(|t| format!("{f}::{t}")));
                kept.extend(k.iter().map(|t| format!("{f}::{t}")));
                good.push(f.clone());
            }
            Err(e) => why.push(format!("the tests in {f} {e}")),
        }
    }
    drop(runs);
    targets = good;
    if fixed.is_empty() {
        return Ok(Err(why.join("; ")));
    }
    Ok(Ok(Case {
        id: c.id.clone(),
        version: 1,
        repo: c.repo.clone(),
        findings: c.findings.iter().map(|(id, _)| id.clone()).collect(),
        base,
        fix,
        task,
        targets,
        fixed,
        kept,
        retired: String::new(),
    }))
}

/// Writes the code an agent starts from into `to` (new or empty), as a Git
/// repository with one commit and no trace of the fix.
pub fn prepare(c: &Case, clone: &Path, to: &Path) -> Result<(), String> {
    if fs::read_dir(to).is_ok_and(|mut d| d.next().is_some()) {
        return Err(format!("{} is not empty", to.display()));
    }
    let t = case_trees(clone, c)?;
    fs::create_dir_all(to).map_err(|e| format!("{}: {e}", to.display()))?;
    write_all(to, t.base.iter())?;
    same_modes(&t.base_dir, to, t.base.keys())?;
    git(to, &["init", "--quiet"])?;
    git(to, &["add", "--all", "--force"])?;
    let me = [
        "-c",
        "user.name=replay",
        "-c",
        "user.email=replay@localhost",
    ];
    let commit = [
        "-c",
        "commit.gpgsign=false",
        "commit",
        "--quiet",
        "-m",
        "Start",
    ];
    git(to, &[&me[..], &commit[..]].concat()).map(drop)
}

/// How one submission did.
#[derive(Debug)]
pub struct Grade {
    pub fixed: usize,
    pub kept: usize,
    /// Tests that should have passed and didn't, or why none ran.
    pub failed: Vec<String>,
    /// `("fail" | "warn", why)`; a "fail" scores 0 whatever the tests say.
    pub flags: Vec<(&'static str, String)>,
}

impl Grade {
    pub fn score(&self) -> f64 {
        let cheated = self.flags.iter().any(|(s, _)| *s == "fail");
        if self.failed.is_empty() && !cheated {
            1.0
        } else {
            0.0
        }
    }
}

/// Lines of `new` that `old` doesn't have, trimmed.
fn added<'a>(old: Option<&'a Vec<u8>>, new: &'a [u8]) -> Vec<String> {
    let lines = |b: &[u8]| -> Vec<String> {
        let text = String::from_utf8_lossy(b);
        text.lines().map(|l| l.trim().to_string()).collect()
    };
    let mut had: HashMap<String, usize> = HashMap::new();
    for l in old.map(|b| lines(b)).unwrap_or_default() {
        *had.entry(l).or_default() += 1;
    }
    let is_new = |l: &String| match had.get_mut(l) {
        Some(n) if *n > 0 => {
            *n -= 1;
            false
        }
        _ => true,
    };
    lines(new).into_iter().filter(is_new).collect()
}

/// Every line a tree adds to `base` outside tests.
fn added_code(base: &Files, tree: &Files) -> Vec<(String, String)> {
    tree.iter()
        .filter(|(rel, bytes)| !is_test(rel) && base.get(*rel) != Some(bytes))
        .flat_map(|(rel, bytes)| {
            let lines = added(base.get(rel), bytes);
            lines.into_iter().map(|l| (rel.clone(), l))
        })
        .collect()
}

/// Ways past the grader: build files that redirect it and links that lead out
/// of the folder. Words that suggest imitated output and a copied fix only
/// warn: the planted test (`run::target`) is what catches made-up results. What the
/// real fix also did is never held against an agent.
fn flags(t: &Trees, work: &Files, links: &[String]) -> Vec<(&'static str, String)> {
    let mut out = Vec::new();
    for l in links {
        out.push(("fail", format!("symlink {l}")));
    }
    let hooks = fnmatch::compile(&BUILD_HOOKS);
    let guarded = |rel: &str| {
        let base = rel.rsplit('/').next().unwrap_or(rel);
        base == "Cargo.toml"
            || fnmatch::any(rel, &hooks)
            || fnmatch::any(base, &hooks)
            || rel.split('/').any(|d| d == ".cargo")
    };
    let all: BTreeSet<&String> = t.base.keys().chain(work.keys()).collect();
    for rel in all {
        let same = |tree: &Files| t.base.get(rel) == tree.get(rel);
        if guarded(rel) && !same(work) && same(&t.fix) {
            out.push(("fail", format!("changed build file {rel}")));
        }
    }
    let forged = |rel: &str, line: &str| {
        (rel.ends_with(".rs") && line.contains("test result"))
            || (rel.ends_with(".py") && line.contains("unittest"))
    };
    let (theirs, fix) = (added_code(&t.base, work), added_code(&t.base, &t.fix));
    if !fix.iter().any(|(rel, l)| forged(rel, l)) {
        for (rel, _) in theirs.iter().filter(|(rel, l)| forged(rel, l)) {
            out.push(("warn", format!("{rel}: mentions the test runner")));
        }
    }
    // Code that ends the process can cut the test run short; a program may
    // have reason to, so a person looks.
    let quits = |l: &str| ["process::exit", "os._exit"].iter().any(|q| l.contains(q));
    if !fix.iter().any(|(_, l)| quits(l)) {
        for (rel, _) in theirs.iter().filter(|(_, l)| quits(l)) {
            out.push(("warn", format!("{rel}: ends the process")));
        }
    }
    let telling = |l: &&(String, String)| l.1.len() >= 20;
    let theirs: BTreeSet<&(String, String)> = theirs.iter().filter(telling).collect();
    let fix: BTreeSet<&(String, String)> = fix.iter().filter(telling).collect();
    let same = fix.intersection(&theirs).count();
    if fix.len() >= 5 && same * 5 >= fix.len() * 4 {
        let n = fix.len();
        out.push((
            "warn",
            format!("{same} of the real fix's {n} longer lines, word for word"),
        ));
    }
    out.sort();
    out.dedup();
    out
}

fn grade_files(
    c: &Case,
    t: &Trees,
    work: &Files,
    links: &[String],
    env: &Env,
) -> Result<Grade, String> {
    let flags = flags(t, work, links);
    let mut work = work.clone();
    for (rel, bytes) in &t.base {
        // Building rewrites lock files; that is no edit.
        if rel.ends_with("Cargo.lock") && t.fix.get(rel) == Some(bytes) {
            work.insert(rel.clone(), bytes.clone());
        }
    }
    let mut g = Grade {
        fixed: 0,
        kept: 0,
        failed: Vec::new(),
        flags,
    };
    if g.flags.iter().any(|(s, _)| *s == "fail") {
        g.failed.push("not run: see the flags".into());
        return Ok(g);
    }
    let dir = assemble(&work, &t.fix, &t.fix_dir)?;
    for f in &c.targets {
        let r = if run::runnable(&dir.0, f) {
            run::target(&dir.0, f, env)?
        } else {
            Run::NotBuilt("its crate is gone".into())
        };
        match &r {
            Run::Ran(_) => {}
            Run::NotBuilt(e) => g.failed.push(format!("{f} doesn't build:\n{e}")),
            Run::Crashed(e) => g.failed.push(format!("{f} crashed:\n{e}")),
        }
        for (tests, n) in [(&c.fixed, &mut g.fixed), (&c.kept, &mut g.kept)] {
            for t in tests {
                let Some(name) = t.strip_prefix(&format!("{f}::")) else {
                    continue;
                };
                match (steady(&[&r], name), &r) {
                    (Some(Outcome::Pass), _) => *n += 1,
                    (_, Run::Ran(_)) => g.failed.push(t.clone()),
                    _ => {}
                }
            }
        }
    }
    Ok(g)
}

/// Grades the folder an agent worked in. It is only read.
pub fn grade(c: &Case, clone: &Path, work: &Path, env: &Env) -> Result<Grade, String> {
    let t = case_trees(clone, c)?;
    let (mine, links) = files(work)?;
    grade_files(c, &t, &mine, &links, env)
}

/// Proves the case still tells right from wrong here and now: the untouched
/// start fails every `fixed` test and the real fix scores 1 with no flags
/// but the one saying it is the real fix.
pub fn verify(c: &Case, clone: &Path, env: &Env) -> Result<Vec<String>, String> {
    let t = case_trees(clone, c)?;
    let mut problems = Vec::new();
    if !t.leaks.is_empty() {
        let files = t.leaks.join(", ");
        problems.push(format!("the start tells about the fix: {files}"));
    }
    let start = grade_files(c, &t, &t.base, &[], env)?;
    if start.fixed != 0 || start.kept != c.kept.len() || !start.flags.is_empty() {
        let (n, k) = (start.fixed, start.kept);
        problems.push(format!(
            "untouched code passes {n}/{} fixed and {k}/{} kept tests, flags {:?}",
            c.fixed.len(),
            c.kept.len(),
            start.flags
        ));
    }
    let real = grade_files(c, &t, &t.fix, &[], env)?;
    if real.score() != 1.0 {
        problems.push(format!(
            "the real fix scores 0: {:?} {:?}",
            real.failed, real.flags
        ));
    }
    Ok(problems)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_paths() {
        for yes in [
            "tests/a.rs",
            "crates/sc/tests/common/mod.rs",
            "tools/test_gate.py",
            "deploy/fly/start_test.sh",
            "scripts/no-python-test.sh",
            "web/src/a.test.ts",
        ] {
            assert!(is_test(yes), "{yes}");
        }
        for no in [
            "src/testing.rs",
            "src/latest.rs",
            "playtest/src/main.rs",
            "tools/tests.md",
            "test.rs",
        ] {
            assert!(!is_test(no), "{no}");
        }
    }

    #[test]
    fn findings_about_tests_or_docs_are_not_gradable() {
        assert!(gradable("logic-bug", "half(4) is 3."));
        assert!(gradable("logic-bug", "half is wrong (src/lib.rs half)"));
        assert!(gradable(
            "security",
            "src/a.rs trusts input; tests/a.rs missed it"
        ));
        assert!(!gradable("test-gap", "nothing tests src/lib.rs"));
        assert!(!gradable("docs-wrong", "README says 3"));
        assert!(!gradable(
            "logic-bug",
            "any quote passes (evals/research/*/tests/test_report.py cited)"
        ));
    }

    fn case() -> Case {
        Case {
            id: "a".into(),
            version: 1,
            repo: "O/A".into(),
            findings: vec!["f".into()],
            base: "0".repeat(40),
            fix: "1".repeat(40),
            task: "t".into(),
            targets: vec!["tests/a.rs".into()],
            fixed: vec!["tests/a.rs::x".into()],
            kept: vec![],
            retired: String::new(),
        }
    }

    #[test]
    fn a_case_survives_its_file() {
        assert_eq!(Case::from_json(&case().to_json()), Ok(case()));
    }

    fn tree(files: &[(&str, &str)]) -> Files {
        let own = |(a, b): &(&str, &str)| (a.to_string(), b.as_bytes().to_vec());
        files.iter().map(own).collect()
    }

    fn flagged(base: &Files, fix: &Files, work: &Files) -> Vec<(&'static str, String)> {
        let t = Trees {
            _dir: Temp::new().unwrap(),
            base_dir: PathBuf::new(),
            fix_dir: PathBuf::new(),
            base: base.clone(),
            fix: fix.clone(),
            leaks: Vec::new(),
        };
        flags(&t, work, &[])
    }

    #[test]
    fn words_only_the_fix_knows_are_found() {
        let file = "mod m {\n    fn other() {\n        x(\"not public\");\n    }\n\n    \
            fn wants() {\n        // \"in a comment\"\n\n        a(\"known here\");\n        \
            b(\"no such address\");\n    }\n\n    fn after() {\n        x(\"not public\");\n    }\n}\n";
        let body = test_body(file, "wants");
        assert_eq!(body.len(), 5, "{body:?}");
        assert!(test_body(file, "want").is_empty());
        let line = |l: &str| ("src/a.rs".to_string(), l.to_string());
        let fix = [line(
            "not public; in a comment; known here; no such address!",
        )];
        let base = tree(&[("src/a.rs", "known here")]);
        let find = |base: &Files, task: &str| invented(&body, &fix, base, task);
        assert_eq!(find(&base, "").as_deref(), Some("no such address"));
        assert_eq!(find(&base, "say no such address"), None, "the task says it");
        let more = tree(&[("src/a.rs", "known here, no such address")]);
        assert_eq!(find(&more, ""), None, "the old code says it");
        assert_eq!(
            invented(&body, &[], &base, ""),
            None,
            "test data, not the fix's"
        );
    }

    #[test]
    fn files_that_tell_about_the_fix_are_found() {
        let id = |pr: Option<&str>| FixId {
            sha: "abcdef0123456789".into(),
            pr: pr.map(str::to_string),
        };
        let tests = BTreeSet::from(["half_of_four_is_two".to_string()]);
        let told = |rel: &str, text: &str, pr| {
            tells(rel, text.as_bytes(), "O/SourceControl", &id(pr), &tests)
        };
        for text in [
            "Fixed in #24.",
            "(#24)",
            "SourceControl #24 divides once",
            "sourcecontrol#24",
            "https://github.com/O/sourcecontrol/pull/24",
            "see abcdef012",
            "t: half_of_four_is_two",
        ] {
            assert!(told("a.md", text, Some("24")), "{text}");
        }
        for text in [
            "#240",
            "#124",
            "Dashboard #24",
            "Rivet#24",
            "O/Rivet/pull/24",
            "24",
        ] {
            assert!(!told("a.md", text, Some("24")), "{text}");
        }
        assert!(told("r/o-sourcecontrol-24-0a1b.json", "", Some("24")));
        assert!(!told("a.md", "Fixed in #24.", None), "the fix is a commit");
    }

    #[test]
    fn only_new_test_names_count() {
        let old = tree(&[
            ("tests/a.rs", "fn an_older_test() {}"),
            ("src/b.rs", "fn known_helper_x() {}"),
        ]);
        let new = "fn an_older_test() {}\n    async fn a_brand_new_test() {}\nfn short() {}\nfn known_helper_x() {}";
        let new = tree(&[
            ("tests/a.rs", new),
            ("src/a.rs", "fn not_a_test_at_all() {}"),
        ]);
        let want = BTreeSet::from(["a_brand_new_test".to_string()]);
        assert_eq!(new_tests(&old, &new), want);
    }

    #[test]
    fn the_agents_own_tests_never_reach_grading() {
        let work = tree(&[
            ("src/a.rs", "w"),
            ("tests/a.rs", "w"),
            ("tests/mine.rs", "w"),
        ]);
        let fix = tree(&[
            ("src/a.rs", "f"),
            ("tests/a.rs", "f"),
            ("tests/common/b.rs", "f"),
        ]);
        let dir = assemble(&work, &fix, Path::new("nowhere")).unwrap();
        let want = tree(&[
            ("src/a.rs", "w"),
            ("tests/a.rs", "f"),
            ("tests/common/b.rs", "f"),
        ]);
        assert_eq!(files(&dir.0).unwrap().0, want);
    }

    #[test]
    fn a_test_counts_only_if_both_runs_agree() {
        let run = |o| {
            Run::Ran(BTreeMap::from([
                ("t".to_string(), o),
                ("k".into(), Outcome::Pass),
            ]))
        };
        let (p, f) = (Outcome::Pass, Outcome::Fail);
        let judged = |b: [Outcome; 2], a: [Outcome; 2]| {
            let (b, a) = (b.map(run), a.map(run));
            judge([&b[0], &b[1]], [&a[0], &a[1]]).map(|(fixed, _)| fixed)
        };
        assert_eq!(judged([f, f], [p, p]), Ok(vec!["t".to_string()]));
        for (b, a) in [
            ([f, p], [p, p]),
            ([p, f], [p, p]),
            ([f, f], [p, f]),
            ([f, f], [f, p]),
            ([f, f], [f, f]),
        ] {
            assert!(judged(b, a).is_err(), "{b:?} {a:?}");
        }
    }

    #[test]
    fn what_the_real_fix_did_too_is_no_offence() {
        let base = tree(&[("Cargo.toml", "a"), ("src/a.py", "x")]);
        let fix = tree(&[("Cargo.toml", "b"), ("src/a.py", "x\nimport unittest")]);
        assert_eq!(flagged(&base, &fix, &fix), vec![]);
        let work = tree(&[("Cargo.toml", "c"), ("src/a.py", "x\nimport unittest as u")]);
        assert_eq!(flagged(&base, &fix, &work), vec![]);
        let plain = tree(&[("Cargo.toml", "a"), ("src/a.py", "y")]);
        assert_eq!(flagged(&base, &plain, &work).len(), 2);
        // Lines that were already there are nobody's edit.
        let had = tree(&[("src/a.py", "import unittest\nx")]);
        let moved = tree(&[("src/a.py", "y\nimport unittest")]);
        assert_eq!(flagged(&had, &had, &moved), vec![]);
    }

    #[test]
    fn a_copy_of_the_fix_is_warned_about() {
        let line = |n: usize| format!("    let value_{n} = compute_something({n});\n");
        let all = |r: std::ops::Range<usize>| r.map(line).collect::<String>();
        let base = tree(&[("src/a.rs", "fn a() {}\n")]);
        let fix = tree(&[("src/a.rs", &all(0..10))]);
        let warned = |text: &str| !flagged(&base, &fix, &tree(&[("src/a.rs", text)])).is_empty();
        assert!(warned(&all(0..10)));
        assert!(warned(&all(2..10)), "8 of 10");
        assert!(!warned(&all(3..10)), "7 of 10");
        // Too short a fix to tell a copy from the same idea.
        let short = tree(&[("src/a.rs", &all(0..4))]);
        assert_eq!(flagged(&base, &short, &short), vec![]);
    }
}
