//! `harness work ...`: the command line over [`super`].

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::{Kind, SCHEMA, Trial, load, prepare, rows, sheets, stats};

pub const HELP: &str = "usage: harness work <action> [options]

Real work, timed and graded: fixing ROMA's own bugs, and reviewing changes
whose defects are known. Compares models, or two versions of the agent
instructions, on speed and quality: docs/real-work.md. Runs code from the
repos and from agents: use a container or throwaway account.

  list                  the jobs, and what each is graded on
  prepare --arm NAME=DIR [--arm NAME=DIR] --to DIR --key FILE
                        a folder per trial, and one line for each: id, job, arm,
                        round. DIR holds the repos whose instructions the arm
                        reads; NAME=none gives it none
  sheets --key FILE --from DIR --to DIR
                        a page per job for a reader who doesn't know the arms;
                        the answers go beside it, as <job>.read
  grade --key FILE --from DIR --read DIR --read-by NAME
                        scores the trials and compares the arms
  show FILE [FILE]      a recorded result, or the second against the first

options:
  --trials N            with prepare: rounds, each with every job (default: 3)
  --jobs A,B            with prepare: only these jobs
  --seed N              with prepare: another order (default: 1)
  --repos DIR           folder holding the clones (default: beside this repo)
  --record NAME         with grade: save results/work/<date>-NAME.json; needs
                        --date, --runner, --run-by and --notes
";

#[derive(Default, Debug)]
pub struct Opts {
    action: String,
    args: Vec<String>,
    values: BTreeMap<String, String>,
    arms: Vec<(String, String)>,
}

const RECORD: [&str; 4] = ["--date", "--runner", "--run-by", "--notes"];

/// `Ok(None)` means help was asked for.
pub fn parse(args: &[String]) -> Result<Option<Opts>, String> {
    let mut o = Opts::default();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-h" | "--help" => return Ok(None),
            "--arm" => match it.next().and_then(|v| v.split_once('=')) {
                Some((n, d)) if !n.is_empty() && !d.is_empty() => {
                    if o.arms.iter().any(|x| x.0 == n) {
                        return Err(format!("two arms named {n}"));
                    }
                    o.arms.push((n.into(), d.into()));
                }
                _ => return Err("--arm needs NAME=DIR".into()),
            },
            _ if a.starts_with("--") => {
                let v = it.next().filter(|v| !v.trim().is_empty());
                let v = v.ok_or(format!("{a} needs a value"))?;
                if o.values.insert(a.clone(), v.clone()).is_some() {
                    return Err(format!("{a} is given twice"));
                }
            }
            _ if o.action.is_empty() => o.action = a.clone(),
            _ => o.args.push(a.clone()),
        }
    }
    let (needs, takes): (&[&str], &[&str]) = match o.action.as_str() {
        "list" | "show" => (&[], &[]),
        "prepare" => (
            &["--to", "--key"],
            &["--trials", "--jobs", "--seed", "--repos"],
        ),
        "sheets" => (&["--key", "--from", "--to"], &["--repos"]),
        "grade" => (
            &["--key", "--from", "--read", "--read-by"],
            &[
                "--repos", "--record", "--date", "--runner", "--run-by", "--notes",
            ],
        ),
        "" => return Err("an action is required: list, prepare, sheets, grade or show".into()),
        x => return Err(format!("no action `{x}`")),
    };
    let has = |k: &str| o.values.contains_key(k);
    if let Some(n) = needs.iter().find(|n| !has(n)) {
        return Err(format!("{} needs {n}", o.action));
    }
    let known = |k: &&String| !needs.contains(&k.as_str()) && !takes.contains(&k.as_str());
    if let Some(k) = o.values.keys().find(known) {
        return Err(format!("{} takes no {k}", o.action));
    }
    if (o.action == "prepare") == o.arms.is_empty() {
        return Err("prepare needs --arm, and nothing else takes it".into());
    }
    if let Some(k) = RECORD.iter().find(|k| has("--record") != has(k)) {
        return Err(format!("--record and {k} go together"));
    }
    match (o.action.as_str(), o.args.len()) {
        ("show", 1 | 2) => {}
        ("show", _) => return Err("show needs one or two result files".into()),
        (_, 0) => {}
        _ => return Err(format!("unrecognized argument: {}", o.args[0])),
    }
    Ok(Some(o))
}

