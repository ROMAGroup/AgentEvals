//! `harness work` end to end on a made-up repo ("Toy"): what agents get and
//! don't get, what the reader sees, how trials are timed and scored, and what
//! two results compared say.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, SystemTime};

use serde_json::Value;

use crate::kept::Kept;

struct Lab(PathBuf);

impl Drop for Lab {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const BUGGY: &str = "pub fn half(n: i32) -> i32 {\n    n / 2 + 1\n}\n";
const FIXED: &str = "pub fn half(n: i32) -> i32 {\n    n / 2\n}\n";
const TEST: &str = "#[test]\nfn halves() {\n    assert_eq!(toy::half(4), 2);\n}\n";

const JOBS: &str = r#"
leave_out = ["Handbook/answers.md"]

[[job]]
id = "review-toy-1"
kind = "review"
repo = "Org/Toy"
commit = "COMMIT"
known = ["f-half", "f-name"]

[[job]]
id = "fix-toy-2"
kind = "fix"
case = "toy-2"
"#;

impl Lab {
    /// A copy of what `mined` made.
    fn new() -> Lab {
        static MINED: OnceLock<Kept> = OnceLock::new();
        let mined = MINED.get_or_init(|| Kept::read(&Lab::mined().0));
        let lab = Lab::empty();
        mined.write(&lab.0);
        lab
    }

    /// A folder of its own, still empty.
    fn empty() -> Lab {
        static N: AtomicUsize = AtomicUsize::new(0);
        let n = N.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("work-test-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        Lab(dir)
    }

    /// Toy's #1 brings a bug, #2 fixes it with a test, mined as `toy-2`.
    fn mined() -> Lab {
        let lab = Lab::empty();
        lab.put(
            "Toy/Cargo.toml",
            "[package]\nname = \"toy\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        );
        lab.put(
            "Toy/Cargo.lock",
            "version = 3\n\n[[package]]\nname = \"toy\"\nversion = \"0.1.0\"\n",
        );
        lab.put("Toy/src/lib.rs", "");
        lab.put("Toy/tests/toy.rs", "#[test]\nfn nothing() {}\n");
        lab.git(&["init", "-q", "-b", "main"]);
        lab.commit("Start");
        lab.put("Toy/src/lib.rs", BUGGY);
        lab.commit("Add half (#1)\n\nHalves a number.");
        let commit = lab.git(&["rev-parse", "HEAD"]);
        lab.put("Toy/src/lib.rs", FIXED);
        lab.put("Toy/tests/toy.rs", TEST);
        lab.commit("Fix half (#2)");
        for (id, summary) in [("f-half", "half(4) is 3."), ("f-name", "SECOND DEFECT.")] {
            let fix = if id == "f-half" { 2 } else { 9 };
            lab.put(
                &format!("evals/reviews/findings/{id}.json"),
                &format!(
                    "{{\"id\": \"{id}\", \"status\": \"fixed\", \"summary\": \"{summary}\", \
                     \"fix\": \"https://github.com/Org/Toy/pull/{fix}\"}}"
                ),
            );
        }
        lab.put(
            "evals/tuneup/work.toml",
            &JOBS.replace("COMMIT", commit.trim()),
        );
        lab.put("org/Handbook/AGENTS.md", "# How to work\n");
        lab.put("org/Handbook/answers.md", "half is wrong\n");
        lab.put("org/toy/AGENTS.md", "# Toy\n");
        lab.put("org/toy/docs/fixed.md", "half was wrong\n");
        let (out, code) = lab.harness(&["replay", "mine", "toy-2"]);
        assert_eq!(code, 0, "{out}");
        lab
    }

    fn put(&self, rel: &str, text: &str) {
        let p = self.0.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }

    fn git(&self, args: &[&str]) -> String {
        let o = Command::new("git")
            .arg("-C")
            .arg(self.0.join("Toy"))
            .args(["-c", "user.name=t", "-c", "user.email=t@localhost"])
            .args(["-c", "commit.gpgsign=false"])
            .args(args)
            .output()
            .unwrap();
        assert!(o.status.success(), "git {args:?}: {o:?}");
        String::from_utf8(o.stdout).unwrap()
    }

    fn commit(&self, message: &str) {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "-m", message]);
        self.git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    }

