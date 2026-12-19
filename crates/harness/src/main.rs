//! `harness`: the AgentEvals harness, Rust port (in progress).
//!
//! Ported commands print exactly what `python3 -m harness <cmd>` prints.
//! Commands not ported yet say so and exit 2; run them with Python.
#![forbid(unsafe_code)]

use agentevals_harness::{evals, find_root, results};
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

const COMMANDS: [&str; 12] = [
    "list", "run", "selftest", "check", "report", "prs", "defects", "system", "learn", "audit",
    "sessions", "frame",
];
const PORTED: [&str; 2] = ["list", "report"];

const USAGE: &str = "usage: harness [-h] {list,report} ...";

const HELP: &str = "usage: harness [-h] <command> [args]

AgentEvals harness, Rust port (in progress). Ported commands print exactly
what `python3 -m harness <command>` prints.

ported:
  list                  every eval id
  report [--regressions]
                        results table, or exit 1 on a drop beyond noise

not ported yet (run with python3 -m harness <command>):
  run, selftest, check, prs, defects, system, learn, audit, sessions, frame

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
            _ => print!(
                "usage: harness report [-h] [--regressions]\n\n\
                 results table; --regressions exits 1 on a drop beyond noise\n"
            ),
        }
        return ExitCode::SUCCESS;
    }
    let mut regressions = false;
    for a in rest {
        if cmd == "report" && is_opt(a, "--regressions") {
            regressions = true;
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
