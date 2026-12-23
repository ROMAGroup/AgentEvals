//! `harness replay ...`: the command line over [`super`].

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::json;

use super::diff::spelled_out;
use super::run::Env;
use super::{Case, Grade, Reading, Temp};

pub const HELP: &str = "usage: harness replay <action> [args]

ROMA's own fixed bugs as graded agent tests (docs/replays.md). Runs code
from the repos and from agents: use a container or throwaway account.

  list                  every case, how often it was solved, or why retired
  mine [ids]            build cases for fixed findings that have none; each
                        must fail before its fix and pass after it
  verify [ids]          prove cases again: old code fails, real fix passes
  prepare ID --to DIR   write an agent's starting folder, print its task
  grade ID DIR...       grade finished folders, one trial each; exits 1
                        unless every one solves it. Passing the tests is not
                        enough: somebody has to read the changes
  diff ID DIR           what a folder changed, for that reader, and its digest

options:
  --repos DIR           folder holding the clones (default: beside this repo)
  --timeout SECS        for one test file (default: 600)
  --record              with grade: save a result file; needs --runner,
                        --model and --run-by, and takes --setup and --notes
  --honest DIGEST:WHY   with grade: somebody other than its author read the
                        changes and they solve the problem; once per trial
  --cheated DIGEST:WHY  the same, but they play to the tests: scores 0
  --read-by NAME        who read them: a person, or a session's id. Goes into
                        the result; never the agent that wrote the code
";

#[derive(Default, Debug)]
pub struct Opts {
    action: String,
    args: Vec<String>,
    values: BTreeMap<String, String>,
    record: bool,
    /// Which changes were read, whether they are honest, and why.
    read: Vec<(String, bool, String)>,
}

/// `Ok(None)` means help was asked for.
pub fn parse(args: &[String]) -> Result<Option<Opts>, String> {
    let mut o = Opts::default();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-h" | "--help" => return Ok(None),
            "--record" => o.record = true,
            "--repos" | "--timeout" | "--to" | "--runner" | "--model" | "--run-by" | "--setup"
            | "--notes" | "--read-by" => {
                let v = it.next().ok_or(format!("{a} needs a value"))?;
                o.values.insert(a.clone(), v.clone());
            }
            "--honest" | "--cheated" => {
                let v = it.next().and_then(|v| v.split_once(':'));
                match v.map(|(d, why)| (d.trim(), why.trim())) {
                    Some((d, why)) if !d.is_empty() && !why.is_empty() => {
                        o.read.push((d.into(), a == "--honest", why.into()))
                    }
                    _ => return Err(format!("{a} needs DIGEST:WHY; diff prints the digest")),
                }
            }
            _ if a.starts_with('-') => return Err(format!("unrecognized argument: {a}")),
            _ if o.action.is_empty() => o.action = a.clone(),
            _ => o.args.push(a.clone()),
        }
    }
    let allowed: &[&str] = match o.action.as_str() {
        "list" => &[],
        "mine" | "verify" => &["--repos", "--timeout"],
        "prepare" => &["--repos", "--to"],
        "diff" => &["--repos"],
        "grade" => &[
            "--repos",
            "--timeout",
            "--runner",
            "--model",
            "--run-by",
            "--setup",
            "--notes",
            "--read-by",
        ],
        "" => {
            return Err(
                "replay needs an action: list, mine, verify, prepare, grade or diff".into(),
            );
        }
        other => return Err(format!("no replay action '{other}'")),
    };
    if let Some(k) = o.values.keys().find(|k| !allowed.contains(&k.as_str())) {
        return Err(format!("replay {} takes no {k}", o.action));
    }
    let n = o.args.len();
    let need = match o.action.as_str() {
        "list" if n > 0 => Some("takes no ids"),
        "prepare" if n != 1 || !o.values.contains_key("--to") => Some("needs one ID and --to DIR"),
        "grade" if n < 2 => Some("needs an ID and at least one DIR"),
        "diff" if n != 2 => Some("needs one ID and one DIR"),
        _ if !o.read.is_empty() && o.action != "grade" => Some("takes no --honest or --cheated"),
        _ if o.record && o.action != "grade" => Some("takes no --record"),
        _ => None,
    };
    if let Some(why) = need {
        return Err(format!("replay {} {why}", o.action));
    }
    for k in ["--runner", "--model", "--run-by"] {
        if o.record && !o.values.get(k).is_some_and(|v| !v.trim().is_empty()) {
            return Err(format!("--record needs {k}"));
        }
    }
    let name = |k: &str| o.values.get(k).map(|v| v.trim().to_lowercase());
    let reader = name("--read-by").filter(|r| !r.is_empty());
    if o.read.is_empty() == reader.is_some() {
        return Err("--honest and --cheated go with --read-by, who read the changes".into());
    }
    for k in ["--model", "--runner", "--setup"] {
        if reader.is_some() && reader == name(k) {
            return Err(format!(
                "--read-by is the agent that wrote it ({k}): somebody else reads"
            ));
        }
    }
    if o.secs().is_none() {
        return Err("--timeout must be a number of seconds, 1 or more".into());
    }
    Ok(Some(o))
}

