//! Eval packages, as `harness/evalpkg.py` reads them: a folder under
//! `evals/` with `eval.toml`, `task.md`, `start/`, `reference/` and `tests/`.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::evals::all_ids;
use crate::pyval::{list_repr, str_repr};

const REQUIRED: [&str; 5] = ["id", "version", "language", "category", "subject"];

/// The parts of an eval that grading needs.
#[derive(Debug, Clone)]
pub struct Eval {
    pub id: String,
    pub language: String,
    pub dir: PathBuf,
    pub editable: Vec<String>,
    pub allow_patterns: Vec<String>,
}

fn strings(meta: &toml::Table, key: &str, default: &[&str]) -> Result<Vec<String>, String> {
    match meta.get(key) {
        None => Ok(default.iter().map(|s| s.to_string()).collect()),
        Some(toml::Value::Array(a)) => a
            .iter()
            .map(|v| match v {
                toml::Value::String(s) => Ok(s.clone()),
                other => Err(format!("{key}: not a string: {other}")),
            })
            .collect(),
        Some(other) => Err(format!("{key}: not a list of strings: {other}")),
    }
}

/// Loads `evals/<eval_id>`, with the same checks and messages as Python's
/// `evalpkg.load`.
pub fn load(root: &Path, eval_id: &str) -> Result<Eval, String> {
    let d = root.join("evals").join(eval_id);
    let meta_path = d.join("eval.toml");
    if !meta_path.exists() {
        return Err(format!("No eval at {}", d.display()));
    }
    let text =
        std::fs::read_to_string(&meta_path).map_err(|e| format!("{}: {e}", meta_path.display()))?;
    let meta: toml::Table = text
        .parse()
        .map_err(|e| format!("{}: {e}", meta_path.display()))?;
    let missing: Vec<&str> = REQUIRED
        .into_iter()
        .filter(|k| !meta.contains_key(*k))
        .collect();
    if !missing.is_empty() {
        return Err(format!(
            "{}: missing {}",
            meta_path.display(),
            list_repr(&missing)
        ));
    }
    let id = match &meta["id"] {
        toml::Value::String(s) if s == eval_id => s.clone(),
        toml::Value::String(s) => {
            return Err(format!(
                "{}: id {} doesn't match folder {}",
                meta_path.display(),
                str_repr(s),
                str_repr(eval_id)
            ));
        }
        other => {
            return Err(format!(
                "{}: id {other} doesn't match folder {}",
                meta_path.display(),
                str_repr(eval_id)
            ));
        }
    };
    let language = match &meta["language"] {
        toml::Value::String(s) if s == "rust" || s == "research" => s.clone(),
        other => {
            let shown = match other {
                toml::Value::String(s) => str_repr(s),
                other => other.to_string(),
            };
            let at = meta_path.display();
            return Err(format!("{at}: no grader for language {shown}"));
        }
    };
    let judge = (language == "rust").then_some("judge");
    for sub in ["task.md", "start", "reference", "tests"]
        .into_iter()
        .chain(judge)
    {
        if !d.join(sub).exists() {
            return Err(format!("{}: missing {sub}", d.display()));
        }
    }
    Ok(Eval {
        id,
        language,
        dir: d,
        editable: strings(&meta, "editable", &["src/*"])?,
        allow_patterns: strings(&meta, "allow_patterns", &[])?,
    })
}

/// Paths git lists, NUL-separated and unquoted; `None` if git fails.
fn git(root: &Path, args: &[&str]) -> Option<Vec<String>> {
    let out = Command::new("git")
        .args(args)
        .arg("-z")
        .current_dir(root)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(
        String::from_utf8_lossy(&out.stdout)
            .split('\0')
            .filter(|f| !f.is_empty())
            .map(str::to_string)
            .collect(),
    )
}

/// Paths whose change can alter every eval's result: both harnesses, CI
/// and the Rust version.
pub const AFFECT_ALL: [&str; 4] = [
    "harness/",
    "crates/harness/",
    ".github/",
    "rust-toolchain.toml",
];

/// Evals touched since `base`, including uncommitted changes, as Python's
/// `evalpkg.changed_ids`. A change to either harness, to CI or
/// to the Rust version returns all.
pub fn changed_ids(root: &Path, base: &str) -> Result<Vec<String>, String> {
    let evals = root.join("evals");
    let Some(committed) = git(root, &["diff", "--name-only", &format!("{base}...HEAD")]) else {
        return all_ids(&evals);
    };
    let mut files = committed;
    files.extend(git(root, &["diff", "--name-only", "HEAD"]).unwrap_or_default());
    files.extend(git(root, &["ls-files", "--others", "--exclude-standard"]).unwrap_or_default());
    if files
        .iter()
        .any(|f| AFFECT_ALL.iter().any(|p| f.starts_with(p)))
    {
        return all_ids(&evals);
    }
    let mut ids: Vec<String> = files
        .iter()
        .filter_map(|f| {
            let parts: Vec<&str> = f.split('/').collect();
            (parts[0] == "evals"
                && parts.len() > 3
                && evals
                    .join(parts[1])
                    .join(parts[2])
                    .join("eval.toml")
                    .exists())
            .then(|| format!("{}/{}", parts[1], parts[2]))
        })
        .collect();
    ids.sort();
    ids.dedup();
    Ok(ids)
}

#[cfg(test)]
mod affect_all_tests {
    use super::*;

    #[test]
    fn affect_all_matches_python() {
        let py = include_str!("../../../harness/evalpkg.py");
        let line = py
            .lines()
            .find(|l| l.starts_with("AFFECT_ALL = "))
            .expect("the Python list");
        let listed: Vec<&str> = line.split('"').skip(1).step_by(2).collect();
        assert_eq!(listed, AFFECT_ALL);
    }
}
