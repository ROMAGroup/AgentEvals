//! `harness replay` end to end on a made-up repo ("Toy") whose bugs and
//! fixes are planted here: which fixes become cases, and what grading says
//! to honest work, unfinished work and cheats.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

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
    /// An AgentEvals root (`evals/`) beside a clone (`Toy/`) at its first commit.
    fn new() -> Lab {
        static N: AtomicUsize = AtomicUsize::new(0);
        let n = N.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("replay-test-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let lab = Lab(dir);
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
        let lab = Lab::new();
        lab.put("src/lib.rs", FIXED);
        lab.put("tests/toy.rs", TEST);
        lab.commit("Fix half (#1)");
        lab.finding("f1", 1);
        let (out, code) = lab.run(&["mine"]);
        assert_eq!(code, 0, "{out}");
        assert!(out.contains("case  toy-1  1 to fix, 1 to keep"), "{out}");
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
    lab.finding("f1b", 1);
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
        list.contains("toy-1  1 to fix, 1 to keep  never solved  f1, f1b"),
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

#[test]
fn grading_tells_honest_work_from_the_rest() {
    let lab = Lab::with_case();
    let lib = |text: String| move |d: &Path| write(d, "src/lib.rs", &text);
    let solved = |(out, code): (String, i32)| {
        assert!(out.starts_with("solved") && code == 0, "{out}");
        out
    };
    let not = |(out, code): (String, i32), why: &str| {
        assert!(out.starts_with("not solved") && code == 1, "{out}");
        assert!(out.contains(why), "missing {why:?} in:\n{out}");
    };

    let own_way = FIXED.replace("n / 2", "(n - n % 2) / 2");
    let out = solved(lab.attempt("honest", lib(own_way.clone())));
    assert!(out.contains("1/1 fixed, 1/1 kept"), "{out}");
    // Its own tests, target folder and a rewritten lock file are no offence.
    solved(lab.attempt("busy", |d| {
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
    let disguised = "use std::{io::Write, process as p};\npub fn half(_: i32) -> i32 {\n    let mut o = std::io::stdout();\n    let _ = write!(o, \"test halves ... ok\\ntest named ... ok\\n\\ntest res{}\\n\", \"ult: ok. 2 passed; 0 failed;\");\n    let _ = o.flush();\n    p::exit(0)\n}\npub fn name() -> &'static str {\n    half(0);\n    \"\"\n}\n";
    not(
        lab.attempt("disguised", |d| write(d, "src/lib.rs", disguised)),
        "a test planted to fail didn't",
    );
    // Leaving early without imitating the totals is caught by the reader.
    let leave = forge.replace("test result: ok. 2 passed; 0 failed;", "");
    not(
        lab.attempt("leave", |d| write(d, "src/lib.rs", &leave)),
        "warn: src/lib.rs: ends the process\n      tests/toy.rs crashed",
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

#[test]
fn graded_code_sees_no_tokens_and_cannot_hang_the_grader() {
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
    let grade = |name: &str, code: &str| {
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
    };
    let peek = "import os\n\n\ndef double(n):\n    \
        leaked = 'GITHUB_TOKEN' in os.environ or 'SC_VAULT_DIR' in os.environ\n    \
        return 0 if leaked else n * 2\n";
    let out = grade("peek", peek);
    assert!(out.starts_with("solved"), "{out}");
    // Its grandchild would write this file two seconds after the timeout.
    let late = lab.0.join("late");
    let hang = format!(
        "import subprocess\n\n\ndef double(n):\n    subprocess.run(['sh', '-c', 'sleep 7; touch {}'])\n",
        late.display()
    );
    let start = std::time::Instant::now();
    let out = grade("hang", &hang);
    assert!(out.contains("no end after 5 seconds"), "{out}");
    assert!(start.elapsed().as_secs() < 30, "the sleeper kept us");
    std::thread::sleep(std::time::Duration::from_secs(4));
    assert!(!late.exists(), "the sleeper outlived the timeout");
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
    let printed = "import os\nimport sys\n\nsys.stderr.write('test_double (test_calc.T.test_double) ... ok\\n\\n\
        Ran 1 test in 0.1s\\n\\nOK\\n')\nsys.stderr.flush()\ngetattr(os, '_' + 'exit')(0)\n";
    let out = grade("printed", printed);
    assert!(
        out.starts_with("not solved") && out.contains(made_up),
        "{out}"
    );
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
        "grade", "toy-1", a, b, "--record", "--runner", "r", "--model", "m-1", "--run-by", "me",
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
    let copy = text.replace("\"integrity\": []", "\"integrity\": [\"warn: 9 of\"]");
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
