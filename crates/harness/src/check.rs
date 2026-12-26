//! The first two parts of `check`: the harness unit tests and the review
//! ledger. The third is `selftest`.

use std::path::{Path, absolute};
use std::process::Command;

use crate::grade::python;
use crate::reviews;

/// What `cmd_check` runs them with: side by side, and not again on files
/// they passed on before.
const UNIT_TESTS: &str = include_str!("../../../harness/unittests.py");

/// Runs the Python harness's unit tests, which guard the reference until
/// the port is complete. Their output goes straight to this process's own.
pub fn unit_tests(root: &Path) -> Result<bool, String> {
    // The child runs in `root` and is given paths under it, so a relative
    // root would be applied twice.
    let root = &absolute(root).map_err(|e| format!("{}: {e}", root.display()))?;
    let tests = root.join("harness/tests");
    if !tests.is_dir() {
        return Err(format!("no unit tests at {}", tests.display()));
    }
    let py = python();
    Command::new(&py)
        .args(["-c", UNIT_TESTS])
        .args([&tests, root])
        .current_dir(root)
        .status()
        .map(|s| s.success())
        .map_err(|e| format!("{py}: {e}"))
}

/// Every problem in the review ledger, approvals last.
pub fn ledger_errors(root: &Path) -> Vec<String> {
    let reviews_dir = root.join("reviews");
    let mut errs = reviews::load(&reviews_dir).errors;
    errs.extend(reviews::approval_errors(&reviews_dir));
    errs
}
