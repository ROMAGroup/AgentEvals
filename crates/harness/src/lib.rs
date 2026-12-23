//! AgentEvals harness, Rust port. Ported commands must print exactly what
//! `python3 -m harness <cmd>` prints (`parity.sh` checks it); the Python
//! harness stays the reference until every command is ported.
#![forbid(unsafe_code)]

pub mod check;
pub mod evalpkg;
pub mod evals;
pub mod fnmatch;
pub mod grade;
pub mod integrity;
pub mod pyval;
pub mod replay;
pub mod results;
pub mod reviews;
pub mod selftest;
pub mod tuneup;
pub mod work;

use std::path::{Path, PathBuf};

/// The repository root: `AGENTEVALS_ROOT` if set, otherwise the nearest
/// ancestor of `start` that holds this crate (`crates/harness/Cargo.toml`).
/// Python finds it from the package's own location; a binary can be copied
/// anywhere, so it looks from the working directory instead.
pub fn find_root(start: &Path) -> Option<PathBuf> {
    if let Some(r) = std::env::var_os("AGENTEVALS_ROOT") {
        return Some(PathBuf::from(r));
    }
    start
        .ancestors()
        .find(|d| d.join("crates/harness/Cargo.toml").is_file())
        .map(Path::to_path_buf)
}