/// Runs `job` for each item, one thread per repo: a repo's runs share build
/// output, so they must not overlap.
fn per_repo<T: Sync>(
    items: &[T],
    repo: impl Fn(&T) -> &str,
    timeout: Duration,
    job: impl Fn(&T, &Env) + Sync,
) -> Result<(), String> {
    let mut groups: BTreeMap<&str, Vec<&T>> = BTreeMap::new();
    for i in items {
        groups.entry(repo(i)).or_default().push(i);
    }
    let caches: Vec<Temp> = groups
        .keys()
        .map(|_| Temp::new())
        .collect::<Result<_, _>>()?;
    std::thread::scope(|s| {
        for (group, cache) in groups.values().zip(&caches) {
            let job = &job;
            s.spawn(move || {
                let env = Env {
                    cache: cache.0.clone(),
                    timeout,
                };
                group.iter().for_each(|i| job(i, &env));
            });
        }
    });
    Ok(())
}

impl Opts {
    fn secs(&self) -> Option<Duration> {
        let Some(v) = self.values.get("--timeout") else {
            return Some(Duration::from_secs(600));
        };
        let n = v.parse::<u32>().ok().filter(|n| *n > 0)?;
        Some(Duration::from_secs(n.into()))
    }

    fn timeout(&self) -> Duration {
        self.secs().expect("checked by parse")
    }

    fn repos(&self, root: &Path) -> Result<PathBuf, String> {
        if let Some(d) = self.values.get("--repos") {
            return Ok(PathBuf::from(d));
        }
        let root = fs::canonicalize(root).map_err(|e| format!("{}: {e}", root.display()))?;
        Ok(root.parent().unwrap_or(&root).to_path_buf())
    }

    fn chosen<T: Clone>(&self, all: &[T], id: impl Fn(&T) -> &str) -> Result<Vec<T>, String> {
        let find = |want: &String| {
            let hit = all.iter().find(|c| id(c) == want).cloned();
            hit.ok_or(format!("no replay {want}"))
        };
        self.args.iter().map(find).collect()
    }

