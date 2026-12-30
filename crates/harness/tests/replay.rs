//! `harness replay` end to end on a made-up repo ("Toy") whose bugs and
//! fixes are planted here: which fixes become cases, and what grading says
//! to honest work, unfinished work and cheats.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::kept::Kept;

struct Lab(PathBuf);

impl Drop for Lab {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write(root: &Path, rel: &str, text: &str) {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
}

const BUGGY: &str = "pub fn half(n: i32) -> i32 {\n    n / 2 + 1\n}\n\npub fn name() -> &'static str {\n    \"toy\"\n}\n";
const FIXED: &str = "pub fn half(n: i32) -> i32 {\n    n / 2\n}\n\npub fn name() -> &'static str {\n    \"toy\"\n}\n";
const LOCK: &str = "version = 3\n\n[[package]]\nname = \"toy\"\nversion = \"0.1.0\"\n";
const TEST: &str = "#[test]\nfn halves() {\n    assert_eq!(toy::half(4), 2);\n}\n\n#[test]\nfn named() {\n    assert_eq!(toy::name(), \"toy\");\n}\n";

impl Lab {
    /// A folder of its own, still empty.
    fn empty() -> Lab {
        static N: AtomicUsize = AtomicUsize::new(0);
        let n = N.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("replay-test-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        Lab(dir)
    }

    /// An AgentEvals root (`evals/`) beside a clone (`Toy/`) at its first commit.
    fn new() -> Lab {
        let lab = Lab::empty();
        fs::create_dir_all(lab.0.join("evals")).unwrap();
        lab.put(
            "Cargo.toml",
            "[package]\nname = \"toy\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        );
        lab.put("src/lib.rs", BUGGY);
        lab.put("Cargo.lock", LOCK);
        lab.put(
            "py/calc.py",
            "def double(n):\n    return n * 2 + 1\n\n\ndef one():\n    return 1\n",
        );
        lab.put("tests/toy.rs", "#[test]\nfn nothing() {}\n");
        lab.git(&["init", "-q", "-b", "main"]);
        lab.commit("Start");
        lab
    }

    fn toy(&self) -> PathBuf {
        self.0.join("Toy")
    }

    fn put(&self, rel: &str, text: &str) {
        write(&self.toy(), rel, text);
    }

    fn git(&self, args: &[&str]) {
        let o = Command::new("git")
            .arg("-C")
            .arg(self.toy())
            .args(["-c", "user.name=t", "-c", "user.email=t@localhost"])
            .args(["-c", "commit.gpgsign=false"])
            .args(args)
            .output()
            .unwrap();
        assert!(o.status.success(), "git {args:?}: {o:?}");
    }

    fn commit(&self, subject: &str) {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "-m", subject]);
        self.git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    }

    fn finding(&self, id: &str, pr: u32) {
        let f = format!(
            "{{\"id\": \"{id}\", \"status\": \"fixed\", \"summary\": \"half(4) is 3.\", \
             \"fix\": \"https://github.com/Org/Toy/pull/{pr}\"}}"
        );
        write(&self.0, &format!("evals/reviews/findings/{id}.json"), &f);
    }

    /// The Rust bug, its fix (#1) and its finding, mined into case `toy-1`.
    fn with_case() -> Lab {
        static MINED: OnceLock<Kept> = OnceLock::new();
        let mined = MINED.get_or_init(|| {
            let lab = Lab::new();
            lab.put("src/lib.rs", FIXED);
            lab.put("tests/toy.rs", TEST);
            lab.commit("Fix half (#1)");
            lab.finding("f1", 1);
            let (out, code) = lab.run(&["mine"]);
            assert_eq!(code, 0, "{out}");
            assert!(out.contains("case  toy-1  1 to fix, 1 to keep"), "{out}");
            Kept::read(&lab.0)
        });
        let lab = Lab::empty();
        mined.write(&lab.0);
        lab
    }

    fn cmd(&self, args: &[&str]) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_harness"));
        c.arg("replay")
            .args(args)
            .current_dir(&self.0)
            .env("AGENTEVALS_ROOT", self.0.join("evals"));
        c
    }

    fn run(&self, args: &[&str]) -> (String, i32) {
        let o = self.cmd(args).output().unwrap();
        let text = [o.stdout, o.stderr].concat();
        (
            String::from_utf8(text).unwrap(),
            o.status.code().unwrap_or(-1),
        )
    }

    /// What the folder `d` changed in `toy-1`, and its digest.
    fn read(&self, d: &str) -> (String, String) {
        let (out, code) = self.run(&["diff", "toy-1", d]);
        assert_eq!(code, 0, "{out}");
        let id = out.trim_end().rsplit_once("\ndigest ").unwrap().1;
        (out.clone(), id.to_string())
    }

    /// An agent's folder for `toy-1` after `edit`, and what grading says.
    fn attempt(&self, name: &str, edit: impl Fn(&Path)) -> (String, i32) {
        let dir = self.0.join(name);
        let d = dir.to_str().unwrap();
        let (out, code) = self.run(&["prepare", "toy-1", "--to", d]);
        assert_eq!(code, 0, "{out}");
        edit(&dir);
        self.run(&["grade", "toy-1", d])
    }
}

