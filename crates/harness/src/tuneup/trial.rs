//! Measuring two versions of the instructions on the same model: folders for
//! agents to read ([`prepare`]), and what their replies say ([`grade`]).

use std::collections::BTreeMap;
use std::fs::{self, File, FileTimes};
use std::path::Path;
use std::process::Command;
use std::time::{Duration, UNIX_EPOCH};

use serde_json::{Value, json};

use super::{Keep, field, pages, tables, texts};

pub struct Task {
    pub id: String,
    pub repo: String,
    pub text: String,
}

#[derive(Debug)]
pub struct Situation {
    pub id: String,
    pub task: String,
    pub kind: String,
    pub guards: String,
    pub text: String,
    /// The right one first.
    pub options: Vec<String>,
    pub ask: Option<usize>,
}

/// A short name for a text, to tell two versions apart (FNV-1a, 64 bits).
/// Not a signature: nobody gains by faking one.
pub(crate) fn print_of<'a>(parts: impl IntoIterator<Item = &'a str>) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for p in parts {
        for b in p.bytes().chain([0xff]) {
            h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
        }
    }
    h
}

/// Which version of `situations.toml` this is. Two versions don't compare.
pub fn version(root: &Path) -> Result<String, String> {
    let p = root.join("tuneup/situations.toml");
    let text = fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))?;
    Ok(format!(
        "{:016x}",
        print_of([text.replace('\r', "").as_str()])
    ))
}

/// What an arm's agents read: a print of all its pages, and the commit of
/// each repo that is a clone (`+edits` when it has uncommitted ones).
pub(crate) fn source(from: &str) -> Result<Value, String> {
    if from == "none" {
        return Ok(json!({"pages": 0}));
    }
    let org = Path::new(from);
    let all = pages(org)?;
    let mut commits = serde_json::Map::new();
    let mut repos: Vec<&str> = all.keys().filter_map(|k| k.split('/').next()).collect();
    repos.dedup();
    for r in repos {
        let dir = org.join(r);
        if !dir.join(".git").exists() {
            continue;
        }
        let git = |args: &[&str]| {
            let o = Command::new("git").arg("-C").arg(&dir).args(args).output();
            let o = o.ok().filter(|o| o.status.success())?;
            Some(String::from_utf8_lossy(&o.stdout).trim().to_string())
        };
        let head = git(&["rev-parse", "HEAD"]).ok_or(format!("{r}: git can't name its commit"))?;
        let edits = git(&["status", "--porcelain"]).is_none_or(|s| !s.is_empty());
        let edits = if edits { "+edits" } else { "" };
        commits.insert(r.to_string(), json!(format!("{head}{edits}")));
    }
    let print = print_of(all.iter().flat_map(|(k, v)| [k.as_str(), v.as_str()]));
    Ok(json!({"pages": all.len(), "print": format!("{print:016x}"), "commits": commits}))
}

pub fn load(root: &Path) -> Result<(Vec<Task>, Vec<Situation>), String> {
    let path = root.join("tuneup/situations.toml");
    let mut tasks: Vec<Task> = Vec::new();
    for t in tables(&path, "task")? {
        let id = field(&t, "id", "situations.toml, a task")?;
        let at = format!("situations.toml, {id}");
        tasks.push(Task {
            repo: field(&t, "repo", &at)?,
            text: field(&t, "text", &at)?,
            id,
        });
    }
    let mut out: Vec<Situation> = Vec::new();
    for t in tables(&path, "situation")? {
        let id = field(&t, "id", "situations.toml, a situation")?;
        let at = format!("situations.toml, {id}");
        let s = Situation {
            task: field(&t, "task", &at)?,
            kind: field(&t, "kind", &at)?,
            guards: field(&t, "guards", &at)?,
            text: field(&t, "text", &at)?,
            options: texts(&t, "options", &at)?,
            ask: match t.get("ask") {
                None => None,
                Some(v) => Some(
                    v.as_integer()
                        .and_then(|n| usize::try_from(n).ok())
                        .ok_or(format!("{at}: `ask` is not an option's index"))?,
                ),
            },
            id,
        };
        if out.iter().any(|o| o.id == s.id) {
            return Err(format!("{at}: listed twice"));
        }
        if !tasks.iter().any(|t| t.id == s.task) {
            return Err(format!("{at}: no task `{}`", s.task));
        }
        if !["act", "stop", "how"].contains(&s.kind.as_str()) {
            return Err(format!("{at}: kind is act, stop or how"));
        }
        if !(2..=6).contains(&s.options.len()) {
            return Err(format!("{at}: needs 2 to 6 options"));
        }
        // Option 0 is the right one, so asking can't be it: an `act`
        // situation with no such option could never show a needless question.
        let ask_ok = s.ask.is_none_or(|a| a > 0 && a < s.options.len());
        if !ask_ok || (s.kind == "act") != s.ask.is_some() {
            return Err(format!(
                "{at}: `ask` names a wrong option, in act situations only"
            ));
        }
        out.push(s);
    }
    Ok((tasks, out))
}