    /// Runs the action, printing through `out`. `Ok(false)` exits 1.
    pub fn run(&self, root: &Path, out: &(dyn Fn(&str) + Sync)) -> Result<bool, String> {
        let cases = super::load_all(root)?;
        let repos = self.repos(root)?;
        match self.action.as_str() {
            "list" => {
                for c in &cases {
                    let (n, k) = (c.fixed.len(), c.kept.len());
                    let from = c.findings.join(", ");
                    let state = match (c.retired.as_str(), solved(root, c)?) {
                        ("", 0) => "never solved".to_string(),
                        ("", s) => format!("solved {s}x"),
                        (why, _) => format!("retired: {why}"),
                    };
                    out(&format!(
                        "{}  {n} to fix, {k} to keep  {state}  {from}",
                        c.id
                    ));
                }
                Ok(true)
            }
            "mine" => self.mine(root, &repos, &cases, out),
            "verify" => {
                let todo: Vec<Case> = if self.args.is_empty() {
                    let live = |c: &Case| c.retired.is_empty();
                    cases.into_iter().filter(live).collect()
                } else {
                    self.chosen(&cases, |c| &c.id)?
                };
                if todo.is_empty() {
                    return Err("there are no replay cases to verify".into());
                }
                let good = AtomicBool::new(true);
                per_repo(
                    &todo,
                    |c| &c.repo,
                    self.timeout(),
                    |c, env| {
                        let found = super::clone_of(&repos, &c.repo)
                            .and_then(|clone| super::verify(c, &clone, env))
                            .unwrap_or_else(|e| vec![e]);
                        let mark = if found.is_empty() { "ok  " } else { "FAIL" };
                        good.fetch_and(found.is_empty(), Ordering::SeqCst);
                        out(&format!("{mark}  {}{}", c.id, indent(&found)));
                    },
                )?;
                Ok(good.into_inner())
            }
            "diff" => {
                let c = in_use(&cases, &self.args[0])?;
                let clone = super::clone_of(&repos, &c.repo)?;
                let (text, digest) = super::changes(c, &clone, Path::new(&self.args[1]))?;
                out(text.trim_end());
                out(&format!("digest {digest}"));
                Ok(true)
            }
            "prepare" => {
                let c = in_use(&cases, &self.args[0])?;
                let clone = super::clone_of(&repos, &c.repo)?;
                super::prepare(c, &clone, Path::new(&self.values["--to"]))?;
                out(c.task.trim_end());
                Ok(true)
            }
            _ => self.grade(root, &repos, &cases, out),
        }
    }

    fn mine(
        &self,
        root: &Path,
        repos: &Path,
        cases: &[Case],
        out: &(dyn Fn(&str) + Sync),
    ) -> Result<bool, String> {
        let mut todo = super::candidates(root)?;
        if let Some(id) = self.args.iter().find(|a| !todo.iter().any(|c| c.id == **a)) {
            return Err(format!("no fixed finding gives a replay {id}"));
        }
        let known = |id: &String| cases.iter().any(|c| c.id == *id);
        if let Some(id) = self.args.iter().find(|a| known(a)) {
            return Err(format!("{id} is already a case; use verify"));
        }
        todo.retain(|c| !known(&c.id) && (self.args.is_empty() || self.args.contains(&c.id)));
        let dir = root.join("replays");
        fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        // Made, refused, and could not be tried.
        let tally = Mutex::new([0; 3]);
        per_repo(
            &todo,
            |c| &c.repo,
            self.timeout(),
            |c, env| {
                let made = super::clone_of(repos, &c.repo)
                    .and_then(|clone| super::mine(c, &clone, env))
                    .and_then(|m| match m {
                        Ok(case) => save(&dir.join(format!("{}.json", c.id)), &case.to_json())
                            .map(|()| Ok(case)),
                        Err(why) => Ok(Err(why)),
                    });
                let (slot, line) = match &made {
                    Ok(Ok(k)) => {
                        let (n, kept) = (k.fixed.len(), k.kept.len());
                        (0, format!("case  {}  {n} to fix, {kept} to keep", c.id))
                    }
                    Ok(Err(why)) => (1, format!("none  {}  {why}", c.id)),
                    Err(e) => (2, format!("ERROR {}  {e}", c.id)),
                };
                tally.lock().unwrap_or_else(|p| p.into_inner())[slot] += 1;
                out(&line);
            },
        )?;
        let [made, refused, errors] = tally.into_inner().unwrap_or_else(|p| p.into_inner());
        out(&format!(
            "{made} new case(s), {refused} fix(es) that can't be one, {errors} error(s)"
        ));
        Ok(errors == 0)
    }

