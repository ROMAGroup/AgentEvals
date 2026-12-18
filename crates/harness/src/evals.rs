//! Eval discovery, as `harness/evalpkg.py` `all_ids()` does it.

use std::fs;
use std::path::Path;

/// Every `<category>/<id>` under `evals/` with an `eval.toml`, sorted.
///
/// Matches Python's `sorted(EVALS.glob("*/*/eval.toml"))`: names starting
/// with a dot count, symlinked folders are followed, `eval.toml` counts if
/// any entry has that name (even a broken symlink or a folder), and
/// unreadable folders are skipped. `list` does not validate packages.
pub fn all_ids(evals: &Path) -> Result<Vec<String>, String> {
    let mut ids = Vec::new();
    for cat in entries(evals)? {
        for id in entries(&evals.join(&cat))? {
            if fs::symlink_metadata(evals.join(&cat).join(&id).join("eval.toml")).is_ok() {
                ids.push(format!("{cat}/{id}"));
            }
        }
    }
    ids.sort();
    Ok(ids)
}

/// Names of the folders (or symlinks to folders) in `dir`; nothing if it
/// can't be read. Errors only on a name that is not valid UTF-8.
fn entries(dir: &Path) -> Result<Vec<String>, String> {
    let Ok(rd) = fs::read_dir(dir) else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for e in rd.flatten() {
        if !e.path().is_dir() {
            continue;
        }
        let name = e.file_name();
        match name.to_str() {
            Some(s) => out.push(s.to_owned()),
            None => return Err(format!("not valid UTF-8: {}", e.path().display())),
        }
    }
    Ok(out)
}
