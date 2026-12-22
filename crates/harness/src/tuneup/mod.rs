//! Tune-ups: checking that ROMA's agent instructions still suit the model
//! that reads them, and reworking them when they don't (docs/model-upgrade.md).
//!
//! This part reads files: what commands agents ([`inventory`]), whether every
//! decision that must survive a rework is still written down ([`kept`]), and
//! which models have had a tune-up ([`records`]). [`trial`] measures
//! two versions of the instructions against each other.

pub mod cli;
pub mod trial;

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::path::{Component, Path, PathBuf};

use regex::Regex;

pub const SCHEMA: &str = "roma.tuneup/1";
const ORG: &str = "https://github.com/ROMAGroup/";

/// Every Markdown file of every repo in `org`, by `<repo folder>/<path>`.
/// Records of past work are left out: nobody is told to follow them.
pub fn pages(org: &Path) -> Result<BTreeMap<String, String>, String> {
    const SKIP: [&str; 9] = [
        ".git",
        "target",
        "node_modules",
        "results",
        "reviews",
        "replays",
        "evals",
        "tuneup",
        "redteam",
    ];
    let mut out = BTreeMap::new();
    let mut dirs = vec![org.to_path_buf()];
    while let Some(d) = dirs.pop() {
        let list = fs::read_dir(&d).map_err(|e| format!("{}: {e}", d.display()))?;
        for e in list {
            let e = e.map_err(|e| format!("{}: {e}", d.display()))?;
            let kind = e
                .file_type()
                .map_err(|x| format!("{}: {x}", e.path().display()))?;
            let name = e.file_name().to_string_lossy().into_owned();
            if kind.is_dir() {
                if !SKIP.contains(&name.as_str()) {
                    dirs.push(e.path());
                }
            } else if kind.is_file() && name.ends_with(".md") && d != org {
                let path = e.path();
                let text = fs::read(&path).map_err(|x| format!("{}: {x}", path.display()))?;
                let rel = path.strip_prefix(org).unwrap_or(&path);
                let rel = rel.to_string_lossy().replace('\\', "/");
                out.insert(rel, String::from_utf8_lossy(&text).into_owned());
            }
        }
    }
    if out.is_empty() {
        return Err(format!(
            "{}: no repo folders with Markdown files in it",
            org.display()
        ));
    }
    Ok(out)
}

/// The page of that name, whatever the case of its repo folder: GitHub says
/// `SourceControl`, a clone's folder may say `sourcecontrol`.
fn find<'a>(pages: &'a BTreeMap<String, String>, want: &str) -> Option<&'a String> {
    let (repo, rest) = want.split_once('/')?;
    pages.keys().find(|k| {
        k.split_once('/')
            .is_some_and(|(r, p)| r.eq_ignore_ascii_case(repo) && p == rest)
    })
}

/// Text without fenced code: links and words in an example command nobody.
fn prose(text: &str) -> String {
    let mut fenced = false;
    let mut out = String::new();
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
        } else if !fenced {
            out.push_str(line);
        }
        out.push('\n');
    }
    out
}

/// The pages `from` links to, in this repo or another of ROMA's.
fn links(pages: &BTreeMap<String, String>, from: &str) -> Vec<String> {
    let link = Regex::new(r"\]\(([^)\s]+)\)|(https://github\.com/ROMAGroup/[^\s)>\]]+)|^@(\S+)")
        .expect("a fixed pattern");
    let text = prose(&pages[from]);
    let mut out = Vec::new();
    for c in text.lines().flat_map(|l| link.captures_iter(l)) {
        let target = c
            .get(1)
            .or(c.get(2))
            .or(c.get(3))
            .map_or("", |m| m.as_str());
        let target = target.split('#').next().unwrap_or("");
        let want = if let Some(rest) = target.strip_prefix(ORG) {
            rest.trim_end_matches(['.', ','])
                .replacen("/blob/main/", "/", 1)
        } else if target.contains("://") || target.is_empty() {
            continue;
        } else {
            let base = Path::new(from).parent().unwrap_or(Path::new(""));
            let mut p = PathBuf::new();
            for part in base.join(target).components() {
                match part {
                    Component::ParentDir => {
                        p.pop();
                    }
                    Component::Normal(x) => p.push(x),
                    _ => {}
                }
            }
            p.to_string_lossy().replace('\\', "/")
        };
        out.extend(find(pages, &want).cloned());
    }
    out
}

