//! `harness`: the AgentEvals harness, Rust port (in progress).
//!
//! Ported commands print exactly what `python3 -m harness <cmd>` prints.
//! Commands not ported yet say so and exit 2; run them with Python.
#![forbid(unsafe_code)]

use agentevals_harness::{check, evals, find_root, results, reviews};
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

const COMMANDS: [&str; 12] = [
    "list", "run", "selftest", "check", "report", "prs", "defects", "system", "learn", "audit",
    "sessions", "frame",
];
const PORTED: [&str; 5] = ["list", "report", "selftest", "check", "defects"];

const USAGE: &str = "usage: harness [-h] {list,report,selftest,check,defects} ...";

const HELP: &str = "usage: harness [-h] <command> [args]

AgentEvals harness, Rust port (in progress). Ported commands print exactly
what `python3 -m harness <command>` prints.

ported:
  list                  every eval id
  report [--regressions]
                        results table, or exit 1 on a drop beyond noise
  selftest [ids] [--changed] [--base REF] [--jobs N]
                        each grader passes the reference and fails the
                        untouched start
  check [--all] [--base REF] [--jobs N]
                        before every PR: unit tests, review ledger, and
                        selftest of the changed evals
  defects [--json]      defect rate per author from the review ledger

new here, no Python version:
  replay                real fixed bugs as graded agent tests
                        (harness replay --help)
  tuneup                do the agent instructions suit the current model?
                        (harness tuneup --help)
  work                  does real work go faster or better with another model
                        or other instructions? (harness work --help)

not ported yet (run with python3 -m harness <command>):
  run, prs, system, learn, audit, sessions, frame

The repository root is AGENTEVALS_ROOT, or the nearest folder above the
working directory that holds crates/harness/Cargo.toml.

options:
  -h, --help            show this help message and exit
";

/// argparse accepts any unambiguous prefix of a long option (`--reg`).
fn is_opt(arg: &str, long: &str) -> bool {
    arg.len() > 2 && arg.starts_with("--") && long.starts_with(arg)
}

fn is_help(arg: &str) -> bool {
    arg == "-h" || is_opt(arg, "--help")
}

fn usage_error(msg: &str) -> ExitCode {
    eprintln!("{USAGE}\nharness: error: {msg}");
    ExitCode::from(2)
}

/// Prints `text` and a newline, like Python's `print`. A closed pipe
/// (`harness list | head`) is not an error.
fn out(text: &str) {
    let mut o = std::io::stdout().lock();
    let _ = writeln!(o, "{text}").and_then(|_| o.flush());
}

fn root() -> Result<PathBuf, String> {
    let cwd = std::env::current_dir().map_err(|e| format!("working directory: {e}"))?;
    find_root(&cwd).ok_or_else(|| {
        "not inside an AgentEvals checkout (no crates/harness/Cargo.toml above the \
         working directory); set AGENTEVALS_ROOT"
            .to_string()
    })
}

fn fail(e: String) -> ExitCode {
    eprintln!("harness: {e}");
    ExitCode::from(1)
}