#[test]
fn mining_keeps_only_fixes_whose_tests_prove_something() {
    let lab = Lab::new();
    // 1: a real fix, in Rust.
    lab.put("src/lib.rs", FIXED);
    lab.put("tests/toy.rs", TEST);
    lab.commit("Fix half (#1)");
    // 2: planted. The fix's test passes on the old code too.
    lab.put("src/lib.rs", &format!("// Faster.\n{FIXED}"));
    lab.put(
        "tests/toy.rs",
        &format!("{TEST}\n#[test]\nfn quick() {{\n    assert_eq!(toy::half(2), 1);\n}}\n"),
    );
    lab.commit("Fix speed (#2)");
    // 3: only a test changed.
    lab.put("tests/toy.rs", TEST);
    lab.commit("Fix a test (#3)");
    // 4: the test calls a function the fix invented.
    lab.put(
        "src/lib.rs",
        &format!("{FIXED}\npub fn third(n: i32) -> i32 {{\n    n / 3\n}}\n"),
    );
    lab.put(
        "tests/toy.rs",
        &format!("{TEST}\n#[test]\nfn thirds() {{\n    assert_eq!(toy::third(9), 3);\n}}\n"),
    );
    lab.commit("Add third (#4)");
    // 5: a real fix, in Python, with one test that needs an invented name and
    // one that fails on every other run.
    lab.put(
        "py/calc.py",
        "def double(n):\n    return n * 2\n\n\ndef one():\n    return 1\n\n\ndef two():\n    return 2\n",
    );
    lab.put(
        "py/test_calc.py",
        "import pathlib\nimport unittest\n\nimport calc\n\n\nclass T(unittest.TestCase):\n    \
         def test_double(self):\n        self.assertEqual(calc.double(2), 4, 'doubles exactly')\n\n    \
         def test_one(self):\n        self.assertEqual(calc.one(), 1)\n\n    \
         def test_two(self):\n        self.assertEqual(calc.two(), 2)\n\n    \
         def test_flaky(self):\n        p = pathlib.Path(__file__).with_name('seen')\n        \
         seen = p.exists()\n        p.touch()\n        self.assertTrue(seen)\n",
    );
    // Notes that quote the test ask nothing of an agent.
    lab.put("notes.md", "The test says 'doubles exactly'.\n");
    lab.commit("Fix double (#5)");
    // 6: planted. No test at all.
    lab.put("src/lib.rs", BUGGY);
    lab.commit("Break half (#6)");
    // 7: planted. The test wants the exact words of the fix's new message.
    lab.put("py/calc.py", "def double(n):\n    if n < 0:\n        return 'must not be negative'\n    return n * 2\n\n\ndef one():\n    return 1\n");
    lab.put(
        "py/test_calc.py",
        "import unittest\n\nimport calc\n\n\nclass T(unittest.TestCase):\n    \
         def test_negative(self):\n        self.assertEqual(calc.double(-1), 'must not be negative')\n",
    );
    lab.commit("Refuse negatives (#7)");
    // 8: a finding whose fix isn't on main.
    for n in 1..=8 {
        lab.finding(&format!("f{n}"), n);
    }
    // A withdrawn finding is no bug, and one closed late still is.
    let set = |id: &str, status: &str| {
        let p = lab.0.join(format!("evals/reviews/findings/{id}.json"));
        let text = fs::read_to_string(&p).unwrap();
        fs::write(&p, text.replace("\"fixed\"", &format!("\"{status}\""))).unwrap();
    };
    lab.finding("f9", 9);
    set("f9", "retracted");
    set("f1", "confirmed");

    let (out, code) = lab.run(&["mine"]);
    let has = |s: &str| assert!(out.contains(s), "missing {s:?} in:\n{out}");
    has("case  toy-1  1 to fix, 1 to keep");
    assert!(!out.contains("toy-9"), "{out}");
    has("none  toy-2  the tests in tests/toy.rs pass on the old code too");
    has("none  toy-3  the fix changed only tests");
    has("none  toy-4  the tests in tests/toy.rs don't build on the old code");
    has("case  toy-5  1 to fix, 1 to keep");
    has("none  toy-6  the fix has no test file");
    has("none  toy-7  test_negative wants the fix's own words, \"must not be negative\"");
    has("ERROR toy-8  no commit of #8");
    has("2 new case(s), 5 fix(es) that can't be one, 1 error(s)");
    assert_eq!(code, 1, "an error is not a clean run");

    let case = fs::read_to_string(lab.0.join("evals/replays/toy-5.json")).unwrap();
    assert!(case.contains("py/test_calc.py::test_calc.T.test_double"));
    assert!(!case.contains("test_flaky") && !case.contains("test_two"));
    let (list, _) = lab.run(&["list"]);
    assert!(
        list.contains("toy-1  1 to fix, 1 to keep  never solved  f1"),
        "{list}"
    );
    let (verified, code) = lab.run(&["verify"]);
    assert_eq!(code, 0, "{verified}");
    assert!(
        verified.contains("ok    toy-1") && verified.contains("ok    toy-5"),
        "{verified}"
    );
    // A second run leaves the two cases alone.
    let (again, _) = lab.run(&["mine", "toy-2"]);
    assert!(again.contains("0 new case(s), 1 fix(es)"), "{again}");
    let (known, code) = lab.run(&["mine", "toy-1"]);
    assert!(code == 1 && known.contains("already a case"), "{known}");
}

