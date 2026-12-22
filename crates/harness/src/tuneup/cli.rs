//! `harness tuneup ...`: the command line over [`super`].

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::{SCHEMA, SIGNS, inventory, kept, load_keep, pages, records, trial, written};

pub const HELP: &str = "usage: harness tuneup <action> [options]

Keeps ROMA's agent instructions suited to the model that reads them. The
steps, and when to run them: docs/model-upgrade.md.

  due --model ID        exits 1 if no tune-up is recorded for that model
  inventory --org DIR   every page that commands agents, its size, how many
                        links from an AGENTS.md, and lines worth a second look
  keep --org DIR        exits 1 if a decision in tuneup/keep.toml is no
                        longer written down; --lines shows where each is
  prepare --arm NAME=DIR --arm NAME=DIR --to DIR --key FILE
                        a folder per trial for agents to read; prints one line
                        per trial. DIR holds the repos; none=none is an arm
                        with no instructions
  grade --key FILE --from DIR
                        scores the replies in <trial>/reply and compares the
                        first two arms, `none` only if there is one other. Arms prepared apart: give --key and
                        --from once for each, the older first. Tool calls and
                        tokens come from <trial>/usage, if you write one:
                        tokens, tool calls and seconds, as three numbers

options:
  --trials N            with prepare: trials per task and arm (default: 5)
  --tasks A,B           with prepare: only these tasks
  --seed N              with prepare: another shuffle (default: 1)
  --lines               with inventory: line numbers of the signs
                        with keep: each decision's page, line and words
  --record NAME         with grade: save results/tuneup/<date>-NAME.json;
                        needs --date, --runner, --run-by and --notes
";

#[derive(Default, Debug)]
pub struct Opts {
    action: String,
    values: BTreeMap<String, String>,
    arms: Vec<(String, String)>,
    /// `--key` and `--from`, in the order given.
    keys: Vec<String>,
    froms: Vec<String>,
    lines: bool,
}

/// `Ok(None)` means help was asked for.
pub fn parse(args: &[String]) -> Result<Option<Opts>, String> {
    let mut o = Opts::default();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-h" | "--help" => return Ok(None),
            "--lines" => o.lines = true,
            "--arm" => match it.next().and_then(|v| v.split_once('=')) {
                Some((n, d)) if !n.is_empty() && !d.is_empty() => {
                    if o.arms.iter().any(|x| x.0 == n) {
                        return Err(format!("two arms named {n}"));
                    }
                    if (n == "none") != (d == "none") {
                        return Err("the arm without instructions is none=none".into());
                    }
                    o.arms.push((n.into(), d.into()));
                }
                _ => return Err("--arm needs NAME=DIR".into()),
            },
            "--model" | "--org" | "--to" | "--key" | "--from" | "--trials" | "--tasks"
            | "--seed" | "--record" | "--date" | "--runner" | "--run-by" | "--notes" => {
                let v = it.next().filter(|v| !v.trim().is_empty());
                let v = v.ok_or(format!("{a} needs a value"))?;
                match a.as_str() {
                    "--key" => o.keys.push(v.clone()),
                    "--from" => o.froms.push(v.clone()),
                    _ if o.values.contains_key(a) => return Err(format!("{a} is given twice")),
                    _ => {}
                }
                o.values.insert(a.clone(), v.clone());
            }
            _ if a.starts_with('-') => return Err(format!("unrecognized argument: {a}")),
            _ if o.action.is_empty() => o.action = a.clone(),
            _ => return Err(format!("unrecognized argument: {a}")),
        }
    }
    let (needs, takes): (&[&str], &[&str]) = match o.action.as_str() {
        "due" => (&["--model"], &[]),
        "inventory" | "keep" => (&["--org"], &[]),
        "prepare" => (&["--to", "--key"], &["--trials", "--tasks", "--seed"]),
        "grade" if o.values.contains_key("--record") => (
            &[
                "--key", "--from", "--record", "--date", "--runner", "--run-by", "--notes",
            ],
            &[],
        ),
        "grade" => (&["--key", "--from"], &[]),
        "" => return Err("an action is required: due, inventory, keep, prepare or grade".into()),
        x => return Err(format!("no action `{x}`")),
    };
    if let Some(n) = needs.iter().find(|n| !o.values.contains_key(**n)) {
        return Err(format!("{} needs {n}", o.action));
    }
    if let Some(k) = o
        .values
        .keys()
        .find(|k| !needs.contains(&k.as_str()) && !takes.contains(&k.as_str()))
    {
        return Err(format!("{} takes no {k}", o.action));
    }
    if (o.action == "prepare") == o.arms.is_empty() {
        return Err("prepare needs --arm, and nothing else takes it".into());
    }
    if o.action == "grade" && o.keys.len() != o.froms.len() {
        return Err("grade needs one --from for each --key".into());
    }
    if o.action == "prepare" && o.keys.len() > 1 {
        return Err("prepare takes one --key".into());
    }
    if o.lines && !["inventory", "keep"].contains(&o.action.as_str()) {
        return Err(format!("{} takes no --lines", o.action));
    }
    Ok(Some(o))
}

