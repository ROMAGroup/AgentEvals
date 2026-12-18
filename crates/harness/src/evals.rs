//! Eval discovery, as `harness/evalpkg.py` `all_ids()` does it.

use std::ffi::OsString;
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
    for cat in entries(evals) {
        for id in entries(&evals.join(&cat)) {
            let pkg = evals.join(&cat).join(&id);
            if fs::symlink_metadata(pkg.join("eval.toml")).is_err() {
                continue;
            }
            // Only names Python would print need to be UTF-8.
            match (cat.to_str(), id.to_str()) {
                (Some(c), Some(i)) => ids.push(format!("{c}/{i}")),
                _ => return Err(format!("not valid UTF-8: {}", pkg.display())),
            }
        }
    }
    ids.sort();
    Ok(ids)
}

/// Names of the folders (or symlinks to folders) in `dir`, as any bytes;
/// nothing if it can't be read.
fn entries(dir: &Path) -> Vec<OsString> {
    let Ok(rd) = fs::read_dir(dir) else {
        return Vec::new();
    };
    rd.flatten()
        .filter(|e| e.path().is_dir())
        .map(|e| e.file_name())
        .collect()
}