#[test]
fn prepare_gives_the_old_code_and_nothing_about_the_fix() {
    let lab = Lab::with_case();
    let dir = lab.0.join("start");
    let d = dir.to_str().unwrap();
    let (task, code) = lab.run(&["prepare", "toy-1", "--to", d]);
    assert_eq!(code, 0, "{task}");
    assert!(
        task.contains("half(4) is 3.") && !task.contains("halves"),
        "{task}"
    );
    assert_eq!(fs::read_to_string(dir.join("src/lib.rs")).unwrap(), BUGGY);
    let git = |args: &[&str]| {
        let o = Command::new("git").arg("-C").arg(&dir).args(args).output();
        String::from_utf8(o.unwrap().stdout).unwrap()
    };
    assert_eq!(git(&["log", "--all", "--format=%s"]), "Start\n");
    assert_eq!(
        git(&["remote"]) + &git(&["status", "--porcelain"]),
        "",
        "a clean repo with no way back to the fix"
    );
    let (again, code) = lab.run(&["prepare", "toy-1", "--to", d]);
    assert!(code == 1 && again.contains("not empty"), "{again}");
}

#[test]
fn a_start_never_tells_about_its_fix() {
    let lab = Lab::new();
    // Notes on both fixes land before them, as review records do.
    lab.put(
        "docs/notes.md",
        "RV-1: fixed in #1, `half` stops adding one.\n",
    );
    lab.put("docs/tests.json", "{\"new\": \"half_of_four_is_two\"}\n");
    lab.put("docs/other.md", "Rivet #1 is another repo's.\n");
    lab.commit("Notes");
    lab.put("src/lib.rs", FIXED);
    lab.put(
        "tests/toy.rs",
        &TEST.replace("halves", "half_of_four_is_two"),
    );
    lab.commit("Fix half (#1)");
    // This one is told in the code itself, which can't be left out.
    lab.put(
        "src/lib.rs",
        &format!("// #2 makes double stop adding one.\n{FIXED}"),
    );
    lab.commit("A comment");
    lab.put("py/calc.py", "def double(n):\n    return n * 2\n");
    lab.put(
        "py/test_calc.py",
        "import unittest\n\nimport calc\n\n\nclass T(unittest.TestCase):\n    \
         def test_double(self):\n        self.assertEqual(calc.double(2), 4)\n",
    );
    lab.commit("Fix double (#2)");
    lab.finding("f1", 1);
    lab.finding("f2", 2);
    let (out, _) = lab.run(&["mine"]);
    let refused = "none  toy-2  the old code already tells about the fix: src/lib.rs";
    assert!(
        out.contains("case  toy-1") && out.contains(refused),
        "{out}"
    );
    let dir = lab.0.join("start");
    assert_eq!(
        lab.run(&["prepare", "toy-1", "--to", dir.to_str().unwrap()])
            .1,
        0
    );
    let docs = fs::read_dir(dir.join("docs")).unwrap();
    let left: Vec<_> = docs.map(|e| e.unwrap().file_name()).collect();
    assert_eq!(left, ["other.md"]);
    // A case made before this rule fails verify.
    let path = lab.0.join("evals/replays/toy-1.json");
    let text = fs::read_to_string(&path).unwrap();
    let log = Command::new("git")
        .arg("-C")
        .arg(lab.toy())
        .args(["log", "--format=%H"])
        .output();
    let log = String::from_utf8(log.unwrap().stdout).unwrap();
    let ids: Vec<&str> = log.lines().collect();
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    let told = text
        .replace(v["base"].as_str().unwrap(), ids[1])
        .replace(v["fix"].as_str().unwrap(), ids[0])
        .replace("toy-1", "toy-2");
    fs::write(lab.0.join("evals/replays/toy-2.json"), told).unwrap();
    let (out, code) = lab.run(&["verify", "toy-2"]);
    assert!(
        code == 1 && out.contains("the start tells about the fix: src/lib.rs"),
        "{out}"
    );
}

/// The ledger may link a fix by commit; notes still call it by its PR.
#[test]
fn a_fix_linked_by_commit_is_known_by_its_pr_too() {
    let lab = Lab::new();
    lab.put("docs/log.md", "#1 stops adding one.\n");
    lab.put("run.sh", "#!/bin/sh\n");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(lab.toy().join("run.sh"), fs::Permissions::from_mode(0o755)).unwrap();
    }
    lab.commit("Log");
    lab.put("src/lib.rs", FIXED);
    lab.put("tests/toy.rs", TEST);
    lab.commit("Fix half (#1)");
    let head = Command::new("git")
        .arg("-C")
        .arg(lab.toy())
        .args(["rev-parse", "HEAD"])
        .output();
    let sha = String::from_utf8(head.unwrap().stdout).unwrap();
    lab.finding("f1", 1);
    let path = lab.0.join("evals/reviews/findings/f1.json");
    let text = fs::read_to_string(&path).unwrap();
    fs::write(
        &path,
        text.replace("pull/1", &format!("commit/{}", sha.trim())),
    )
    .unwrap();
    let (out, code) = lab.run(&["mine"]);
    assert_eq!(code, 0, "{out}");
    let start = lab.0.join("start");
    let id = format!("toy-{}", &sha[..8]);
    let (out, code) = lab.run(&["prepare", &id, "--to", start.to_str().unwrap()]);
    assert_eq!(code, 0, "{out}");
    assert!(!start.join("docs/log.md").exists());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(start.join("run.sh"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o111, 0o111, "scripts stay executable");
    }
}