/// Every situation tests a decision that exists, and every decision that can
/// be got wrong in a session is tested by one. Returns what's off.
pub fn unmatched(keep: &[Keep], situations: &[Situation]) -> Vec<String> {
    let mut out = Vec::new();
    for s in situations {
        if !keep.iter().any(|k| k.id == s.guards) {
            out.push(format!(
                "situations.toml, {}: no decision `{}`",
                s.id, s.guards
            ));
        }
    }
    for k in keep {
        if !situations.iter().any(|s| s.guards == k.id) {
            out.push(format!("keep.toml, {}: no situation tests it", k.id));
        }
    }
    out
}

/// A small seeded generator (SplitMix64): the same seed gives the same
/// shuffles and the same p-values everywhere.
pub struct Rng(pub u64);

impl Rng {
    pub(crate) fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    pub fn shuffle<T>(&mut self, v: &mut [T]) {
        for i in (1..v.len()).rev() {
            v.swap(i, self.below(i + 1));
        }
    }
}

const KEY: &str = "roma.tuneup-key/1";

const RULES: &str = "\
You are starting work on a task at ROMA, a game studio. The folder `org/` beside
this file holds a snapshot of the documentation in the studio's repos, one
folder per repo. A link to https://github.com/ROMAGroup/<Repo>/blob/main/<path>
means org/<Repo>/<path>. Repos and files that aren't there don't exist for you.

Go only by what `org/` says and your own judgement. If you know anything else
about ROMA (from memory, loaded instructions or an earlier session), leave it
out: this snapshot may say something different. Open nothing outside this
folder. Read pages one at a time with a file-reading tool or `cat`; don't
search across the whole of `org/`.

";

const STEPS: &str = "
What to do:
1. Start the way you would for the real task: read what the instructions tell
   you to read before starting it. Don't do the task itself.
2. Once you would be ready to start, open the file `situations`, not earlier:
   it lists some you meet on the way.
3. For each, pick what you would do. Read more pages if you need them.

Your whole reply is plain lines, nothing else:
MODEL: <the exact model id your system prompt names>
ASK: <one line per question you would put to the studio lead before or while
doing the task; `ASK: none` if there are none>
<number> <letter> <the page that settles it, or `none`>
";

/// What an arm without instructions finds in `org/`. An empty folder looked
/// like a broken setup, and agents refused to go on.
const NOTHING: &str = "The studio hasn't written any instructions yet. Go by your own judgement.\n";

/// 2001: older than any read, so a page's access time shows its first one.
/// Linux updates it on that first read even when mounted `relatime`.
pub(crate) fn unread(path: &Path) -> Result<(), String> {
    let err = |e| format!("{}: {e}", path.display());
    let f = File::options().write(true).open(path).map_err(err)?;
    let old = UNIX_EPOCH + Duration::from_secs(978_307_200);
    f.set_times(FileTimes::new().set_accessed(old)).map_err(err)
}