fn json_file(path: &str) -> Result<Value, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    serde_json::from_str(&text).map_err(|e| format!("{path}: {e}"))
}

fn write(path: &Path, text: &str) -> Result<(), String> {
    let mut open = fs::OpenOptions::new();
    let file = open.write(true).create_new(true).open(path);
    file.and_then(|mut f| std::io::Write::write_all(&mut f, text.as_bytes()))
        .map_err(|e| format!("{}: {e}", path.display()))
}

fn pretty(v: &Value) -> Result<String, String> {
    Ok(serde_json::to_string_pretty(v).map_err(|e| e.to_string())? + "\n")
}

/// A result file's trials, its model and the prints of its jobs.
fn recorded(path: &str) -> Result<(Vec<Trial>, Value), String> {
    let v = json_file(path)?;
    let model = v["model"].as_str().unwrap_or("");
    if v["schema"] != SCHEMA || model.is_empty() {
        return Err(format!("{path}: not a {SCHEMA} record"));
    }
    let list = v["trials"].as_array().ok_or(format!("{path}: no trials"))?;
    let trials: Result<Vec<Trial>, String> =
        list.iter().map(|t| Trial::from_json(t, model)).collect();
    Ok((trials.map_err(|e| format!("{path}: {e}"))?, v))
}

impl Opts {
    fn get(&self, k: &str) -> &str {
        self.values.get(k).map_or("", |v| v)
    }

    fn number(&self, k: &str, default: u64) -> Result<u64, String> {
        let bad = |_| format!("{k} needs a number, not {}", self.get(k));
        self.values
            .get(k)
            .map_or(Ok(default), |v| v.parse().map_err(bad))
    }

    fn repos(&self, root: &Path) -> Result<PathBuf, String> {
        if self.values.contains_key("--repos") {
            return Ok(PathBuf::from(self.get("--repos")));
        }
        let root = fs::canonicalize(root).map_err(|e| format!("{}: {e}", root.display()))?;
        Ok(root.parent().unwrap_or(&root).to_path_buf())
    }

    /// `Ok(false)` exits 1; nothing here does.
    pub fn run(&self, root: &Path, out: &dyn Fn(&str)) -> Result<bool, String> {
        match self.action.as_str() {
            "list" => {
                for j in load(root)?.jobs {
                    let what = match &j.kind {
                        Kind::Fix(c) => format!("hidden tests: {} to fix", c.fixed.len()),
                        Kind::Review { known, .. } => format!("{} known defects", known.len()),
                    };
                    out(&format!("{:<32}{what}", j.id));
                }
            }
            "prepare" => {
                let (to, key) = (PathBuf::from(self.get("--to")), self.get("--key"));
                let key = Path::new(key);
                let err = |e| format!("{}: {e}", to.display());
                fs::create_dir_all(&to).map_err(err)?;
                if fs::read_dir(&to).map_err(err)?.next().is_some() {
                    return Err(format!("{} is not empty", to.display()));
                }
                let folder = key.parent().filter(|p| !p.as_os_str().is_empty());
                let folder = folder.unwrap_or(Path::new("."));
                let real = |p: &Path| {
                    let e = |e| format!("{}: {e}", p.display());
                    p.canonicalize().map_err(e)
                };
                if real(folder)?.starts_with(real(&to)?) {
                    return Err("keep the key outside --to: it says which arm is which".into());
                }
                if key.exists() {
                    return Err(format!("{}: already there", key.display()));
                }
                let only: Vec<String> = match self.values.get("--jobs") {
                    Some(t) => t.split(',').map(String::from).collect(),
                    None => Vec::new(),
                };
                let n = self.number("--trials", 3)? as usize;
                let seed = self.number("--seed", 1)?;
                let repos = self.repos(root)?;
                let made = prepare(root, &repos, &self.arms, n, &only, &to, seed)?;
                write(key, &pretty(&made)?)?;
                for (id, arm, job, round) in rows(&made)? {
                    out(&format!("{id}\t{job}\t{arm}\t{round}"));
                }
            }
            "sheets" => {
                let key = json_file(self.get("--key"))?;
                let from = Path::new(self.get("--from"));
                let to = Path::new(self.get("--to"));
                fs::create_dir_all(to).map_err(|e| format!("{}: {e}", to.display()))?;
                for (job, text) in sheets(root, &self.repos(root)?, &key, from)? {
                    let p = to.join(format!("{job}.md"));
                    write(&p, &text)?;
                    out(&format!("{}", p.display()));
                }
            }
            "grade" => self.grade(root, out)?,
            _ => self.show(out)?,
        }
        Ok(true)
    }