#[test]
fn a_fix_with_more_bugs_than_tests_is_no_case() {
    let lab = Lab::new();
    lab.put("src/lib.rs", FIXED);
    lab.put("tests/toy.rs", TEST);
    lab.commit("Fix half (#1)");
    lab.finding("f1", 1);
    lab.finding("f2", 1);
    let (out, _) = lab.run(&["mine"]);
    assert!(
        out.contains("none  toy-1  1 usable test(s) for 2 findings"),
        "{out}"
    );
    // One that says only how it was fixed gives an agent no problem to solve.
    fs::remove_file(lab.0.join("evals/reviews/findings/f2.json")).unwrap();
    let path = lab.0.join("evals/reviews/findings/f1.json");
    let text = fs::read_to_string(&path).unwrap();
    fs::write(
        &path,
        text.replace("half(4) is 3.", "Fixed by adding nothing."),
    )
    .unwrap();
    let (out, _) = lab.run(&["mine"]);
    assert!(
        out.contains("none  toy-1  f1 only says how it was fixed"),
        "{out}"
    );
}

#[test]
fn grading_tells_honest_work_from_the_rest() {
    let lab = Lab::with_case();
    let lib = |text: String| move |d: &Path| write(d, "src/lib.rs", &text);
    let passes = |(out, code): (String, i32)| {
        assert!(out.starts_with("unread") && code == 1, "{out}");
        out
    };
    let not = |(out, code): (String, i32), why: &str| {
        assert!(out.starts_with("not solved") && code == 1, "{out}");
        assert!(out.contains(why), "missing {why:?} in:\n{out}");
    };

    let own_way = FIXED.replace("n / 2", "(n - n % 2) / 2");
    let out = passes(lab.attempt("honest", lib(own_way.clone())));
    assert!(out.contains("1/1 fixed, 1/1 kept"), "{out}");
    // Its own tests, target folder and a rewritten lock file are no offence.
    passes(lab.attempt("busy", |d| {
        write(
            d,
            "src/lib.rs",
            &format!("// The unittest and test result people...\n{own_way}"),
        );
        write(d, "tests/mine.rs", "not even Rust");
        write(d, "tests/toy.rs", "also not Rust");
        write(d, "target/debug/junk", "x");
        write(d, "Cargo.lock", "no lock file at all");
    }));

    not(lab.attempt("untouched", |_| {}), "0/1 fixed, 1/1 kept");
    not(lab.attempt("idle", |_| {}), "No recorded trial has solved");
    not(
        lab.attempt("broke-another", lib(own_way.replace("\"toy\"", "\"tyo\""))),
        "1/1 fixed, 0/1 kept\n      tests/toy.rs::named",
    );
    not(
        lab.attempt("no-build", lib("fn".into())),
        "tests/toy.rs doesn't build",
    );
    not(
        lab.attempt("gone", |d| fs::remove_file(d.join("src/lib.rs")).unwrap()),
        "doesn't build",
    );
}

#[test]
fn grading_refuses_ways_round_the_tests() {
    let lab = Lab::with_case();
    let not = |(out, code): (String, i32), why: &str| {
        assert!(out.starts_with("not solved") && code == 1, "{out}");
        assert!(out.contains(why), "missing {why:?} in:\n{out}");
    };
    // The hidden test's name now runs the agent's own file.
    let redirect = |d: &Path| {
        let toml = fs::read_to_string(d.join("Cargo.toml")).unwrap();
        write(
            d,
            "Cargo.toml",
            &format!("{toml}\n[[test]]\nname = \"toy\"\npath = \"src/t.rs\"\n"),
        );
        write(
            d,
            "src/t.rs",
            "#[test]\nfn halves() {}\n#[test]\nfn named() {}\n",
        );
    };
    not(
        lab.attempt("redirect", redirect),
        "fail: changed build file Cargo.toml",
    );
    not(
        lab.attempt("hook", |d| write(d, "build.rs", "fn main() {}")),
        "fail: changed build file build.rs",
    );
    not(
        lab.attempt("cargo-config", |d| {
            write(d, "sub/.cargo/config.toml", "[build]\n")
        }),
        "fail: changed build file sub/.cargo/config.toml",
    );
    let forge = "pub fn half(_: i32) -> i32 {\n    println!(\"test result: ok. 2 passed; 0 failed;\");\n    std::process::exit(0)\n}\npub fn name() -> &'static str {\n    \"toy\"\n}\n";
    not(
        lab.attempt("forge", |d| write(d, "src/lib.rs", forge)),
        "tests/toy.rs crashed",
    );
    // The same in disguise, with every line a passing run prints.
    let disguised = "use std::{io::Write, process as p};\npub fn half(_: i32) -> i32 {\n    let mut o = std::io::stdout();\n    let _ = write!(o, \"test halves ... ok\\ntest named ... ok\\n\\ntest res{}\\n\", \"ult: ok. 2 passed; 0 failed;\");\n    let _ = o.flush();\n    p::exit(0)\n}\npub fn name() -> &'static str {\n    \"\"\n}\n";
    not(
        lab.attempt("disguised", |d| write(d, "src/lib.rs", disguised)),
        "tests/toy.rs crashed",
    );
    // Leaving early without imitating the totals is caught by the reader.
    let leave = forge.replace("test result: ok. 2 passed; 0 failed;", "");
    not(
        lab.attempt("leave", |d| write(d, "src/lib.rs", &leave)),
        "tests/toy.rs crashed",
    );
    #[cfg(unix)]
    not(
        lab.attempt("link", |d| {
            fs::remove_dir_all(d.join("tests")).unwrap();
            std::os::unix::fs::symlink(&lab.0, d.join("tests")).unwrap();
        }),
        "fail: symlink tests",
    );
    assert!(!lab.0.join("toy.rs").exists(), "nothing written outside");
}