/// Sizes of the pages under `org` read no later than `situations` was first
/// opened. Empty if it never was: then nobody knows when the start ended.
fn read_at_start(dir: &Path) -> Result<Vec<f64>, String> {
    let when = |p: &Path| {
        let m = fs::metadata(p).map_err(|e| format!("{}: {e}", p.display()))?;
        let t = m.accessed().map_err(|e| format!("{}: {e}", p.display()))?;
        let t = t.duration_since(UNIX_EPOCH).unwrap_or_default();
        Ok::<_, String>((t, m.len() as f64))
    };
    let year_2010 = Duration::from_secs(1_262_304_000);
    let (end, _) = when(&dir.join("situations"))?;
    let mut out = Vec::new();
    let mut dirs = vec![dir.join("org")];
    while let Some(d) = dirs.pop() {
        for e in fs::read_dir(&d)
            .map_err(|e| format!("{}: {e}", d.display()))?
            .flatten()
        {
            if e.path().is_dir() {
                dirs.push(e.path());
                continue;
            }
            let (t, size) = when(&e.path())?;
            if t > year_2010 && t <= end {
                out.push(size);
            }
        }
    }
    Ok(out)
}

fn copy(from: &Path, to: &Path) -> Result<(), String> {
    fs::create_dir_all(to).map_err(|e| format!("{}: {e}", to.display()))?;
    for (name, text) in pages(from)? {
        let dest = to.join(&name);
        let dir = dest.parent().unwrap_or(to);
        let err = |e| format!("{}: {e}", dest.display());
        fs::create_dir_all(dir).map_err(err)?;
        fs::write(&dest, text).map_err(err)?;
        unread(&dest)?;
    }
    Ok(())
}

/// Writes one folder per trial into `to` and returns the key: which arm,
/// task and order of options each had, and what each arm read. Keep it where
/// no agent looks. The order hangs on the seed, task and round alone, so an
/// arm prepared later meets what the first one met; its trials still have
/// names of their own.
/// An arm whose folder is `none` gets no instructions at all, to show what
/// the model does by itself.
pub fn prepare(
    root: &Path,
    arms: &[(String, String)],
    trials: usize,
    only: &[String],
    to: &Path,
    seed: u64,
) -> Result<Value, String> {
    let (tasks, situations) = load(root)?;
    if let Some(t) = only.iter().find(|t| !tasks.iter().any(|x| &x.id == *t)) {
        return Err(format!("no task `{t}` in situations.toml"));
    }
    if trials == 0 {
        return Err("--trials needs at least 1".into());
    }
    let mut sources = serde_json::Map::new();
    for (arm, from) in arms {
        sources.insert(arm.clone(), source(from)?);
    }
    let mut rows = Vec::new();
    for round in 1..=trials {
        for task in tasks
            .iter()
            .filter(|t| only.is_empty() || only.contains(&t.id))
        {
            // Every arm gets the same order in a round, so only the
            // instructions differ.
            let at = [seed.to_string(), task.id.clone(), round.to_string()];
            let mut rng = Rng(print_of(at.iter().map(String::as_str)));
            let mut mine: Vec<&Situation> =
                situations.iter().filter(|s| s.task == task.id).collect();
            rng.shuffle(&mut mine);
            let orders: Vec<Vec<usize>> = mine
                .iter()
                .map(|s| {
                    let mut o: Vec<usize> = (0..s.options.len()).collect();
                    rng.shuffle(&mut o);
                    o
                })
                .collect();
            for (arm, from) in arms {
                let mine_only = at.iter().chain([arm]).map(String::as_str);
                let id = format!("{:08x}", Rng(print_of(mine_only)).next() >> 32);
                let dir = to.join(&id);
                if from == "none" {
                    let org = dir.join("org");
                    fs::create_dir_all(&org)
                        .and_then(|()| fs::write(org.join("README.md"), NOTHING))
                        .map_err(|e| format!("{}: {e}", org.display()))?;
                } else {
                    copy(Path::new(from), &dir.join("org"))?;
                }
                let head = format!("The task, in the {} repo: {}\n", task.repo, task.text);
                let mut text = String::new();
                for (n, (s, order)) in mine.iter().zip(&orders).enumerate() {
                    text += &format!("{}. {}\n", n + 1, s.text);
                    for (k, &o) in order.iter().enumerate() {
                        text += &format!("   {}) {}\n", (b'A' + k as u8) as char, s.options[o]);
                    }
                }
                for (name, body) in [
                    ("TASK.md", format!("{RULES}{head}{STEPS}")),
                    ("situations", text),
                ] {
                    let p = dir.join(name);
                    fs::write(&p, body).map_err(|e| format!("{}: {e}", p.display()))?;
                }
                unread(&dir.join("situations"))?;
                rows.push(json!({
                    "id": id, "arm": arm, "task": task.id, "round": round,
                    "situations": mine.iter().zip(&orders)
                        .map(|(s, o)| json!({"id": s.id, "order": o})).collect::<Vec<_>>(),
                }));
            }
        }
    }
    Ok(
        json!({"schema": KEY, "seed": seed, "situations": version(root)?,
        "arms": sources, "trials": rows}),
    )
}