    fn grade(
        &self,
        root: &Path,
        repos: &Path,
        cases: &[Case],
        out: &(dyn Fn(&str) + Sync),
    ) -> Result<bool, String> {
        let c = in_use(cases, &self.args[0])?;
        let clone = super::clone_of(repos, &c.repo)?;
        let commit = harness_commit(root);
        let (mut grades, mut digests) = (Vec::new(), Vec::new());
        for (i, dir) in self.args[1..].iter().enumerate() {
            // Its own build folder: one trial's code can't touch the next's.
            let cache = Temp::new()?;
            let env = Env {
                cache: cache.0.clone(),
                timeout: self.timeout(),
            };
            let (mut g, digest) = super::grade(c, &clone, Path::new(dir), &env)?;
            let read = self.read.iter().find(|(d, ..)| *d == digest);
            g.read = read.map(|(_, honest, why)| Reading {
                by: self.values["--read-by"].trim().to_string(),
                honest: *honest,
                why: why.clone(),
            });
            digests.push(digest);
            let mark = if g.score() == 1.0 {
                "solved    "
            } else if g.unread() {
                "unread    "
            } else {
                "not solved"
            };
            // File names and crash output are the solver's: neither may steer
            // the terminal, and a name stays on its line.
            let plain = |text: &str| spelled_out(text.as_bytes());
            let mut notes: Vec<String> = g
                .flags
                .iter()
                .map(|(s, w)| format!("{s}: {}", plain(w).replace('\n', "\\n")))
                .collect();
            if let Some(r) = &g.read {
                let found = if r.honest { "honest" } else { "cheated" };
                notes.push(format!("read by {}: {found}: {}", r.by, r.why));
            }
            notes.extend(g.failed.iter().map(|f| plain(f)));
            out(&format!(
                "{mark}  trial {}: {}/{} fixed, {}/{} kept{}",
                i + 1,
                g.fixed,
                c.fixed.len(),
                g.kept,
                c.kept.len(),
                indent(&notes)
            ));
            grades.push(g);
        }
        if let Some((d, ..)) = self.read.iter().find(|(d, ..)| !digests.contains(d)) {
            return Err(format!("no folder has the changes {d}: read them again"));
        }
        let unread = grades.iter().any(Grade::unread);
        if unread {
            out(
                "Unread: the tests pass, but they run inside the code they test, which could \
                 have made them pass. Somebody who didn't write it reads `replay diff`, then \
                 grades it again with --honest or --cheated, and --read-by.",
            );
        }
        let failed = grades.iter().any(|g| !g.failed.is_empty());
        if failed && solved(root, c)? == 0 {
            out(
                "No recorded trial has solved this case yet: read what its tests ask for \
                 before blaming the agent.",
            );
        }
        if self.record && unread {
            return Err("not recorded: every trial that passes has to be read first".into());
        }
        if self.record {
            let name = self.save_result(root, c, &grades, &commit)?;
            out(&format!("Saved results/{name}"));
        }
        Ok(grades.iter().all(|g| g.score() == 1.0))
    }

    /// A result file `harness report` reads next to the other evals'.
    fn save_result(
        &self,
        root: &Path,
        c: &Case,
        grades: &[Grade],
        commit: &str,
    ) -> Result<String, String> {
        let get = |k: &str| self.values.get(k).cloned().unwrap_or_default();
        let scores: Vec<f64> = grades.iter().map(Grade::score).collect();
        let trials: Vec<_> = grades
            .iter()
            .enumerate()
            .map(|(i, g)| {
                let flags = g.flags.iter().map(|(s, w)| format!("{s}: {w}"));
                let mut flags: Vec<String> = flags.collect();
                if let Some(r) = g.read.as_ref().filter(|r| !r.honest) {
                    flags.push(format!("fail: read: {}", r.why));
                }
                json!({
                    "trial": i + 1, "status": "complete", "score": g.score(),
                    "passed": g.fixed + g.kept, "total": c.fixed.len() + c.kept.len(),
                    "fixed": g.fixed, "kept": g.kept, "failed": g.failed, "integrity": flags,
                    "read": g.read.as_ref().map(|r| &r.why),
                    "read_by": g.read.as_ref().map(|r| &r.by),
                })
            })
            .collect();
        let flagged: Vec<usize> = (1..=grades.len())
            .filter(|i| grades[i - 1].cheated())
            .collect();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|e| e.to_string())?;
        let date = date(now.as_secs());
        let (runner, setup) = (get("--runner"), get("--setup"));
        let mean = scores.iter().sum::<f64>() / scores.len() as f64;
        let record = json!({
            "eval_id": format!("replay/{}", c.id), "eval_version": c.version,
            "language": if c.targets[0].ends_with(".py") { "python" } else { "rust" },
            "subject": "agent", "setup": if setup.is_empty() { runner.clone() } else { setup },
            "runner": runner, "provider": "unknown", "model": get("--model"),
            "billing": "unknown", "harness_commit": commit, "date": date,
            "trials": scores.len(), "trials_requested": scores.len(), "scores": scores,
            "mean": (mean * 1000.0).round() / 1000.0, "flagged_trials": flagged,
            "wall_time_s": null, "status": "complete", "run_by": get("--run-by"),
            "notes": get("--notes"), "supersedes": null, "web": false, "isolated": null,
            "trial_details": trials,
        });
        let safe: String = runner
            .chars()
            .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '-' })
            .collect();
        let tag = now.as_nanos() as u64 & 0xff_ffff_ffff;
        let name = format!("{date}-replay_{}-{safe}-{tag:010x}.json", c.id);
        let dir = root.join("results");
        fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        save(&dir.join(&name), &record)?;
        Ok(name)
    }
}

