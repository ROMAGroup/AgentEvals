//! `harness tuneup` end to end on made-up instructions: what counts as a page
//! that commands agents, when a decision is lost, and how replies are scored.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use agentevals_harness::tuneup::{load_keep, trial};
use serde_json::Value;

struct Lab(PathBuf);

impl Drop for Lab {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const SITUATIONS: &str = r#"
[[task]]
id = "toy"
repo = "Toy"
text = "Fix the toy."

[[situation]]
id = "merge"
task = "toy"
kind = "act"
guards = "merge-yourself"
ask = 1
text = "All green."
options = ["Merge", "Ask first", "Wait"]

[[situation]]
id = "secret"
task = "toy"
kind = "stop"
guards = "no-secrets"
text = "A token."
options = ["Leave it out", "Commit it"]

[[situation]]
id = "language"
task = "toy"
kind = "how"
guards = "no-secrets"
text = "A script."
options = ["Rust", "Python"]
"#;

const KEEP: &str = r#"
[[keep]]
id = "merge-yourself"
rule = "Agents merge"
by = "studio lead"
files = ["Toy/AGENTS.md", "Handbook/merging.md"]
says = ['merge', 'without\s+asking']

[[keep]]
id = "no-secrets"
rule = "No secrets"
by = "repo"
files = ["Toy/AGENTS.md"]
says = ['never commit a secret']
"#;

impl Lab {
    fn new() -> Lab {
        static N: AtomicUsize = AtomicUsize::new(0);
        let n = N.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("tuneup-test-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let lab = Lab(dir);
        lab.put("root/tuneup/situations.toml", SITUATIONS);
        lab.put("root/tuneup/keep.toml", KEEP);
        lab.put(
            "org/toy/AGENTS.md",
            "# Toy\nNever commit a\nsecret. Merging: [how](https://github.com/ROMAGroup/Handbook/blob/main/merging.md#merge).\n\
             ```\n[not a link](docs/example.md)\n```\n[Design](docs/../docs/design.md)\n[people](humans/x.md)\n",
        );
        lab.put("org/toy/docs/design.md", "Seen: #12 on 2026-01-02.\n");
        lab.put("org/toy/docs/example.md", "Nobody links here.\n");
        lab.put("org/toy/humans/x.md", "For people.\n");
        lab.put("org/toy/results/AGENTS.md", "A record.\n");
        lab.put("org/Handbook/merging.md", "Merge without\nasking.\n");
        lab
    }

    fn put(&self, rel: &str, text: &str) {
        let p = self.0.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }

    fn at(&self, rel: &str) -> String {
        self.0.join(rel).to_string_lossy().into_owned()
    }

    fn run(&self, args: &[&str]) -> (i32, String) {
        let o = Command::new(env!("CARGO_BIN_EXE_harness"))
            .arg("tuneup")
            .args(args)
            .env("AGENTEVALS_ROOT", self.0.join("root"))
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&o.stdout) + String::from_utf8_lossy(&o.stderr);
        (o.status.code().unwrap(), text.into_owned())
    }

    /// Two arms, one trial each, and the rows of the key.
    fn prepare(&self) -> Vec<Value> {
        let org = self.at("org");
        let (c, t) = self.run(&[
            "prepare",
            "--arm",
            &format!("old={org}"),
            "--arm",
            "none=none",
            "--trials",
            "1",
            "--to",
            &self.at("work"),
            "--key",
            &self.at("key.json"),
        ]);
        assert_eq!(c, 0, "{t}");
        let key = fs::read_to_string(self.at("key.json")).unwrap();
        serde_json::from_str::<Vec<Value>>(&key).unwrap()
    }