/// What makes a line worth a second look. A hint for the reader, never a
/// verdict: a dated line can be the one that matters most.
pub const SIGNS: [(&str, &str); 6] = [
    ("shout", r"\b(CRITICAL|IMPORTANT|MUST|ALWAYS|NEVER)\b"),
    ("history", r"(?i)\bseen:|#\d{1,4}\b|\b20\d\d-\d\d-\d\d\b"),
    (
        "model",
        r"(?i)\b(opus|sonnet|haiku|fable|gpt|gemini)[ -]?\d|\b(older|newer|previous) models?\b",
    ),
    (
        "virtue",
        r"(?i)\bbe (thorough|careful|accurate)|\bdouble-check|\bcarefully\b|step by step|\bmake sure\b|\bremember\b",
    ),
    (
        "ask",
        r"(?i)\bask (first|before|the studio lead)|\bask\.|\bwait for\b|\bask which\b|go-ahead",
    ),
    ("steps", r"^\s*\d+\. "),
];

pub struct Page {
    pub path: String,
    pub bytes: usize,
    /// Links followed from an `AGENTS.md`; 0 is loaded in every session.
    pub hops: usize,
    /// Lines per sign, in the order of [`SIGNS`], then repeated lines.
    pub signs: Vec<Vec<usize>>,
}

/// Every page that commands agents: each repo's `AGENTS.md`, all it links to,
/// and skills. Pages for people (`README.md`, `humans/`) are left out.
pub fn inventory(pages: &BTreeMap<String, String>) -> Vec<Page> {
    let mut hops: BTreeMap<String, usize> = BTreeMap::new();
    let mut queue = VecDeque::new();
    for p in pages.keys() {
        let name = p.split_once('/').map_or("", |x| x.1);
        let start = match name {
            "AGENTS.md" | "CLAUDE.md" | "GEMINI.md" => 0,
            _ if name.starts_with(".claude/") => 1,
            _ => continue,
        };
        hops.insert(p.clone(), start);
        queue.push_back(p.clone());
    }
    while let Some(p) = queue.pop_front() {
        let n = hops[&p] + 1;
        for to in links(pages, &p) {
            let rest = to.split_once('/').map_or("", |x| x.1);
            if rest == "README.md" || rest.starts_with("humans/") || hops.contains_key(&to) {
                continue;
            }
            hops.insert(to.clone(), n);
            queue.push_back(to);
        }
    }
    let signs: Vec<Regex> = SIGNS
        .iter()
        .map(|(_, p)| Regex::new(p).expect("a fixed pattern"))
        .collect();
    let mut seen: BTreeMap<String, BTreeSet<&str>> = BTreeMap::new();
    let same = |l: &str| -> Option<String> {
        let l = l.split_whitespace().collect::<Vec<_>>().join(" ");
        (l.len() >= 50 && !l.starts_with('|')).then_some(l)
    };
    for p in hops.keys() {
        for l in prose(&pages[p]).lines().filter_map(same) {
            seen.entry(l).or_default().insert(p);
        }
    }
    let mut out: Vec<Page> = hops
        .iter()
        .map(|(p, &hops)| {
            let text = prose(&pages[p]);
            let lines = || text.lines().enumerate();
            let mut s: Vec<Vec<usize>> = signs
                .iter()
                .map(|r| {
                    lines()
                        .filter(|(_, l)| r.is_match(l))
                        .map(|(i, _)| i + 1)
                        .collect()
                })
                .collect();
            let twice = |l: &str| same(l).is_some_and(|l| seen[&l].len() > 1);
            s.push(
                lines()
                    .filter(|(_, l)| twice(l))
                    .map(|(i, _)| i + 1)
                    .collect(),
            );
            Page {
                path: p.clone(),
                bytes: pages[p].len(),
                hops,
                signs: s,
            }
        })
        .collect();
    out.sort_by(|a, b| (a.hops, &a.path).cmp(&(b.hops, &b.path)));
    out
}

/// One decision a rework may shorten but not lose.
#[derive(Debug)]
pub struct Keep {
    pub id: String,
    pub rule: String,
    /// Who may drop it: the studio lead, or the repo's own owner.
    pub by: String,
    pub files: Vec<String>,
    pub says: Vec<Regex>,
}