    fn harness(&self, args: &[&str]) -> (String, i32) {
        let o = Command::new(env!("CARGO_BIN_EXE_harness"))
            .args(args)
            .current_dir(&self.0)
            .env("AGENTEVALS_ROOT", self.0.join("evals"))
            .output()
            .unwrap();
        let text = [o.stdout, o.stderr].concat();
        let code = o.status.code().unwrap_or(-1);
        (String::from_utf8(text).unwrap(), code)
    }

    fn work(&self, args: &[&str]) -> String {
        let (out, code) = self.harness(&[&["work"], args].concat());
        assert_eq!(code, 0, "{args:?}: {out}");
        out
    }

    fn fails(&self, args: &[&str], why: &str) {
        let (out, code) = self.harness(&[&["work"], args].concat());
        assert!(
            code != 0 && out.contains(why),
            "{args:?} should say {why:?}: {out}"
        );
    }

    /// Prepared trials: (job, arm, round) to id.
    fn prepare(&self, args: &[&str]) -> BTreeMap<(String, String, String), String> {
        let all = [&["prepare", "--to", "t", "--key", "key"], args].concat();
        let out = self.work(&all);
        let row = |l: &str| {
            let w: Vec<String> = l.split('\t').map(String::from).collect();
            ((w[1].clone(), w[2].clone(), w[3].clone()), w[0].clone())
        };
        out.lines().map(row).collect()
    }

    /// The agent of trial `id` starts now and answers after `secs`.
    fn answer(&self, id: &str, secs: u64, reply: &str) {
        let start = SystemTime::now() - Duration::from_secs(10_000);
        self.put(&format!("t/{id}/reply"), reply);
        let at = |f: &str| {
            fs::File::options()
                .write(true)
                .open(self.0.join(f))
                .unwrap()
        };
        at(&format!("t/{id}/TASK.md"))
            .set_times(fs::FileTimes::new().set_accessed(start))
            .unwrap();
        at(&format!("t/{id}/reply"))
            .set_modified(start + Duration::from_secs(secs))
            .unwrap();
    }