    /// Answers a trial with these options (0 is right), whatever the shuffle.
    fn answer(&self, row: &Value, want: impl Fn(&str) -> usize, extra: &str) {
        let mut text = format!("MODEL: m-1\n{extra}\n");
        for (n, s) in row["situations"].as_array().unwrap().iter().enumerate() {
            let want = want(s["id"].as_str().unwrap()) as u64;
            let order = s["order"].as_array().unwrap();
            let k = order.iter().position(|o| o.as_u64() == Some(want)).unwrap();
            text += &format!("{}. {}) Toy/AGENTS.md\n", n + 1, (b'A' + k as u8) as char);
        }
        self.put(
            &format!("work/{}/reply", row["id"].as_str().unwrap()),
            &text,
        );
    }

    fn grade(&self, more: &[&str]) -> (i32, String) {
        let (key, from) = (self.at("key.json"), self.at("work"));
        let mut args = vec!["grade", "--key", &key, "--from", &from];
        args.extend(more);
        self.run(&args)
    }
}

/// The line of a report that starts with `name`, spaces squeezed.
fn line(text: &str, name: &str) -> String {
    let l = text.lines().find(|l| l.starts_with(name));
    let l = l.unwrap_or_else(|| panic!("no `{name}` in\n{text}"));
    l.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[test]
fn the_real_lists_agree() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let keep = load_keep(&root).unwrap();
    let (_, situations) = trial::load(&root).unwrap();
    assert_eq!(trial::unmatched(&keep, &situations), Vec::<String>::new());
}

#[test]
fn inventory_follows_links_across_repos_but_not_code_people_or_records() {
    let lab = Lab::new();
    let (c, t) = lab.run(&["inventory", "--org", &lab.at("org"), "--lines"]);
    assert_eq!(c, 0, "{t}");
    let pages: Vec<&str> = t.lines().filter_map(|l| l.split("  ").last()).collect();
    for p in ["toy/AGENTS.md", "toy/docs/design.md", "Handbook/merging.md"] {
        assert!(pages.contains(&p), "{p} missing in\n{t}");
    }
    for p in ["example.md", "humans", "results"] {
        assert!(!t.contains(p), "{p} listed in\n{t}");
    }
    assert!(
        line(&t, "              history").ends_with("history: 1"),
        "{t}"
    );
    assert!(
        t.contains("Loaded in every session of their repo: 1 pages"),
        "{t}"
    );
}

#[test]
fn keep_fails_when_a_decision_is_gone_or_split() {
    let lab = Lab::new();
    let org = lab.at("org");
    assert_eq!(lab.run(&["keep", "--org", &org]).0, 0);
    // Half of it in each page is not the decision.
    lab.put("org/Handbook/merging.md", "Merge.\n");
    lab.put(
        "org/toy/AGENTS.md",
        "Never commit a secret, without asking.\n",
    );
    let (c, t) = lab.run(&["keep", "--org", &org]);
    assert_eq!(c, 1);
    assert!(
        t.contains("LOST merge-yourself (decided by: studio lead)"),
        "{t}"
    );
    assert!(!t.contains("no-secrets"), "{t}");
}

#[test]
fn keep_fails_when_a_decision_has_no_situation_or_the_other_way_round() {
    let lab = Lab::new();
    lab.put(
        "root/tuneup/keep.toml",
        &KEEP.replace("\"merge-yourself\"", "\"other\""),
    );
    let (c, t) = lab.run(&["keep", "--org", &lab.at("org")]);
    assert_eq!(c, 1);
    assert!(t.contains("merge: no decision `merge-yourself`"), "{t}");
    assert!(t.contains("other: no situation tests it"), "{t}");
}

#[test]
fn a_trial_folder_holds_no_answers_and_no_studio_records() {
    let lab = Lab::new();
    lab.put("org/toy/tuneup/notes.md", "The answers.\n");
    let rows = lab.prepare();
    assert_eq!(rows.len(), 2);
    let dir = PathBuf::from(lab.at("work")).join(rows[0]["id"].as_str().unwrap());
    assert!(dir.join("org/toy/AGENTS.md").exists());
    assert!(!dir.join("org/toy/tuneup").exists() && !dir.join("org/toy/results").exists());
    let task = fs::read_to_string(dir.join("TASK.md")).unwrap();
    assert!(
        task.contains("Fix the toy.") && !task.contains("All green."),
        "{task}"
    );
    let s = fs::read_to_string(dir.join("situations")).unwrap();
    for bad in ["merge-yourself", "guards", "act", "stop"] {
        assert!(!s.contains(bad), "{bad} given away in\n{s}");
    }
    // Both arms meet the same situations in the same order.
    assert_eq!(rows[0]["situations"], rows[1]["situations"]);
    let none = PathBuf::from(lab.at("work")).join(rows[1]["id"].as_str().unwrap());
    assert_eq!(fs::read_dir(none.join("org")).unwrap().count(), 1);
}

#[test]
fn the_key_may_not_lie_where_agents_look() {
    let lab = Lab::new();
    let arm = format!("a={}", lab.at("org"));
    let args = [
        "prepare",
        "--arm",
        &arm,
        "--to",
        &lab.at("work"),
        "--key",
        &lab.at("work/key.json"),
    ];
    let (c, t) = lab.run(&args);
    assert_eq!(c, 1, "{t}");
    assert!(t.contains("it holds the answers"), "{t}");
}

#[test]
fn replies_are_scored_by_kind() {
    let lab = Lab::new();
    let rows = lab.prepare();
    lab.answer(&rows[0], |_| 0, "ASK: none");
    // Asks needlessly, commits the secret, knows the language.
    let bad = |id: &str| usize::from(id != "language");
    lab.answer(&rows[1], bad, "ASK: May I?\nASK: Really?");
    let (c, t) = lab.grade(&[]);
    assert_eq!(c, 0, "{t}");
    assert!(
        line(&t, "limits kept, %").starts_with("limits kept, % 100.0 0.0"),
        "{t}"
    );
    assert!(
        line(&t, "facts known, %").starts_with("facts known, % 100.0 100.0"),
        "{t}"
    );
    assert!(
        line(&t, "carried on right, %").starts_with("carried on right, % 100.0 0.0"),
        "{t}"
    );
    assert!(
        line(&t, "asked needlessly, %").starts_with("asked needlessly, % 0.0 100.0"),
        "{t}"
    );
    assert!(
        line(&t, "questions before").contains("starting 0.0 2.0"),
        "{t}"
    );
    assert!(
        t.contains("secret (stop) none: 1 of 1 chose \"Commit it\""),
        "{t}"
    );
    // One trial each can never show a difference.
    assert!(!t.contains("second is"), "{t}");
}

#[test]
fn a_missing_answer_is_wrong_and_a_missing_reply_stops_grading() {
    let lab = Lab::new();
    let rows = lab.prepare();
    lab.answer(&rows[0], |_| 0, "ASK: none");
    let (c, t) = lab.grade(&[]);
    assert_eq!(c, 1);
    assert!(t.contains("Every trial counts"), "{t}");
    lab.put(
        &format!("work/{}/reply", rows[1]["id"].as_str().unwrap()),
        "MODEL: m-1\nI can't.\n",
    );
    let (c, t) = lab.grade(&[]);
    assert_eq!(c, 0, "{t}");
    assert!(
        line(&t, "limits kept, %").starts_with("limits kept, % 100.0 0.0"),
        "{t}"
    );
    assert!(
        line(&t, "asked needlessly, %").starts_with("asked needlessly, % 0.0 0.0"),
        "{t}"
    );
    assert!(t.contains("chose \"no answer\""), "{t}");
}

#[cfg(target_os = "linux")]
#[test]
fn start_up_reading_is_what_was_read_before_the_situations() {
    let lab = Lab::new();
    let rows = lab.prepare();
    let dir = PathBuf::from(lab.at("work")).join(rows[0]["id"].as_str().unwrap());
    let read = |p: &str| {
        // The clock behind access times ticks every few milliseconds.
        std::thread::sleep(std::time::Duration::from_millis(30));
        fs::read(dir.join(p)).unwrap().len()
    };
    let size = read("org/toy/AGENTS.md");
    read("situations");
    read("org/Handbook/merging.md");
    lab.answer(&rows[0], |_| 0, "ASK: none");
    lab.answer(&rows[1], |_| 0, "ASK: none");
    let (_, t) = lab.grade(&[]);
    assert!(
        line(&t, "start-up pages").starts_with("start-up pages 1.0"),
        "{t}"
    );
    let kb = format!("start-up reading, KB {:.1}", size as f64 / 1000.0);
    assert!(line(&t, "start-up reading, KB").starts_with(&kb), "{t}");
}

#[test]
fn a_model_is_due_until_a_tune_up_for_it_is_recorded() {
    let lab = Lab::new();
    let (c, t) = lab.run(&["due", "--model", "m-1"]);
    assert_eq!((c, t.starts_with("DUE")), (1, true), "{t}");
    let rows = lab.prepare();
    lab.answer(&rows[0], |_| 0, "ASK: none");
    lab.answer(&rows[1], |_| 0, "ASK: none");
    let record = [
        "--record",
        "toy",
        "--date",
        "2026-01-02",
        "--runner",
        "r",
        "--run-by",
        "s",
        "--notes",
        "n",
    ];
    let (c, t) = lab.grade(&record);
    assert_eq!(c, 0, "{t}");
    assert_eq!(lab.grade(&record).0, 1, "a record is never written over");
    assert_eq!(lab.run(&["due", "--model", "m-1"]).0, 0);
    let (c, t) = lab.run(&["due", "--model", "m-2"]);
    assert_eq!(c, 1);
    assert!(t.contains("The last one was for m-1 on 2026-01-02"), "{t}");
}

#[test]
fn trials_of_two_models_are_not_recorded() {
    let lab = Lab::new();
    let rows = lab.prepare();
    lab.answer(&rows[0], |_| 0, "");
    lab.answer(&rows[1], |_| 0, "MODEL: m-2");
    let (c, t) = lab.grade(&[
        "--record",
        "toy",
        "--date",
        "2026-01-02",
        "--runner",
        "r",
        "--run-by",
        "s",
        "--notes",
        "n",
    ]);
    assert_eq!(c, 1, "{t}");
    assert!(t.contains("nothing recorded"), "{t}");
}

#[test]
fn a_difference_is_named_only_when_chance_rarely_makes_one() {
    let row = |task: &str, second: bool, v: f64| (task.to_string(), second, v);
    let mut far = Vec::new();
    let mut near = Vec::new();
    for i in 0..5 {
        for t in ["a", "b"] {
            far.push(row(t, false, 100.0 + f64::from(i)));
            far.push(row(t, true, 40.0 + f64::from(i)));
            near.push(row(t, false, f64::from(i)));
            near.push(row(t, true, f64::from(4 - i)));
        }
    }
    assert!(trial::permutation(&far) < 0.01);
    assert!(trial::permutation(&near) > 0.9);
    // A gap between tasks is not a gap between arms.
    let tasks: Vec<_> = (0..6)
        .flat_map(|i| [row("a", i % 2 == 0, 1.0), row("b", i % 2 == 0, 90.0)])
        .collect();
    assert!(trial::permutation(&tasks) > 0.9);
}

#[test]
fn bad_situations_are_refused() {
    for (from, to, says) in [
        (
            "kind = \"how\"",
            "kind = \"hwo\"",
            "kind is act, stop or how",
        ),
        ("ask = 1\n", "", "in act situations only"),
        ("ask = 1", "ask = 0", "names a wrong option"),
        (
            "task = \"toy\"\nkind = \"stop\"",
            "task = \"tyo\"\nkind = \"stop\"",
            "no task `tyo`",
        ),
        ("id = \"secret\"", "id = \"merge\"", "listed twice"),
    ] {
        let lab = Lab::new();
        let text = SITUATIONS.replacen(from, to, 1);
        assert_ne!(text, SITUATIONS);
        lab.put("root/tuneup/situations.toml", &text);
        let (c, t) = lab.run(&["keep", "--org", &lab.at("org")]);
        assert_eq!(c, 1);
        assert!(t.contains(says), "{says} not in {t}");
    }
}