fn field(t: &toml::Table, key: &str, at: &str) -> Result<String, String> {
    match t.get(key).and_then(|v| v.as_str()) {
        Some(s) if !s.trim().is_empty() => Ok(s.trim().to_string()),
        _ => Err(format!("{at}: `{key}` is missing or not text")),
    }
}

fn texts(t: &toml::Table, key: &str, at: &str) -> Result<Vec<String>, String> {
    let list = t.get(key).and_then(|v| v.as_array());
    let list: Option<Vec<String>> =
        list.and_then(|l| l.iter().map(|v| v.as_str().map(String::from)).collect());
    match list {
        Some(l) if !l.is_empty() => Ok(l),
        _ => Err(format!("{at}: `{key}` needs a list of texts")),
    }
}

fn tables(path: &Path, key: &str) -> Result<Vec<toml::Table>, String> {
    let at = path.display();
    let text = fs::read_to_string(path).map_err(|e| format!("{at}: {e}"))?;
    let t: toml::Table = text.parse().map_err(|e| format!("{at}: {e}"))?;
    let list = t.get(key).and_then(|v| v.as_array());
    let list: Option<Vec<toml::Table>> =
        list.and_then(|l| l.iter().map(|v| v.as_table().cloned()).collect());
    list.ok_or(format!("{at}: no [[{key}]]"))
}

pub fn load_keep(root: &Path) -> Result<Vec<Keep>, String> {
    let path = root.join("tuneup/keep.toml");
    let mut ids = BTreeSet::new();
    let mut out = Vec::new();
    for t in tables(&path, "keep")? {
        let id = field(&t, "id", "keep.toml")?;
        let at = format!("keep.toml, {id}");
        if !ids.insert(id.clone()) {
            return Err(format!("{at}: listed twice"));
        }
        let says = texts(&t, "says", &at)?
            .iter()
            .map(|p| Regex::new(&format!("(?i){p}")).map_err(|e| format!("{at}: {e}")))
            .collect::<Result<_, _>>()?;
        let by = field(&t, "by", &at)?;
        if by != "studio lead" && by != "repo" {
            return Err(format!("{at}: by is \"studio lead\" or \"repo\""));
        }
        out.push(Keep {
            by,
            rule: field(&t, "rule", &at)?,
            files: texts(&t, "files", &at)?,
            says,
            id,
        });
    }
    Ok(out)
}

/// The decisions no listed page states any more, one line each. All of a
/// decision's patterns have to be in the same page: half a rule here and half
/// there is how a rule gets lost.
pub fn kept(pages: &BTreeMap<String, String>, keep: &[Keep]) -> Vec<String> {
    let flat = |p: &String| pages[p].split_whitespace().collect::<Vec<_>>().join(" ");
    let mut lost = Vec::new();
    for k in keep {
        let there: Vec<String> = k
            .files
            .iter()
            .filter_map(|f| find(pages, f))
            .map(flat)
            .collect();
        if !there.iter().any(|t| k.says.iter().all(|r| r.is_match(t))) {
            lost.push(format!(
                "LOST {} (decided by: {}): {}\n     looked in {}",
                k.id,
                k.by,
                k.rule,
                k.files.join(", ")
            ));
        }
    }
    lost
}

/// Every recorded tune-up, oldest first: date, file, model.
pub fn records(root: &Path) -> Result<Vec<(String, String, String)>, String> {
    let mut out = Vec::new();
    let Ok(list) = fs::read_dir(root.join("results/tuneup")) else {
        return Ok(out);
    };
    for e in list.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if !name.ends_with(".json") {
            continue;
        }
        let text = fs::read_to_string(e.path()).map_err(|x| format!("{name}: {x}"))?;
        let v: serde_json::Value =
            serde_json::from_str(&text).map_err(|x| format!("{name}: {x}"))?;
        let get = |k: &str| v[k].as_str().unwrap_or("").to_string();
        if get("schema") != SCHEMA || get("model").is_empty() || get("date").is_empty() {
            return Err(format!("{name}: not a {SCHEMA} record"));
        }
        out.push((get("date"), name, get("model")));
    }
    out.sort();
    Ok(out)
}