fn write(path: &Path, v: &Value) -> Result<(), String> {
    let text = serde_json::to_string_pretty(v).map_err(|e| e.to_string())?;
    fs::write(path, text + "\n").map_err(|e| format!("{}: {e}", path.display()))
}

impl Opts {
    fn get(&self, k: &str) -> &str {
        self.values.get(k).map_or("", |v| v)
    }

    fn number(&self, k: &str, default: u64) -> Result<u64, String> {
        match self.values.get(k) {
            None => Ok(default),
            Some(v) => v
                .parse()
                .map_err(|_| format!("{k} needs a number, not {v}")),
        }
    }

    /// `Ok(false)` exits 1: something needs doing.
    pub fn run(&self, root: &Path, out: &dyn Fn(&str)) -> Result<bool, String> {
        match self.action.as_str() {
            "due" => {
                let model = self.get("--model");
                let all = records(root)?;
                if let Some((date, file, _)) = all.iter().rev().find(|r| r.2 == model) {
                    out(&format!(
                        "Not due: tuned for {model} on {date} (results/tuneup/{file})."
                    ));
                    return Ok(true);
                }
                let last = all
                    .last()
                    .map_or("There is no tune-up yet.".to_string(), |r| {
                        format!("The last one was for {} on {}.", r.2, r.0)
                    });
                out(&format!(
                    "DUE: no tune-up is recorded for {model}. {last}\n\
                     Follow docs/model-upgrade.md."
                ));
                Ok(false)
            }
            "inventory" => {
                self.inventory(out)?;
                Ok(true)
            }
            "keep" => {
                let keep = load_keep(root)?;
                let mut bad = trial::unmatched(&keep, &trial::load(root)?.1);
                let pages = pages(Path::new(self.get("--org")))?;
                bad.extend(kept(&pages, &keep));
                for k in keep.iter().filter(|_| self.lines) {
                    out(&format!("{}: {}", k.id, k.rule));
                    for (at, text) in written(&pages, k).concat() {
                        out(&format!("  {at}  {text}"));
                    }
                }
                out(&if bad.is_empty() {
                    format!("OK: all {} decisions are still written down", keep.len())
                } else {
                    bad.join("\n")
                });
                Ok(bad.is_empty())
            }
            "prepare" => {
                let to = PathBuf::from(self.get("--to"));
                let key = PathBuf::from(self.get("--key"));
                if key.exists() {
                    return Err(format!("{}: already there", key.display()));
                }
                let folder = key.parent().filter(|p| !p.as_os_str().is_empty());
                let real = |p: &Path| {
                    p.canonicalize()
                        .map_err(|e| format!("{}: {e}", p.display()))
                };
                let err = |e| format!("{}: {e}", to.display());
                fs::create_dir_all(&to).map_err(err)?;
                if fs::read_dir(&to).map_err(err)?.next().is_some() {
                    return Err(format!(
                        "{}: not empty. New instructions over old trials would be \
                         graded by the old replies",
                        to.display()
                    ));
                }
                if real(folder.unwrap_or(Path::new(".")))?.starts_with(real(&to)?) {
                    return Err("keep the key outside --to: it holds the answers".into());
                }
                let only: Vec<String> = match self.values.get("--tasks") {
                    Some(t) => t.split(',').map(String::from).collect(),
                    None => Vec::new(),
                };
                let n = self.number("--trials", 5)?;
                let seed = self.number("--seed", 1)?;
                let made = trial::prepare(root, &self.arms, n as usize, &only, &to, seed)?;
                write(&key, &made)?;
                for r in made["trials"].as_array().into_iter().flatten() {
                    let get = |k: &str| r[k].as_str().unwrap_or("");
                    out(&format!(
                        "{}\t{}\t{}\t{}",
                        get("id"),
                        get("task"),
                        get("arm"),
                        r["round"]
                    ));
                }
                Ok(true)
            }
            _ => self.grade(root, out),
        }
    }