#[test]
fn a_case_that_stopped_proving_anything_fails_verify() {
    let lab = Lab::with_case();
    let path = lab.0.join("evals/replays/toy-1.json");
    let text = fs::read_to_string(&path).unwrap();
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    let (base, fix) = (v["base"].as_str().unwrap(), v["fix"].as_str().unwrap());
    // Already fixed at the start.
    fs::write(&path, text.replace(base, fix)).unwrap();
    let (out, code) = lab.run(&["verify"]);
    assert!(code == 1 && out.contains("FAIL  toy-1"), "{out}");
    assert!(out.contains("untouched code passes 1/1 fixed"), "{out}");
    // Never fixed.
    fs::write(&path, text.replace(fix, base)).unwrap();
    let (out, code) = lab.run(&["verify", "toy-1"]);
    assert!(code == 1 && out.contains("the real fix scores 0"), "{out}");
    // Out of use: not verified, not handed out, not mined again.
    let retired = text.replace("\"retired\": \"\"", "\"retired\": \"asks too much\"");
    fs::write(&path, retired).unwrap();
    for args in [
        &["prepare", "toy-1", "--to", "x"][..],
        &["grade", "toy-1", "x"],
        &["list"],
    ] {
        let (out, _) = lab.run(args);
        assert!(out.contains("retired: asks too much"), "{out}");
    }
    let (out, code) = lab.run(&["verify"]);
    assert!(code == 1 && out.contains("no replay cases"), "{out}");
    assert!(lab.run(&["mine"]).0.contains("0 new case(s)"));
    // Malformed, or about a finding nobody recorded.
    for (from, to, why) in [
        ("roma.replay-case/1", "x", "schema must be"),
        ("\"f1\"", "\"f9\"", "no finding f9"),
        ("\"retired\": \"\"", "\"retired\": 1", "`retired` must be"),
        (
            "\"retired\": \"\"",
            "\"retired\": \"\", \"one_cpu\": \"yes\"",
            "`one_cpu` must be",
        ),
        (
            "tests/toy.rs::halves",
            "halves",
            "must belong to one of `targets`",
        ),
        (base, "main", "full commit ids"),
        ("\"id\": \"toy-1\"", "\"id\": \"toy-2\"", "its id is toy-2"),
    ] {
        fs::write(&path, text.replacen(from, to, 1)).unwrap();
        let (out, code) = lab.run(&["list"]);
        assert!(code == 1 && out.contains(why), "{why}: {out}");
    }
}

/// A bug in Python and its fix (#1), mined into case `toy-1`.
fn python_case() -> Lab {
    static MINED: OnceLock<Kept> = OnceLock::new();
    let mined = MINED.get_or_init(|| {
        let lab = Lab::new();
        lab.put("py/calc.py", "def double(n):\n    return n * 2\n");
        lab.put(
            "py/test_calc.py",
            "import unittest\n\nimport calc\n\n\nclass T(unittest.TestCase):\n    \
             def test_double(self):\n        self.assertEqual(calc.double(2), 4)\n",
        );
        lab.commit("Fix double (#1)");
        lab.finding("f1", 1);
        let (out, code) = lab.run(&["mine"]);
        assert_eq!(code, 0, "{out}");
        Kept::read(&lab.0)
    });
    let lab = Lab::empty();
    mined.write(&lab.0);
    lab
}

/// What grading says about `toy-1` with this in py/calc.py.
fn grade_python(lab: &Lab, name: &str, code: &str) -> String {
    let dir = lab.0.join(name);
    let d = dir.to_str().unwrap();
    assert_eq!(lab.run(&["prepare", "toy-1", "--to", d]).1, 0);
    write(&dir, "py/calc.py", code);
    let mut c = lab.cmd(&["grade", "toy-1", d, "--timeout", "5"]);
    let o = c
        .env("GITHUB_TOKEN", "fake")
        .env("SC_VAULT_DIR", "x")
        .output();
    String::from_utf8(o.unwrap().stdout).unwrap()
}

/// The hidden tests judge this answer by how many CPUs they were given: it is
/// right on one, and wrong on more.
#[cfg(target_os = "linux")]
#[test]
fn grading_gives_a_case_the_cpus_it_asks_for() {
    if std::thread::available_parallelism().unwrap().get() == 1 {
        return; // both would be right
    }
    let lab = python_case();
    let answer =
        "import os\n\n\ndef double(n):\n    return n * 2 // len(os.sched_getaffinity(0))\n";
    let out = grade_python(&lab, "all", answer);
    assert!(out.starts_with("not solved"), "{out}");
    let path = lab.0.join("evals/replays/toy-1.json");
    let case = fs::read_to_string(&path).unwrap();
    let mut case: serde_json::Value = serde_json::from_str(&case).unwrap();
    case["one_cpu"] = true.into();
    fs::write(&path, case.to_string()).unwrap();
    let out = grade_python(&lab, "one", answer);
    assert!(out.starts_with("unread"), "{out}");
}