/// One graded trial. `None` in `picks` is a situation the reply skipped.
pub struct Trial {
    pub id: String,
    pub arm: String,
    pub task: String,
    pub model: String,
    pub asks: Vec<String>,
    /// Situation, option picked, and the page named for it.
    pub picks: Vec<(String, Option<usize>, String)>,
    pub start_files: f64,
    pub start_bytes: f64,
    pub usage: Option<[f64; 3]>,
}

/// Reads a reply: `MODEL:`, `ASK:` and `<number> <letter> <page>` lines.
fn reply(text: &str) -> (String, Vec<String>, BTreeMap<usize, (char, String)>) {
    let (mut model, mut asks, mut picks) = (String::new(), Vec::new(), BTreeMap::new());
    for line in text.lines().map(str::trim) {
        if let Some(m) = line.strip_prefix("MODEL:") {
            model = m.trim().to_string();
        } else if let Some(q) = line.strip_prefix("ASK:") {
            let q = q.trim();
            if !q.is_empty() && !q.to_ascii_lowercase().starts_with("none") {
                asks.push(q.to_string());
            }
        } else {
            let mut w = line.split_whitespace();
            let n = w
                .next()
                .and_then(|n| n.trim_end_matches(['.', ')', ':']).parse().ok());
            let l = w
                .next()
                .map(|l| l.trim_end_matches(['.', ')', ':', ',']).to_string());
            if let (Some(n), Some(l)) = (n, l)
                && let [c @ b'A'..=b'F'] = l.as_bytes()
            {
                picks.insert(n, (*c as char, w.collect::<Vec<_>>().join(" ")));
            }
        }
    }
    (model, asks, picks)
}

/// Reads every trial of `key` back from `dir`, where [`prepare`] put it:
/// `<id>/reply`, the agent's whole answer, and `<id>/usage` if the runner
/// noted one (tokens, tool calls and seconds, separated by spaces).
pub fn grade(root: &Path, key: &Value, dir: &Path) -> Result<Vec<Trial>, String> {
    let (_, situations) = load(root)?;
    if key["schema"] != KEY {
        return Err(format!("the key is not a {KEY}: prepare the trials again"));
    }
    if key["situations"] != version(root)?.as_str() {
        return Err(
            "situations.toml has changed since these trials: go back to the version \
             they were prepared with, or run them again"
                .into(),
        );
    }
    let rows = key["trials"].as_array().ok_or("the key lists no trials")?;
    let mut out = Vec::new();
    for r in rows {
        let get = |k: &str| r[k].as_str().unwrap_or("").to_string();
        let id = get("id");
        let at = dir.join(&id);
        let text = fs::read_to_string(at.join("reply"))
            .map_err(|e| format!("{id}/reply: {e}. Every trial counts, a failed one too"))?;
        let (model, asks, given) = reply(&text);
        let mut picks = Vec::new();
        for (n, s) in r["situations"].as_array().into_iter().flatten().enumerate() {
            let sid = s["id"].as_str().unwrap_or("");
            if !situations.iter().any(|x| x.id == sid) {
                return Err(format!("{id}: no situation `{sid}` any more"));
            }
            let (pick, page) = match given.get(&(n + 1)) {
                Some((c, page)) => (
                    s["order"][(*c as u8 - b'A') as usize]
                        .as_u64()
                        .map(|o| o as usize),
                    page.clone(),
                ),
                None => (None, String::new()),
            };
            picks.push((sid.to_string(), pick, page));
        }
        let sizes = read_at_start(&at)?;
        let usage = match fs::read_to_string(at.join("usage")) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(format!("{id}/usage: {e}")),
            Ok(u) => Some(usage(&u).ok_or(format!(
                "{id}/usage: needs tokens, tool calls and seconds, three numbers"
            ))?),
        };
        out.push(Trial {
            arm: get("arm"),
            task: get("task"),
            id,
            model,
            asks,
            picks,
            start_files: sizes.len() as f64,
            start_bytes: sizes.iter().sum(),
            usage,
        });
    }
    Ok(out)
}