    fn inventory(&self, out: &dyn Fn(&str)) -> Result<(), String> {
        let pages = pages(Path::new(self.get("--org")))?;
        let all = inventory(&pages);
        let mut names: Vec<&str> = SIGNS.iter().map(|s| s.0).collect();
        names.push("repeated");
        let mut head = format!("{:>5} {:>7}", "links", "bytes");
        for n in &names {
            head += &format!(" {n:>8}");
        }
        out(&format!("{head}  page"));
        for p in &all {
            let mut line = format!("{:>5} {:>7}", p.hops, p.bytes);
            for s in &p.signs {
                line += &format!(" {:>8}", s.len());
            }
            out(&format!("{line}  {}", p.path));
            if self.lines {
                for (n, s) in names.iter().zip(&p.signs).filter(|(_, s)| !s.is_empty()) {
                    let l: Vec<String> = s.iter().map(ToString::to_string).collect();
                    out(&format!("{:>14}{n}: {}", "", l.join(", ")));
                }
            }
        }
        let sum = |f: fn(usize) -> bool| {
            let of: Vec<usize> = all.iter().filter(|p| f(p.hops)).map(|p| p.bytes).collect();
            format!("{} pages, {} bytes", of.len(), of.iter().sum::<usize>())
        };
        out(&format!(
            "\nLoaded in every session of their repo: {}",
            sum(|h| h == 0)
        ));
        out(&format!("Linked from those directly: {}", sum(|h| h == 1)));
        out(&format!("Further away: {}", sum(|h| h > 1)));
        Ok(())
    }

    fn grade(&self, root: &Path, out: &dyn Fn(&str)) -> Result<bool, String> {
        let (_, situations) = trial::load(root)?;
        let mut trials: Vec<trial::Trial> = Vec::new();
        let mut arms = serde_json::Map::new();
        for (file, from) in self.keys.iter().zip(&self.froms) {
            let key = fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
            let key: Value = serde_json::from_str(&key).map_err(|e| format!("{file}: {e}"))?;
            let more =
                trial::grade(root, &key, Path::new(from)).map_err(|e| format!("{file}: {e}"))?;
            for (arm, source) in key["arms"].as_object().into_iter().flatten() {
                let mut source = source.clone();
                source["seed"] = key["seed"].clone();
                if arms.insert(arm.clone(), source).is_some() {
                    return Err(format!("{file}: an arm `{arm}` is in another key too"));
                }
            }
            trials.extend(more);
        }
        let (text, summary) = trial::report(&trials, &situations);
        out(&text);
        let mut models: Vec<&str> = trials.iter().map(|t| t.model.as_str()).collect();
        models.sort_unstable();
        models.dedup();
        out(&format!("\nModel: {}", models.join(", ")));
        if !self.values.contains_key("--record") {
            return Ok(true);
        }
        let [model] = models[..] else {
            return Err("trials of different models don't compare: nothing recorded".into());
        };
        if model.is_empty() {
            return Err("the replies name no model: nothing recorded".into());
        }
        let name = format!("{}-{}.json", self.get("--date"), self.get("--record"));
        let dir = root.join("results/tuneup");
        let path = dir.join(&name);
        if path.exists() || name.contains(['/', '\\']) {
            return Err(format!("{name}: already there, or not a file name"));
        }
        let rows: Vec<Value> = trials
            .iter()
            .map(|t| {
                json!({"id": t.id, "arm": t.arm, "task": t.task, "asks": t.asks,
                    "start_pages": t.start_files, "start_bytes": t.start_bytes,
                    "usage": t.usage,
                    "picks": t.picks.iter().map(|(s, p, page)|
                        json!({"situation": s, "option": p, "page": page})).collect::<Vec<_>>()})
            })
            .collect();
        fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        write(
            &path,
            &json!({"schema": SCHEMA, "date": self.get("--date"), "model": model,
                "runner": self.get("--runner"), "run_by": self.get("--run-by"),
                "notes": self.get("--notes"), "situations": trial::version(root)?,
                "arms": arms, "summary": summary, "trials": rows}),
        )?;
        out(&format!("Saved results/tuneup/{name}"));
        Ok(true)
    }
}