fn main() -> ExitCode {
    let mut args = Vec::new();
    for a in std::env::args_os().skip(1) {
        match a.into_string() {
            Ok(s) => args.push(s),
            Err(a) => return usage_error(&format!("argument is not valid UTF-8: {a:?}")),
        }
    }
    let Some(cmd) = args.first() else {
        return usage_error("the following arguments are required: cmd");
    };
    if is_help(cmd) {
        print!("{HELP}");
        return ExitCode::SUCCESS;
    }
    let rest = &args[1..];
    if cmd == "replay" {
        return match agentevals_harness::replay::cli::parse(rest) {
            Ok(None) => {
                print!("{}", agentevals_harness::replay::cli::HELP);
                ExitCode::SUCCESS
            }
            Ok(Some(o)) => match root().and_then(|r| o.run(&r, &out)) {
                Ok(true) => ExitCode::SUCCESS,
                Ok(false) => ExitCode::from(1),
                Err(e) => fail(e),
            },
            Err(e) => usage_error(&e),
        };
    }
    if cmd == "tuneup" {
        return match agentevals_harness::tuneup::cli::parse(rest) {
            Ok(None) => {
                print!("{}", agentevals_harness::tuneup::cli::HELP);
                ExitCode::SUCCESS
            }
            Ok(Some(o)) => match root().and_then(|r| o.run(&r, &out)) {
                Ok(true) => ExitCode::SUCCESS,
                Ok(false) => ExitCode::from(1),
                Err(e) => fail(e),
            },
            Err(e) => usage_error(&e),
        };
    }
    if cmd == "work" {
        return match agentevals_harness::work::cli::parse(rest) {
            Ok(None) => {
                print!("{}", agentevals_harness::work::cli::HELP);
                ExitCode::SUCCESS
            }
            Ok(Some(o)) => match root().and_then(|r| o.run(&r, &out)) {
                Ok(true) => ExitCode::SUCCESS,
                Ok(false) => ExitCode::from(1),
                Err(e) => fail(e),
            },
            Err(e) => usage_error(&e),
        };
    }
    if !COMMANDS.contains(&cmd.as_str()) {
        return usage_error(&format!("argument cmd: invalid choice: '{cmd}'"));
    }
    if !PORTED.contains(&cmd.as_str()) {
        eprintln!("harness: '{cmd}' is not ported to Rust yet; run: python3 -m harness {cmd}");
        return ExitCode::from(2);
    }
    if rest.iter().any(|a| is_help(a)) {
        match cmd.as_str() {
            "list" => print!("usage: harness list [-h]\n\nevery eval id, one per line\n"),
            "selftest" => print!("{SELFTEST_HELP}"),
            "check" => print!("{CHECK_HELP}"),
            "defects" => print!(
                "usage: harness defects [-h] [--json]\n\n\
                 defect rate per author session and model from the review ledger\n"
            ),
            _ => print!(
                "usage: harness report [-h] [--regressions]\n\n\
                 results table; --regressions exits 1 on a drop beyond noise\n"
            ),
        }
        return ExitCode::SUCCESS;
    }
    if cmd == "selftest" || cmd == "check" {
        let check = cmd == "check";
        let opts = match selftest_args(rest, check) {
            Ok(o) => o,
            Err(e) => return e,
        };
        let root = match root() {
            Ok(r) => r,
            Err(e) => return fail(e),
        };
        let r = if check {
            run_check(&root, opts)
        } else {
            selftest(&root, opts)
        };
        return match r {
            Ok(true) => ExitCode::SUCCESS,
            Ok(false) => ExitCode::from(1),
            Err(e) => fail(e),
        };
    }
    let mut regressions = false;
    let mut json = false;
    for a in rest {
        if cmd == "report" && is_opt(a, "--regressions") {
            regressions = true;
        } else if cmd == "defects" && is_opt(a, "--json") {
            json = true;
        } else {
            return usage_error(&format!("unrecognized arguments: {}", rest.join(" ")));
        }
    }
    let root = match root() {
        Ok(r) => r,
        Err(e) => return fail(e),
    };
    match cmd.as_str() {
        "list" => match evals::all_ids(&root.join("evals")) {
            Ok(ids) => out(&ids.join("\n")),
            Err(e) => return fail(e),
        },
        "defects" => {
            let (text, code) = reviews::defects(&root.join("reviews"), json);
            out(&text);
            return ExitCode::from(code);
        }
        _ if regressions => match results::regressions(&root.join("results"), 0.1) {
            Ok(found) if found.is_empty() => out("No regressions."),
            Ok(found) => {
                out(&found.join("\n"));
                return ExitCode::from(1);
            }
            Err(e) => return fail(e),
        },
        _ => match results::report(&root.join("results")) {
            Ok(t) => out(&t),
            Err(e) => return fail(e),
        },
    }
    ExitCode::SUCCESS
}

const SELFTEST_HELP: &str =
    "usage: harness selftest [-h] [--changed] [--base BASE] [--jobs JOBS] [ids ...]

each grader must give the reference full marks with no integrity flags and
give the untouched start a low score

positional arguments:
  ids

options:
  -h, --help   show this help message and exit
  --changed    only evals changed vs --base
  --base BASE  (default: origin/main)
  --jobs JOBS  evals checked at once (default: 4)
";

const CHECK_HELP: &str = "usage: harness check [-h] [--all] [--base BASE] [--jobs JOBS]

before every PR: the harness unit tests, the review ledger, and selftest of
the evals changed vs --base

options:
  -h, --help   show this help message and exit
  --all        selftest every eval
  --base BASE  (default: origin/main)
  --jobs JOBS  evals checked at once (default: 4)
";

/// The options of `selftest`, and of `check` (no ids; `changed` unless
/// `--all`).
struct SelftestOpts {
    ids: Vec<String>,
    changed: bool,
    base: String,
    jobs: i64,
}

/// Python's `int()` of a command-line value: surrounding spaces, a sign and
/// underscores between digits are fine.
fn py_int(s: &str) -> Option<i64> {
    let t = s.trim();
    let (neg, digits) = match t.strip_prefix('-') {
        Some(d) => (true, d),
        None => (false, t.strip_prefix('+').unwrap_or(t)),
    };
    if digits.is_empty()
        || digits.starts_with('_')
        || digits.ends_with('_')
        || digits.contains("__")
        || !digits.chars().all(|c| c.is_ascii_digit() || c == '_')
    {
        return None;
    }
    let v: i64 = digits.replace('_', "").parse().ok()?;
    Some(if neg { -v } else { v })
}