    fn grade(&self, root: &Path, out: &dyn Fn(&str)) -> Result<(), String> {
        let key = json_file(self.get("--key"))?;
        let from = Path::new(self.get("--from"));
        let read = Path::new(self.get("--read"));
        let by = self.get("--read-by");
        let trials = super::grade(root, &self.repos(root)?, &key, from, read, by)?;
        let (text, summary) = stats::report(&trials);
        out(&text);
        out(&stats::by_job(&trials));
        let mut models: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        for t in &trials {
            let models = models.entry(&t.arm).or_default();
            // An agent that never answered (no time) couldn't name its model.
            if t.seconds > 0.0 {
                models.insert(&t.model);
            }
        }
        for (arm, m) in &models {
            let m: Vec<&str> = m.iter().copied().collect();
            out(&format!("Model of {arm}: {}", m.join(", ")));
        }
        if !self.values.contains_key("--record") {
            return Ok(());
        }
        if let Some((arm, _)) = models.iter().find(|(_, m)| m.len() != 1 || m.contains("")) {
            return Err(format!(
                "the replies of `{arm}` name no model, or more than one: nothing recorded"
            ));
        }
        let dir = root.join("results/work");
        fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        // One file per arm: a later run compares with one of them.
        for (arm, m) in &models {
            let name = match models.len() {
                1 => format!("{}-{}.json", self.get("--date"), self.get("--record")),
                _ => format!("{}-{}-{arm}.json", self.get("--date"), self.get("--record")),
            };
            if name.contains(['/', '\\']) {
                return Err(format!("{name}: not a file name"));
            }
            let mine: Vec<&Trial> = trials.iter().filter(|t| t.arm == **arm).collect();
            let used: BTreeMap<&String, &Value> = mine
                .iter()
                .map(|t| (&t.job, &key["jobs"][&t.job]))
                .collect();
            let rows: Vec<Value> = mine.iter().map(|t| t.to_json()).collect();
            let record = json!({"schema": SCHEMA, "date": self.get("--date"),
                "model": m.iter().next(), "arm": arm, "instructions": key["arms"][*arm],
                "left_out": key["left_out"], "seed": key["seed"], "jobs": used,
                "harness_commit": crate::replay::cli::harness_commit(root),
                "runner": self.get("--runner"), "run_by": self.get("--run-by"),
                "read_by": by, "notes": self.get("--notes"),
                "summary": summary, "trials": rows});
            write(&dir.join(&name), &pretty(&record)?)?;
            out(&format!("Saved results/work/{name}"));
        }
        Ok(())
    }

    fn show(&self, out: &dyn Fn(&str)) -> Result<(), String> {
        let mut trials: Vec<Trial> = Vec::new();
        let mut first: Option<(Value, String)> = None;
        for path in &self.args {
            let (mut more, v) = recorded(path)?;
            if let Some((jobs, name)) = &first {
                if *jobs != v["jobs"] {
                    return Err("the two didn't do the same jobs, in the same version".into());
                }
                let arm = v["arm"].as_str().unwrap_or("second").to_string();
                let arm = if arm == *name {
                    format!("{arm}-2")
                } else {
                    arm
                };
                more.iter_mut().for_each(|t| t.arm.clone_from(&arm));
            } else {
                let arm = v["arm"].as_str().unwrap_or("first").to_string();
                more.iter_mut().for_each(|t| t.arm.clone_from(&arm));
                first = Some((v["jobs"].clone(), arm));
            }
            out(&format!(
                "{}: {}, {}, run by {}",
                more.first().map_or("", |t| t.arm.as_str()),
                v["model"].as_str().unwrap_or(""),
                v["date"].as_str().unwrap_or(""),
                v["runner"].as_str().unwrap_or("")
            ));
            trials.extend(more);
        }
        out("");
        out(&stats::report(&trials).0);
        out(&stats::by_job(&trials));
        if self.args.len() == 2 {
            out(
                "Run on different days: a slower machine or another set-up of the agents \
                 looks like a slower model.",
            );
        }
        Ok(())
    }
}