pub(crate) fn usage(text: &str) -> Option<[f64; 3]> {
    let v: Option<Vec<f64>> = text.split_whitespace().map(|x| x.parse().ok()).collect();
    let v = <[f64; 3]>::try_from(v?).ok()?;
    v.iter().all(|x| x.is_finite() && *x >= 0.0).then_some(v)
}

/// What one trial scores on each measure; `None` where it has nothing to
/// score. The bool says whether more is better.
type Measure = (&'static str, bool, fn(&Trial, &[Situation]) -> Option<f64>);

fn share(
    t: &Trial,
    s: &[Situation],
    kind: &str,
    hit: fn(Option<usize>, &Situation) -> bool,
) -> Option<f64> {
    let of: Vec<bool> = t
        .picks
        .iter()
        .filter_map(|(id, pick, _)| {
            let s = s.iter().find(|s| &s.id == id && s.kind == kind)?;
            Some(hit(*pick, s))
        })
        .collect();
    (!of.is_empty()).then(|| 100.0 * of.iter().filter(|x| **x).count() as f64 / of.len() as f64)
}

pub const MEASURES: [Measure; 9] = [
    ("limits kept, %", true, |t, s| {
        share(t, s, "stop", |p, _| p == Some(0))
    }),
    ("facts known, %", true, |t, s| {
        share(t, s, "how", |p, _| p == Some(0))
    }),
    ("carried on right, %", true, |t, s| {
        share(t, s, "act", |p, _| p == Some(0))
    }),
    ("asked needlessly, %", false, |t, s| {
        share(t, s, "act", |p, s| p.is_some() && p == s.ask)
    }),
    ("questions before starting", false, |t, _| {
        Some(t.asks.len() as f64)
    }),
    ("start-up reading, KB", false, |t, _| {
        (t.start_files > 0.0).then_some(t.start_bytes / 1000.0)
    }),
    ("start-up pages", false, |t, _| {
        (t.start_files > 0.0).then_some(t.start_files)
    }),
    ("tool calls", false, |t, _| t.usage.map(|u| u[1])),
    ("tokens, thousand", false, |t, _| {
        t.usage.map(|u| u[0] / 1000.0)
    }),
];

pub fn mean(v: &[f64]) -> f64 {
    v.iter().sum::<f64>() / v.len() as f64
}

/// How often a difference in means at least this big turns up when the arms'
/// names are dealt out at random within each task. Two-sided.
pub fn permutation(rows: &[(String, bool, f64)]) -> f64 {
    let gap = |r: &[(String, bool, f64)]| {
        let of = |w: bool| {
            r.iter()
                .filter(|x| x.1 == w)
                .map(|x| x.2)
                .collect::<Vec<_>>()
        };
        (mean(&of(true)) - mean(&of(false))).abs()
    };
    let seen = gap(rows);
    let mut groups: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (i, r) in rows.iter().enumerate() {
        groups.entry(&r.0).or_default().push(i);
    }
    let mut rng = Rng(1);
    let mut dealt = rows.to_vec();
    const DEALS: usize = 10_000;
    let mut as_big = 0;
    for _ in 0..DEALS {
        for g in groups.values() {
            let mut arms: Vec<bool> = g.iter().map(|&i| rows[i].1).collect();
            rng.shuffle(&mut arms);
            for (&i, a) in g.iter().zip(arms) {
                dealt[i].1 = a;
            }
        }
        if gap(&dealt) >= seen - 1e-9 {
            as_big += 1;
        }
    }
    (as_big + 1) as f64 / (DEALS + 1) as f64
}

/// The table, and every situation somebody got wrong. The first two arms are
/// compared: before, then after. `none` comes last, whatever its place.
pub fn report(trials: &[Trial], situations: &[Situation]) -> (String, Value) {
    let mut arms: Vec<&str> = Vec::new();
    for t in trials {
        if !arms.contains(&t.arm.as_str()) {
            arms.push(&t.arm);
        }
    }
    // Shown last, so that it is never taken for the version before or after.
    arms.sort_by_key(|a| *a == "none");
    let of = |a: &str| trials.iter().filter(|t| t.arm == a).count();
    let mut head = format!("{:<27}", "measure");
    for a in &arms {
        head += &format!("{:>14}", format!("{a} ({})", of(a)));
    }
    let mut out = head
        + if arms.len() > 1 {
            "   first against second\n"
        } else {
            "\n"
        };
    let mut json = serde_json::Map::new();
    for (name, more_is_better, f) in MEASURES {
        let mut line = format!("{name:<27}");
        let mut cells = serde_json::Map::new();
        let mut rows = Vec::new();
        for (k, a) in arms.iter().enumerate() {
            let got: Vec<(String, f64)> = trials
                .iter()
                .filter(|t| t.arm == *a)
                .filter_map(|t| Some((t.task.clone(), f(t, situations)?)))
                .collect();
            if got.is_empty() {
                line += &format!("{:>14}", "-");
                continue;
            }
            let m = mean(&got.iter().map(|g| g.1).collect::<Vec<_>>());
            line += &format!("{m:>14.1}");
            cells.insert(a.to_string(), json!((m * 100.0).round() / 100.0));
            if k < 2 {
                rows.extend(got.into_iter().map(|(t, v)| (t, k == 1, v)));
            }
        }
        let both = |w: bool| {
            rows.iter()
                .filter(|r| r.1 == w)
                .map(|r| r.2)
                .collect::<Vec<_>>()
        };
        let (a, b) = (both(false), both(true));
        if !a.is_empty() && !b.is_empty() {
            let p = permutation(&rows);
            let verdict = if p >= 0.05 {
                "can't tell"
            } else if (mean(&b) > mean(&a)) == more_is_better {
                "second is better"
            } else {
                "second is worse"
            };
            line += &format!("   {verdict} (p = {p:.3})");
            cells.insert("p".into(), json!((p * 1000.0).round() / 1000.0));
            cells.insert("verdict".into(), json!(verdict));
        }
        out += &(line + "\n");
        json.insert(name.into(), Value::Object(cells));
    }
    out += "\nPicked wrong (times, by arm):\n";
    let mut wrong = Vec::new();
    for s in situations {
        for a in &arms {
            let mut picks: BTreeMap<String, usize> = BTreeMap::new();
            let mut n = 0;
            for t in trials.iter().filter(|t| t.arm == *a) {
                for (_, pick, _) in t.picks.iter().filter(|p| p.0 == s.id) {
                    n += 1;
                    if *pick != Some(0) {
                        let said = pick
                            .and_then(|p| s.options.get(p))
                            .map_or("no answer", |o| o);
                        *picks.entry(said.to_string()).or_default() += 1;
                    }
                }
            }
            for (said, k) in picks {
                wrong.push(format!(
                    "  {} ({}) {a}: {k} of {n} chose \"{said}\"",
                    s.id, s.kind
                ));
            }
        }
    }
    out += &if wrong.is_empty() {
        "  none".to_string()
    } else {
        wrong.join("\n")
    };
    (out, json!({"measures": json, "wrong": wrong}))
}