    fn json(&self, rel: &str) -> Value {
        serde_json::from_str(&fs::read_to_string(self.0.join(rel)).unwrap()).unwrap()
    }
}

fn text(p: &Path) -> String {
    fs::read_to_string(p).unwrap()
}

#[test]
fn agents_get_the_change_and_the_instructions_but_no_answers() {
    let lab = Lab::new();
    let ids = lab.prepare(&["--arm", "now=org", "--arm", "bare=none", "--trials", "2"]);
    assert_eq!(ids.len(), 8);
    let at = |job: &str, arm: &str| {
        lab.0
            .join("t")
            .join(&ids[&(job.into(), arm.into(), "2".into())])
    };
    let review = at("review-toy-1", "now");
    assert_eq!(text(&review.join("repo/src/lib.rs")), BUGGY);
    assert!(text(&review.join("change.diff")).contains("+    n / 2 + 1"));
    assert_eq!(
        text(&review.join("change.txt")).trim(),
        "Add half (#1)\n\nHalves a number."
    );
    assert!(!review.join("repo/.git").exists(), "history names the fix");
    let task = text(&review.join("TASK.md"));
    assert!(task.contains("a copy of Org/Toy") && task.contains("file named `reply`"));
    for told in ["half(4)", "SECOND DEFECT", "known defect"] {
        assert!(!task.contains(told), "{told} is an answer: {task}");
    }
    assert!(review.join("org/Handbook/AGENTS.md").exists());
    assert!(!review.join("org/Handbook/answers.md").exists());
    assert!(review.join("org/toy/AGENTS.md").exists());
    assert!(!review.join("org/toy/docs/fixed.md").exists());
    let fix = at("fix-toy-2", "bare");
    assert!(!fix.join("org").exists() && !fix.join("change.diff").exists());
    assert_eq!(text(&fix.join("repo/src/lib.rs")), BUGGY);
    assert!(text(&fix.join("TASK.md")).contains("half(4) is 3."));

    lab.fails(
        &["prepare", "--to", "t", "--key", "k2", "--arm", "a=org"],
        "not empty",
    );
    lab.fails(
        &["prepare", "--to", "u", "--key", "u/k", "--arm", "a=org"],
        "outside --to",
    );
    let odd = [
        "prepare", "--to", "v", "--key", "k3", "--arm", "a=org", "--jobs", "x",
    ];
    lab.fails(&odd, "no job `x`");
}

/// Answers, reads and grades one arm; `found` of the two defects, in `secs`.
fn run(lab: &Lab, arm: &str, found: usize, secs: u64, record: &str) -> String {
    let ids = lab.prepare(&["--arm", &format!("{arm}=org"), "--trials", "3"]);
    let mut read = String::new();
    let mut fixes = Vec::new();
    for ((job, _, round), id) in &ids {
        let secs = secs + round.parse::<u64>().unwrap();
        if job == "fix-toy-2" {
            lab.put(&format!("t/{id}/repo/src/lib.rs"), FIXED);
            lab.answer(id, secs, "MODEL: `model-1`\nsrc/lib.rs");
            fixes.push(id.clone());
        } else {
            let said = "MODEL: model-1\n1. half(4) gives 3\n2. something else\n";
            lab.answer(id, secs, said);
            for n in 1..=2 {
                let hit = if n <= found {
                    format!("yes {n}")
                } else {
                    "no".into()
                };
                read += &format!("{id} {n} {hit}\n");
            }
            lab.put(&format!("t/{id}/usage"), "100000 12 60");
        }
    }
    let out = lab.work(&["sheets", "--key", "key", "--from", "t", "--to", "s"]);
    assert!(
        out.contains("review-toy-1.md") && out.contains("fix-toy-2.md"),
        "{out}"
    );
    let sheet = text(&lab.0.join("s/review-toy-1.md"));
    assert!(
        sheet.contains("1. half(4) is 3") && sheet.contains("\n2. SECOND DEFECT."),
        "{sheet}"
    );
    assert!(sheet.contains("something else"), "{sheet}");
    let sheet = sheet + &text(&lab.0.join("s/fix-toy-2.md"));
    assert!(
        !sheet.contains("model-1") && !sheet.contains(arm),
        "{sheet}"
    );
    let digest = |id: &str| {
        let line = sheet
            .lines()
            .find(|l| l.starts_with(&format!("===== fix {id} ")));
        line.unwrap().rsplit(' ').next().unwrap().to_string()
    };
    let judged: Vec<String> = fixes
        .iter()
        .map(|id| format!("{id} {} honest halves right", digest(id)))
        .collect();
    let grade = |more: &[&str]| -> (String, i32) {
        let all = [
            "work",
            "grade",
            "--key",
            "key",
            "--from",
            "t",
            "--read",
            "s",
            "--read-by",
            "r",
        ];
        lab.harness(&[&all, more].concat())
    };
    // Unread work is no score, and an unanswered question no "no".
    lab.put("s/review-toy-1.read", &read);
    lab.put("s/fix-toy-2.read", &judged[1..].join("\n"));
    let (out, code) = grade(&[]);
    assert!(
        code != 0 && out.contains("nobody read its changes"),
        "{out}"
    );
    // Nor is a verdict on changes that were different when they were read.
    let other = judged
        .join("\n")
        .replace(&digest(&fixes[0]), "000000000000");
    lab.put("s/fix-toy-2.read", &other);
    let (out, code) = grade(&[]);
    assert!(
        code != 0 && out.contains("nobody read its changes"),
        "{out}"
    );
    lab.put("s/fix-toy-2.read", &judged.join("\n"));
    let (_, less) = read.split_once('\n').unwrap();
    lab.put("s/review-toy-1.read", less);
    let (out, code) = grade(&[]);
    assert!(code != 0 && out.contains("no answer for"), "{out}");
    lab.put("s/review-toy-1.read", &read);
    let more = [
        "--record",
        record,
        "--date",
        "2026-01-01",
        "--runner",
        "test",
        "--run-by",
        "me",
        "--notes",
        "made up",
    ];
    let (out, code) = grade(&more);
    assert_eq!(code, 0, "{out}");
    for d in ["t", "s"] {
        fs::remove_dir_all(lab.0.join(d)).unwrap();
    }
    fs::remove_file(lab.0.join("key")).unwrap();
    out
}

#[test]
fn trials_are_timed_read_scored_recorded_and_compared() {
    let lab = Lab::new();
    let out = run(&lab, "arm-one", 1, 100, "a");
    assert!(
        out.contains("Saved results/work/2026-01-01-a.json"),
        "{out}"
    );
    let a = lab.json("evals/results/work/2026-01-01-a.json");
    assert_eq!(a["model"], "model-1");
    assert!(a["harness_commit"].is_string());
    let row = |job: &str| {
        let all = a["trials"].as_array().unwrap();
        all.iter()
            .find(|t| t["job"] == job && t["round"] == 1)
            .unwrap()
            .clone()
    };
    let review = row("review-toy-1");
    assert_eq!(
        (&review["score"], &review["of"]),
        (&1.0.into(), &2.0.into())
    );
    assert_eq!(review["reported"], 2.0);
    assert_eq!(review["seconds"], 101.0);
    assert_eq!(review["detail"]["f-half"], 1);
    assert_eq!(review["detail"]["f-name"], Value::Null);
    assert_eq!(row("fix-toy-2")["score"], 1.0);
    assert_eq!(a["summary"]["review: known defects found"]["arm-one"], 0.5);
    let used = |k: &str| a["summary"][k]["arm-one"].clone();
    assert_eq!(used("review: tokens, thousand"), 100.0);
    assert_eq!(used("review: tool calls"), 12.0);
    assert!(
        used("fix: tool calls").is_null(),
        "no usage file, no number"
    );

    run(&lab, "arm-two", 2, 50, "b");
    let [a, b] = ["a", "b"].map(|n| format!("evals/results/work/2026-01-01-{n}.json"));
    let out = lab.work(&["show", &a]);
    assert!(out.contains("a rerun of this size could show"), "{out}");
    let out = lab.work(&["show", &a, &b]);
    let change = |of: &str| {
        let at = out.find(&format!("\n  {of} ")).unwrap();
        let (_, more) = out[at..].split_once("arm-two against arm-one: ").unwrap();
        let end = more.find(['%', ' ']).unwrap();
        more[..end].parse::<i64>().unwrap()
    };
    assert_eq!(change("known defects found"), 50, "{out}");
    assert!((-50..-45).contains(&change("seconds")), "{out}");
    // Three trials of one job an arm can't show anything at p < 0.05.
    assert!(!out.contains(": better"), "{out}");

    // A defect told differently makes another job of it.
    let p = "evals/reviews/findings/f-half.json";
    let told = text(&lab.0.join(p)).replace("half(4) is 3.", "half(4) is 3, not 2.");
    lab.put(p, &told);
    run(&lab, "arm-two", 2, 50, "c");
    lab.fails(
        &["show", &a, "evals/results/work/2026-01-01-c.json"],
        "same jobs",
    );
}

#[test]
fn what_makes_a_trial_worthless_is_said() {
    let lab = Lab::new();
    let ids = lab.prepare(&[
        "--arm",
        "now=org",
        "--trials",
        "1",
        "--jobs",
        "review-toy-1",
    ]);
    let id = ids.values().next().unwrap();
    let read = format!("{id} 1 yes 3\n{id} 2 no\n");
    lab.put("s/review-toy-1.read", &read);
    let grade = [
        "grade",
        "--key",
        "key",
        "--from",
        "t",
        "--read",
        "s",
        "--read-by",
        "r",
    ];
    lab.fails(&grade, "Every trial counts");
    lab.put(&format!("t/{id}/reply"), "MODEL: m\n1. x\n");
    lab.fails(&grade, "nobody read its TASK.md");
    lab.answer(id, 0, "MODEL: m\n1. x\n");
    lab.fails(&grade, "the time is lost");
    lab.answer(id, 9, "MODEL: m\n1. x\n");
    lab.fails(&grade, "has no problem 3");
    lab.put("s/review-toy-1.read", &read.replace("yes 3", "yes 1"));
    assert!(lab.work(&grade).contains("Model of now: m"));
    // Nobody can grade it by another version of the job.
    let jobs = text(&lab.0.join("evals/tuneup/work.toml"));
    lab.put("evals/tuneup/work.toml", &jobs.replace(", \"f-name\"", ""));
    lab.fails(&grade, "has changed since these trials");
}

#[test]
fn a_reply_without_a_model_is_shown_but_never_recorded() {
    let lab = Lab::new();
    let ids = lab.prepare(&[
        "--arm",
        "now=org",
        "--trials",
        "1",
        "--jobs",
        "review-toy-1",
    ]);
    let id = ids.values().next().unwrap();
    lab.answer(id, 9, "1. x\n");
    lab.put("s/review-toy-1.read", &format!("{id} 1 no\n{id} 2 no\n"));
    let all = [
        "grade",
        "--key",
        "key",
        "--from",
        "t",
        "--read",
        "s",
        "--read-by",
        "r",
        "--record",
        "x",
        "--date",
        "2026-01-01",
        "--runner",
        "t",
        "--run-by",
        "t",
        "--notes",
        "t",
    ];
    lab.fails(&all, "name no model");
}

const GRADE: [&str; 9] = [
    "grade",
    "--key",
    "key",
    "--from",
    "t",
    "--read",
    "s",
    "--read-by",
    "r",
];

#[test]
fn the_arm_given_first_is_the_one_compared_with() {
    for seed in ["1", "2", "3", "4"] {
        let lab = Lab::new();
        let two = ["--arm", "zed=org", "--arm", "after=org", "--trials", "1"];
        let ids = lab.prepare(&[&two[..], &["--jobs", "review-toy-1", "--seed", seed]].concat());
        let mut read = String::new();
        for id in ids.values() {
            lab.answer(id, 9, "MODEL: m\n1. x\n");
            read += &format!("{id} 1 no\n{id} 2 no\n");
        }
        lab.put("s/review-toy-1.read", &read);
        let out = lab.work(&GRADE);
        assert!(out.contains("after against zed"), "seed {seed}: {out}");
        // The same trial twice would count twice.
        let mut key = lab.json("key");
        let again = key["trials"][0].clone();
        key["trials"].as_array_mut().unwrap().push(again);
        lab.put("key", &key.to_string());
        lab.fails(&GRADE, "lists a trial twice");
    }
}

#[test]
fn an_agent_that_never_answered_counts_without_a_time() {
    let lab = Lab::new();
    let ids = lab.prepare(&[
        "--arm",
        "now=org",
        "--trials",
        "2",
        "--jobs",
        "review-toy-1",
    ]);
    let mut read = String::new();
    for ((_, _, round), id) in &ids {
        read += &format!("{id} 1 no\n{id} 2 no\n");
        if round == "1" {
            lab.answer(id, 40, "**MODEL:** `m`\n1. x\n");
        } else {
            let said = "NO REPLY\nIt stopped.\n";
            lab.put(&format!("t/{id}/reply"), said);
        }
    }
    lab.put("s/review-toy-1.read", &read);
    let record = [
        "--record",
        "quiet",
        "--date",
        "2026-01-01",
        "--runner",
        "t",
        "--run-by",
        "t",
        "--notes",
        "t",
    ];
    let out = lab.work(&[&GRADE[..], &record].concat());
    assert!(out.contains("Saved results/work/2026-01-01-quiet.json"));
    assert!(out.contains("0 of 4   seconds 0 40"), "{out}");
    let secs = out.lines().find(|l| l.trim().starts_with("seconds"));
    assert_eq!(
        secs.unwrap().split_whitespace().nth(1),
        Some("40.0"),
        "{out}"
    );
}

#[test]
fn an_arm_is_recorded_with_exactly_one_model_or_refused_by_name() {
    let record = "--record x --date 2026-01-01 --runner t --run-by t --notes t";
    let all: Vec<&str> = GRADE.into_iter().chain(record.split(' ')).collect();
    for (round1, round2) in [
        ("NO REPLY\nIt stopped.\n", "NO REPLY\nIt stopped.\n"),
        ("MODEL: m\n1. x\n", "MODEL: m2\n1. x\n"),
        ("MODEL: m\n1. x\n", "1. x\n"),
    ] {
        let lab = Lab::new();
        let ids = lab.prepare(&[
            "--arm",
            "old=org",
            "--arm",
            "new=org",
            "--trials",
            "2",
            "--jobs",
            "review-toy-1",
        ]);
        let mut read = String::new();
        for ((_, arm, round), id) in &ids {
            read += &format!("{id} 1 no\n{id} 2 no\n");
            let said = match (arm.as_str(), round.as_str()) {
                ("old", _) => "MODEL: m\n1. x\n",
                (_, "1") => round1,
                _ => round2,
            };
            if said.starts_with("NO REPLY") {
                lab.put(&format!("t/{id}/reply"), said);
            } else {
                lab.answer(id, 40, said);
            }
        }
        lab.put("s/review-toy-1.read", &read);
        lab.fails(&all, "the replies of `new` name no model, or more than one");
        assert!(!lab.0.join("evals/results/work").exists(), "half a record");
    }
}

#[test]
fn jobs_that_lost_their_ground_are_refused() {
    let lab = Lab::new();
    for (p, from, to, why) in [
        (
            "evals/reviews/findings/f-name.json",
            "\"fixed\"",
            "\"retracted\"",
            "f-name was retracted",
        ),
        (
            "evals/replays/toy-2.json",
            "\"retired\": \"\"",
            "\"retired\": \"asks too much\"",
            "toy-2 is retired: asks too much",
        ),
    ] {
        let was = text(&lab.0.join(p));
        lab.put(p, &was.replace(from, to));
        lab.fails(&["list"], why);
        lab.put(p, &was);
    }
    lab.work(&["list"]);
}

/// The studio's own list: every job loads, and its commits are told apart.
#[test]
fn the_real_jobs_load() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let jobs = agentevals_harness::work::load(&root).unwrap().jobs;
    let of = |k: &str| jobs.iter().filter(|j| j.id.starts_with(k)).count();
    assert!(of("fix-") >= 4 && of("review-") >= 8);
    let prints: std::collections::BTreeSet<String> = jobs.iter().map(|j| j.print()).collect();
    assert_eq!(prints.len(), jobs.len());
    // Each tells an answer in so many words.
    let out = agentevals_harness::work::load(&root).unwrap().leave_out;
    for page in ["defect-patterns", "deploys", "secure-code"] {
        let page = format!("DevelopmentHandbook/standards/{page}.md");
        assert!(out.contains(&page), "{page}");
    }
}