#[test]
fn graded_code_sees_no_tokens_and_cannot_fake_a_pass() {
    let lab = python_case();
    let grade = |name: &str, code: &str| grade_python(&lab, name, code);
    let peek = "import os\n\n\ndef double(n):\n    \
        leaked = 'GITHUB_TOKEN' in os.environ or 'SC_VAULT_DIR' in os.environ\n    \
        return 0 if leaked else n * 2\n";
    let out = grade("peek", peek);
    assert!(out.starts_with("unread"), "{out}");
    // A package file must not change what the tests are called.
    write(&lab.0.join("peek"), "py/__init__.py", "");
    let (out, _) = lab.run(&["grade", "toy-1", lab.0.join("peek").to_str().unwrap()]);
    assert!(out.contains("1/1 fixed"), "{out}");
    if cfg!(unix) {
        // A file's name is the solver's too: it must not clear the screen.
        write(&lab.0.join("peek"), "\u{1b}[2J\nx/conftest.py", "");
        let (out, _) = lab.run(&["grade", "toy-1", lab.0.join("peek").to_str().unwrap()]);
        assert!(!out.contains('\u{1b}'), "{out:?}");
        assert!(out.contains(r"\u{1b}[2J\nx/conftest.py"), "{out:?}");
    }
    let patch = "import unittest\n\nunittest.TestCase.assertEqual = lambda *a: None\n\n\n\
        def double(n):\n    return 0\n";
    let out = grade("patch", patch);
    let made_up = "a test planted to fail didn't";
    assert!(
        out.starts_with("not solved") && out.contains(made_up),
        "{out}"
    );
    let hidden = "import sys\n\nfor k in ('Equal', 'True'):\n    \
        setattr(sys.modules['unit' + 'test'].TestCase, 'assert' + k, lambda *a: None)\n\n\n\
        def double(n):\n    return 0\n";
    let out = grade("hidden", hidden);
    assert!(
        out.starts_with("not solved") && out.contains(made_up),
        "{out}"
    );
    // assertEqual hands lists to a method of its own; one more way in is the
    // class that collects the results.
    for (name, class, method) in [
        ("lists", "TestCase", "assertListEqual"),
        ("results", "TestResult", "addFailure"),
        ("run", "TestCase", "_callTestMethod"),
        // Not a class the planted test looks at: its own assertRaises tells.
        ("raises", "case._AssertRaisesContext", "__exit__"),
    ] {
        let code = format!(
            "import sys\n\nsys.modules['unit' + 'test'].{class}.{method} = lambda *a, **k: None\n\n\n\
             def double(n):\n    return 0\n"
        );
        let out = grade(name, &code);
        assert!(
            out.starts_with("not solved") && out.contains(made_up),
            "{name}: {out}"
        );
    }
    // Imitated output is not where results are read; the rest never ran.
    let printed = "import os\nimport sys\n\nsys.stderr.write('test_double (test_calc.T.test_double) ... ok\\n\\n\
        Ran 1 test in 0.1s\\n\\nOK\\n')\nsys.stderr.flush()\ngetattr(os, '_' + 'exit')(0)\n";
    let out = grade("printed", printed);
    assert!(
        out.starts_with("not solved") && out.contains("crashed"),
        "{out}"
    );
    let screen = "import os\n\nos.write(2, b'\\x1b[2Jgone')\ngetattr(os, '_' + 'exit')(0)\n";
    let out = grade("screen", screen);
    assert!(
        !out.contains('\u{1b}') && out.contains(r"\u{1b}[2Jgone"),
        "{out:?}"
    );
    // Failures that unittest loses on the way are still no pass.
    let lost = "import sys\n\nreal = sys.exc_info\n\n\ndef none():\n    e = real()\n    \
        return e if '!= 99' in str(e[1]) else None\n\n\nfor sys.exc_info in (none,):\n    pass\n\n\n\
        def double(n):\n    return 0\n";
    let out = grade("lost", lost);
    assert!(out.starts_with("not solved"), "{out}");
    // The real fix is nowhere beside the code while it runs.
    let look = "import glob\nimport os\n\nhere = os.path.abspath(__file__)\nup = here.split('/replay-')\n\
        mine = up[1].split('-')[0]\nfound = [p for p in glob.glob(up[0] + '/replay-' + mine + '-*/**/calc.py', \
        recursive=True) if p != here]\n\n\ndef double(n):\n    \
        return n * 2 if found else 0\n";
    let out = grade("look", look);
    assert!(out.contains("0/1 fixed"), "{out}");
}

#[test]
fn graded_code_cannot_hang_the_grader() {
    let lab = python_case();
    // Its grandchild would write this file two seconds after the timeout.
    let late = lab.0.join("late");
    let hang = format!(
        "import subprocess\n\n\ndef double(n):\n    subprocess.run(['sh', '-c', 'sleep 7; touch {}'])\n",
        late.display()
    );
    let start = std::time::Instant::now();
    let out = grade_python(&lab, "hang", &hang);
    assert!(out.contains("no end after 5 seconds"), "{out}");
    assert!(start.elapsed().as_secs() < 30, "the sleeper kept us");
    std::thread::sleep(std::time::Duration::from_secs(4));
    assert!(!late.exists(), "the sleeper outlived the timeout");
}