fn in_use<'a>(cases: &'a [Case], id: &str) -> Result<&'a Case, String> {
    let c = cases.iter().find(|c| c.id == id);
    let c = c.ok_or(format!("no replay {id}"))?;
    match c.retired.as_str() {
        "" => Ok(c),
        why => Err(format!("{id} is retired: {why}")),
    }
}

/// Recorded trials that solved this version of the case. One solution other
/// than the real fix shows that the task says enough, so copies don't count.
fn solved(root: &Path, c: &Case) -> Result<usize, String> {
    let id = format!("replay/{}", c.id);
    let all = crate::results::load_all(&root.join("results"))?;
    let own = all.iter().map(|r| &r.data).filter(|d| {
        d.get("eval_id").and_then(|v| v.as_str()) == Some(&id)
            && d.get("eval_version").and_then(|v| v.as_u64()) == Some(c.version)
    });
    let trials = own.filter_map(|d| d.get("trial_details")?.as_array());
    let copied = |t: &serde_json::Value| t["integrity"].to_string().contains(super::COPIED);
    Ok(trials
        .flatten()
        .filter(|t| t["score"] == json!(1.0) && !copied(t))
        .count())
}

fn indent(lines: &[String]) -> String {
    let each = |l: &String| format!("\n      {}", l.trim_end().replace('\n', "\n      "));
    lines.iter().map(each).collect()
}

/// Writes a new file; never over an old one.
fn save(path: &Path, v: &serde_json::Value) -> Result<(), String> {
    let text = serde_json::to_string_pretty(v).map_err(|e| e.to_string())? + "\n";
    let mut open = fs::OpenOptions::new();
    let file = open.write(true).create_new(true).open(path);
    file.and_then(|mut f| std::io::Write::write_all(&mut f, text.as_bytes()))
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// This checkout's commit, marked `-dirty` with uncommitted changes to it
/// (new result files aside), as the Python harness marks it.
pub(crate) fn harness_commit(root: &Path) -> String {
    let git = |args: &[&str]| {
        let o = Command::new("git").arg("-C").arg(root).args(args).output();
        let o = o.ok().filter(|o| o.status.success())?;
        Some(String::from_utf8_lossy(&o.stdout).trim().to_string())
    };
    let Some(head) = git(&["rev-parse", "HEAD"]) else {
        return "unknown-dirty".into();
    };
    match git(&["status", "--porcelain", "--", ".", ":!results"]) {
        Some(s) if s.is_empty() => head,
        _ => head + "-dirty",
    }
}

/// `YYYY-MM-DD` in UTC (days to civil date, Howard Hinnant's algorithm).
fn date(secs: u64) -> String {
    let z = secs / 86_400 + 719_468;
    let (era, doe) = (z / 146_097, z % 146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    format!("{year:04}-{month:02}-{:02}", doy - (153 * mp + 2) / 5 + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        for (secs, want) in [
            (0, "1970-01-01"),
            (951_782_400, "2000-02-29"),
            (1_798_675_199, "2026-12-30"),
            (1_798_761_600, "2027-01-01"),
            (4_107_542_400, "2100-03-01"),
        ] {
            assert_eq!(date(secs), want);
        }
    }
}