/// argparse's test for a dash argument that is a value, not an option
/// (`^-\d+$|^-\d*\.\d+$`), used while no option looks like a number.
fn is_negative_number(s: &str) -> bool {
    let Some(rest) = s.strip_prefix('-') else {
        return false;
    };
    let digits = |t: &str| t.chars().all(|c| c.is_ascii_digit());
    match rest.split_once('.') {
        None => !rest.is_empty() && digits(rest),
        Some((a, b)) => digits(a) && !b.is_empty() && digits(b),
    }
}

/// argparse's reading of `selftest`'s arguments, or `check`'s, including
/// unambiguous prefixes (`--ch`) and `--opt=value`.
fn selftest_args(rest: &[String], check: bool) -> Result<SelftestOpts, ExitCode> {
    // The one option without a value.
    let flag = if check { "--all" } else { "--changed" };
    let mut o = SelftestOpts {
        ids: Vec::new(),
        changed: check,
        base: "origin/main".into(),
        jobs: 4,
    };
    let mut it = rest.iter().peekable();
    let mut only_positional = false;
    // argparse fills `ids` (nargs="*") from the first run of positionals
    // only: once an option follows them, later positionals are unrecognized.
    let mut seen_pos = false;
    let mut closed = false;
    let mut bad = Vec::new();
    while let Some(a) = it.next() {
        if only_positional || !a.starts_with('-') || a == "-" || is_negative_number(a) {
            if closed || check {
                bad.push(a.clone());
            } else {
                seen_pos = true;
                o.ids.push(a.clone());
            }
            continue;
        }
        if a == "--" {
            only_positional = true;
            if check {
                // No positionals to end: argparse reports the dashes too.
                bad.push(a.clone());
            }
            continue;
        }
        closed |= seen_pos;
        let (name, inline) = match a.split_once('=') {
            Some((n, v)) if n.starts_with("--") => (n, Some(v.to_string())),
            _ => (a.as_str(), None),
        };
        let hits: Vec<&str> = [flag, "--base", "--jobs"]
            .into_iter()
            .filter(|l| is_opt(name, l))
            .collect();
        let Some(&opt) = hits.first().filter(|_| hits.len() == 1) else {
            bad.push(a.clone());
            continue;
        };
        if opt == flag {
            if inline.is_some() {
                return Err(usage_error(&format!(
                    "argument {flag}: ignored explicit argument"
                )));
            }
            o.changed = !check;
            continue;
        }
        let value = match inline {
            Some(v) => v,
            None => match it.peek() {
                Some(v) if !v.starts_with('-') || is_negative_number(v) => {
                    it.next().expect("peeked").clone()
                }
                _ => {
                    return Err(usage_error(&format!(
                        "argument {opt}: expected one argument"
                    )));
                }
            },
        };
        if opt == "--base" {
            o.base = value;
        } else {
            match py_int(&value) {
                Some(n) => o.jobs = n,
                None => {
                    return Err(usage_error(&format!(
                        "argument --jobs: invalid int value: '{value}'"
                    )));
                }
            }
        }
    }
    if !bad.is_empty() {
        return Err(usage_error(&format!(
            "unrecognized arguments: {}",
            bad.join(" ")
        )));
    }
    Ok(o)
}

/// Whether every eval asked for passed.
fn selftest(root: &std::path::Path, o: SelftestOpts) -> Result<bool, String> {
    use agentevals_harness::{evalpkg, selftest};
    let ids = if !o.ids.is_empty() {
        o.ids
    } else if o.changed {
        evalpkg::changed_ids(root, &o.base)?
    } else {
        evals::all_ids(&root.join("evals"))?
    };
    if ids.is_empty() {
        out("No changed evals.");
        return Ok(true);
    }
    if o.jobs <= 0 {
        return Err("max_workers must be greater than 0".into());
    }
    let bad = selftest::run_all(root, &ids, o.jobs as usize, |r| out(&selftest::lines(r)))?;
    Ok(bad == 0)
}

/// Every part runs even when one before it failed.
fn run_check(root: &std::path::Path, o: SelftestOpts) -> Result<bool, String> {
    out("== harness unit tests");
    let tests = check::unit_tests(root)?;
    out("== review ledger");
    let errs = check::ledger_errors(root);
    out(&if errs.is_empty() {
        "ok".to_string()
    } else {
        errs.join("\n")
    });
    out(if o.changed {
        "== grader selftest (changed evals)"
    } else {
        "== grader selftest"
    });
    let ok = selftest(root, o)? && tests && errs.is_empty();
    out(if ok { "check passed" } else { "check FAILED" });
    Ok(ok)
}