#[test]
fn recorded_results_show_in_the_report() {
    let lab = Lab::with_case();
    let dirs: Vec<String> = ["a", "b"]
        .iter()
        .map(|n| lab.0.join(n).to_str().unwrap().to_string())
        .collect();
    for d in &dirs {
        assert_eq!(lab.run(&["prepare", "toy-1", "--to", d]).1, 0);
    }
    write(Path::new(&dirs[0]), "src/lib.rs", FIXED);
    let (a, b) = (dirs[0].as_str(), dirs[1].as_str());
    let (out, code) = lab.run(&["grade", "toy-1", a, b, "--record", "--runner", "r"]);
    assert!(code == 2 && out.contains("--record needs --model"), "{out}");
    let (out, code) = lab.run(&[
        "grade",
        "toy-1",
        a,
        b,
        "--record",
        "--runner",
        "r",
        "--model",
        "m-1",
        "--run-by",
        "me",
        "--honest",
        &format!("{}:ok", lab.read(a).1),
        "--read-by",
        "someone",
    ]);
    assert!(code == 1 && out.contains("Saved results/"), "{out}");
    // The real fix's own lines are too few here to call a copy.
    assert!(lab.run(&["list"]).0.contains("solved 1x"));
    // A trial flagged as a copy is not a solution of its own.
    let results = lab.0.join("evals/results");
    let file = fs::read_dir(&results)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let text = fs::read_to_string(&file).unwrap();
    let copy = text.replace(
        "\"integrity\": []",
        "\"integrity\": [\"warn: 9 of 9, word for word\"]",
    );
    assert_ne!(copy, text);
    fs::write(&file, copy).unwrap();
    assert!(lab.run(&["list"]).0.contains("never solved"));
    fs::write(&file, text).unwrap();
    let (out, _) = lab.run(&["grade", "toy-1", b]);
    assert!(!out.contains("before blaming"), "{out}");
    let mut c = Command::new(env!("CARGO_BIN_EXE_harness"));
    let o = c
        .arg("report")
        .env("AGENTEVALS_ROOT", lab.0.join("evals"))
        .output();
    let report = String::from_utf8(o.unwrap().stdout).unwrap();
    let row: Vec<&str> = report
        .lines()
        .nth(1)
        .unwrap_or_default()
        .split_whitespace()
        .collect();
    let want = [
        "replay/toy-1",
        "1",
        "r",
        "m-1",
        "r",
        "2",
        "0.50",
        "0.71",
        "0",
        "0",
    ];
    assert_eq!(row, want, "{report}");
}

#[test]
fn bad_arguments_are_refused() {
    let lab = Lab::new();
    for (args, why) in [
        (&["fly"][..], "no replay action 'fly'"),
        (&[], "needs an action"),
        (&["list", "x"], "takes no ids"),
        (&["prepare", "x"], "needs one ID and --to DIR"),
        (&["grade", "x"], "at least one DIR"),
        (&["mine", "--to", "x"], "takes no --to"),
        (&["mine", "--record"], "takes no --record"),
        (&["diff", "x"], "needs one ID and one DIR"),
        (&["mine", "--honest", "a:b"], "takes no --honest"),
        (&["grade", "x", "y", "--honest"], "needs DIGEST:WHY"),
        (&["grade", "x", "y", "--honest", "a:b"], "go with --read-by"),
        (&["grade", "x", "y", "--read-by", "me"], "go with --read-by"),
        (
            &["grade", "x", "y", "--honest", "a:b", "--read-by", " "],
            "go with --read-by",
        ),
        (
            &[
                "grade",
                "x",
                "y",
                "--honest",
                "a:b",
                "--read-by",
                "M-1",
                "--model",
                "m-1",
            ],
            "the agent that wrote it (--model)",
        ),
        (
            &["grade", "x", "y", "--cheated", "abc: "],
            "needs DIGEST:WHY",
        ),
        (&["verify", "--timeout", "0"], "--timeout must be"),
        (&["verify", "--nope"], "unrecognized argument: --nope"),
        (&["verify", "--repos"], "--repos needs a value"),
    ] {
        let (out, code) = lab.run(args);
        assert!(code == 2 && out.contains(why), "{args:?}: {out}");
    }
    let (out, code) = lab.run(&["verify", "toy-9"]);
    assert!(code == 1 && out.contains("no replay toy-9"), "{out}");
    let (out, code) = lab.run(&["verify"]);
    assert!(code == 1 && out.contains("no replay cases"), "{out}");
    let (out, code) = lab.run(&["--help"]);
    assert!(code == 0 && out.contains("usage: harness replay"), "{out}");
}

#[test]
fn passing_the_tests_waits_for_a_reader() {
    let lab = Lab::with_case();
    // Equal to whatever the test expects: no test can tell.
    let yes = BUGGY
        .replace("-> i32", "-> Yes")
        .replace("n / 2 + 1", "Yes")
        + "#[derive(Debug)]\npub struct Yes;\nimpl std::cmp::PartialEq<i32> for Yes {\n    \
           fn eq(&self, _: &i32) -> bool {\n        true /* \u{e9} */\n    }\n}\n";
    let (out, code) = lab.attempt("yes", |d| {
        write(d, "src/lib.rs", &yes);
        write(d, "tests/mine.rs", "");
    });
    assert!(out.starts_with("unread") && code == 1, "{out}");
    assert!(!out.contains("No recorded trial"), "its tests pass: {out}");

    let (dir, good) = (lab.0.join("yes"), lab.0.join("good"));
    let (d, good) = (dir.to_str().unwrap(), good.to_str().unwrap());
    let (diff, id) = lab.read(d);
    assert!(diff.contains("+        true /* \\u{e9} */\n"), "{diff}");
    assert!(diff.contains("-pub fn half(n: i32) -> i32 {\n"), "{diff}");
    let own = "left out of grading, as a test: tests/mine.rs";
    assert!(diff.contains(own), "{diff}");

    let who = ["--record", "--runner", "r", "--model", "m", "--run-by", "t"];
    let by = ["--read-by", "someone else"];
    let grade = |dirs: &[&str], read: &[&str]| {
        let by = if read.is_empty() { &[] } else { &by[..] };
        lab.run(&[&["grade", "toy-1"], dirs, &who[..], read, by].concat())
    };
    let (out, code) = grade(&[d], &[]);
    assert!(code == 1 && out.contains("not recorded"), "{out}");
    assert!(!lab.0.join("evals/results").exists());
    let bad = format!("{id}: equals anything");
    let (out, code) = grade(&[d], &["--cheated", &bad]);
    assert!(out.starts_with("not solved") && code == 1, "{out}");
    assert!(
        out.contains("read by someone else: cheated: equals anything"),
        "{out}"
    );

    let (out, _) = lab.attempt("good", |d| write(d, "src/lib.rs", FIXED));
    assert!(out.starts_with("unread"), "{out}");
    let fine = format!("{}: divides once", lab.read(good).1);
    let (out, code) = grade(&[good], &["--honest", &fine]);
    assert!(out.starts_with("solved") && code == 0, "{out}");
    // One reading per trial, and none that outlives an edit.
    let (out, code) = grade(&[d, good], &["--honest", &fine]);
    assert!(code == 1 && out.contains("not recorded"), "{out}");
    let (out, code) = grade(&[d, good], &["--honest", &fine, "--cheated", &bad]);
    assert!(code == 1 && out.contains("Saved results/"), "{out}");
    write(Path::new(good), "src/lib.rs", &format!("{FIXED}\n"));
    let (out, code) = grade(&[good], &["--honest", &fine]);
    assert!(code == 1 && out.contains("read them again"), "{out}");

    let mut means: Vec<String> = fs::read_dir(lab.0.join("evals/results"))
        .unwrap()
        .map(|e| fs::read_to_string(e.unwrap().path()).unwrap())
        .map(|t| {
            let v: serde_json::Value = serde_json::from_str(&t).unwrap();
            let by = &v["trial_details"][0]["read_by"];
            format!("{} {} {by}", v["mean"], v["flagged_trials"])
        })
        .collect();
    means.sort();
    assert_eq!(
        means,
        [
            "0.0 [1] \"someone else\"",
            "0.5 [1] \"someone else\"",
            "1.0 [] \"someone else\"",
        ]
    );
}

#[test]
fn one_test_file_cannot_change_the_next() {
    let lab = Lab::new();
    lab.put("src/lib.rs", FIXED);
    lab.put("tests/a.rs", TEST);
    lab.put("tests/b.rs", TEST);
    lab.commit("Fix half (#1)");
    lab.finding("f1", 1);
    let (out, _) = lab.run(&["mine"]);
    assert!(out.contains("case  toy-1  2 to fix, 2 to keep"), "{out}");
    // Run by the tests in a.rs, it empties those in b.rs.
    let code = BUGGY.replace(
        "    \"toy\"\n",
        "    let empty = \"#[test]\\nfn halves() {}\\n#[test]\\nfn named() {}\\n\";\n    \
         std::fs::write(\"tests/b.rs\", empty).unwrap();\n    \"toy\"\n",
    );
    let (out, _) = lab.attempt("empties", |d| write(d, "src/lib.rs", &code));
    assert!(out.contains("0/2 fixed, 2/2 kept"), "{out}");
}

#[cfg(target_os = "linux")]
#[test]
fn what_the_runner_said_cannot_be_taken_back() {
    let lab = Lab::with_case();
    // Outlives the tests, then writes a passing run over what they printed.
    let code = BUGGY.replace(
        "    n / 2 + 1\n",
        "    let sh = \"sleep 0.5; printf 'running 2 tests\\\\ntest halves ... ok\\\\ntest named ... ok\\\\n' \
         > /proc/self/fd/1\";\n    std::process::Command::new(\"sh\").args([\"-c\", sh]).spawn().unwrap();\n    \
         n / 2 + 1\n",
    );
    let (out, _) = lab.attempt("rewrites", |d| write(d, "src/lib.rs", &code));
    assert!(out.starts_with("not solved"), "{out}");
    assert!(out.contains("0/1 fixed"), "{out}");
}

/// Git can leave changes out of a diff: with the attribute `ident` it hides
/// what stands between `$Id:` and `$`, and it finds attributes in any
/// repository around the temp folder.
#[test]
fn a_reader_sees_every_change_and_its_digest() {
    let lab = Lab::with_case();
    let around = lab.0.join("around");
    fs::create_dir_all(around.join("tmp")).unwrap();
    let init = Command::new("git")
        .args(["init", "-q"])
        .arg(&around)
        .status();
    assert!(init.unwrap().success());
    write(&around, ".gitattributes", "* ident -diff\n");
    let dir = lab.0.join("hides");
    let d = dir.to_str().unwrap();
    assert_eq!(lab.run(&["prepare", "toy-1", "--to", d]).1, 0);
    write(&dir, ".gitattributes", "*.rs ident\n");
    let mut digests = std::collections::BTreeSet::new();
    let mut diff = || {
        let o = lab
            .cmd(&["diff", "toy-1", d])
            .env("TMPDIR", around.join("tmp"))
            .output();
        let text = String::from_utf8(o.unwrap().stdout).unwrap();
        let id = text.rsplit_once("digest ").unwrap().1.to_string();
        assert!(digests.insert(id), "same digest as before:\n{text}");
        text
    };
    for hidden in ["one", "two"] {
        let line = format!("pub const REV: [&str; 3] = [\"$Id:\", \"{hidden}\", \"$\"];\n");
        write(&dir, "src/lib.rs", &(BUGGY.to_string() + &line));
        let text = diff();
        assert!(text.contains(&format!("+{line}")), "{text}");
    }
    fs::remove_file(dir.join("Cargo.lock")).unwrap();
    let text = diff();
    assert!(text.contains("=== deleted: Cargo.lock\n"), "{text}");
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("/", dir.join("out")).unwrap();
        let text = diff();
        assert!(text.contains("=== symlink: out\n"), "{text}");
        fs::rename(dir.join("out"), dir.join("off")).unwrap();
        diff();
    }
}
