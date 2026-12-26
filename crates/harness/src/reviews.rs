//! The review ledger, as `harness/reviews.py` reads it: findings, review
//! batches, approvals, their checks, and `defects`.

use crate::pyval::{float_repr, list_repr, str_repr};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

const FINDING_SCHEMA: &str = "roma.review-finding/1";
const BATCH_SCHEMA: &str = "roma.review-batch/1";

#[derive(Clone, Copy, PartialEq)]
enum Ty {
    Str,
    Int,
    List,
    Dict,
}

impl Ty {
    fn name(self) -> &'static str {
        match self {
            Ty::Str => "str",
            Ty::Int => "int",
            Ty::List => "list",
            Ty::Dict => "dict",
        }
    }
}

use Ty::{Dict, Int, List, Str};

const FINDING_FIELDS: [(&str, Ty); 16] = [
    ("schema", Str),
    ("id", Str),
    ("found_on", Str),
    ("repo", Str),
    ("pr", Int),
    ("author_session", Str),
    ("author_model", Str),
    ("kind", Str),
    ("severity", Str),
    ("caught_by", Str),
    ("how", Str),
    ("status", Str),
    ("summary", Str),
    ("fix", Str),
    ("issue", Str),
    ("reviewer", Str),
];
const BATCH_FIELDS: [(&str, Ty); 5] = [
    ("schema", Str),
    ("id", Str),
    ("reviewed_on", Str),
    ("reviewer", Str),
    ("prs", List),
];
const PR_FIELDS: [(&str, Ty); 4] = [
    ("repo", Str),
    ("pr", Int),
    ("author_session", Str),
    ("author_model", Str),
];
/// Allowed values, sorted as Python's `sorted()` prints them.
const CHOICES: [(&str, &[&str]); 5] = [
    (
        "kind",
        &[
            "ci",
            "cross-repo",
            "data-loss",
            "docs-wrong",
            "logic-bug",
            "performance",
            "security",
            "test-gap",
            "weakened-check",
        ],
    ),
    ("severity", &["high", "low", "medium"]),
    (
        "caught_by",
        &[
            "author-later",
            "ci",
            "independent-review",
            "production",
            "user",
        ],
    ),
    (
        "how",
        &[
            "existing-tests",
            "fuzz",
            "manual-run",
            "new-test",
            "read",
            "red-team",
        ],
    ),
    ("status", &["confirmed", "fixed", "retracted", "wont-fix"]),
];

/// A JSON int as Python's `json` reads it (no `.`, `e` or `E`), as the
/// text `str()` gives; `None` for anything else. Big ints stay exact.
fn int_text(v: &Value) -> Option<String> {
    let Value::Number(n) = v else { return None };
    let s = n.as_str();
    if s.contains(['.', 'e', 'E']) {
        return None;
    }
    Some(if s == "-0" { "0".into() } else { s.into() })
}

fn s<'a>(o: &'a Map<String, Value>, k: &str) -> &'a str {
    o[k].as_str().expect("checked as str")
}

fn int(o: &Map<String, Value>, k: &str) -> String {
    int_text(&o[k]).expect("checked as int")
}

/// `_check`: every field present with its type, and no others.
fn check_fields(o: &Map<String, Value>, fields: &[(&str, Ty)], at: &str) -> Vec<String> {
    let mut errs = Vec::new();
    for &(k, t) in fields {
        let ok = match (o.get(k), t) {
            (None, _) => {
                errs.push(format!("{at}: missing `{k}`"));
                continue;
            }
            (Some(v), Str) => v.is_string(),
            (Some(v), Int) => int_text(v).is_some(),
            (Some(v), List) => v.is_array(),
            (Some(v), Dict) => v.is_object(),
        };
        if !ok {
            errs.push(format!("{at}: `{k}` must be {}", t.name()));
        }
    }
    for k in o.keys() {
        if !fields.iter().any(|(f, _)| f == k) {
            errs.push(format!("{at}: unknown field `{k}`"));
        }
    }
    errs
}

fn validate_finding(f: &Map<String, Value>, at: &str) -> Vec<String> {
    let mut errs = check_fields(f, &FINDING_FIELDS, at);
    if !errs.is_empty() {
        return errs;
    }
    if s(f, "schema") != FINDING_SCHEMA {
        errs.push(format!("{at}: schema must be {FINDING_SCHEMA}"));
    }
    for (k, allowed) in CHOICES {
        if !allowed.contains(&s(f, k)) {
            errs.push(format!(
                "{at}: `{k}` is {}; one of {}",
                str_repr(s(f, k)),
                list_repr(allowed)
            ));
        }
    }
    if s(f, "status") == "fixed" && s(f, "fix").is_empty() {
        errs.push(format!("{at}: status `fixed` needs the fix PR in `fix`"));
    }
    if !s(f, "repo").contains('/') {
        errs.push(format!("{at}: `repo` must be owner/name"));
    }
    errs
}

fn validate_batch(b: &Map<String, Value>, at: &str) -> Vec<String> {
    let mut errs = check_fields(b, &BATCH_FIELDS, at);
    if !errs.is_empty() {
        return errs;
    }
    if s(b, "schema") != BATCH_SCHEMA {
        errs.push(format!("{at}: schema must be {BATCH_SCHEMA}"));
    }
    for (i, p) in b["prs"].as_array().expect("checked").iter().enumerate() {
        let w = format!("{at} prs[{i}]");
        match p {
            Value::Object(p) => errs.extend(check_fields(p, &PR_FIELDS, &w)),
            _ => errs.push(format!("{w}: must be an object")),
        }
    }
    errs
}

/// Names in `dir` ending in `.json`, sorted as Python sorts them;
/// pathlib's glob includes dot files and folders.
fn names(dir: &Path) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .filter_map(|e| e.file_name().into_string().ok())
                .filter(|n| n.ends_with(".json"))
                .collect()
        })
        .unwrap_or_default();
    out.sort();
    out
}

/// `Path.stem`: the name less its last suffix, which needs a dot that is
/// neither the first nor the last character.
fn stem(name: &str) -> &str {
    match name.rfind('.') {
        Some(i) if i > 0 && i < name.len() - 1 => &name[..i],
        _ => name,
    }
}

/// Reads one ledger file as `json.loads(p.read_text())`. The error text
/// for bad JSON differs from Python's (README, Known differences).
fn read(path: &Path, name: &str) -> Result<Value, String> {
    if path.is_dir() {
        return Err(format!(
            "{name}: [Errno 21] Is a directory: {}",
            str_repr(&path.to_string_lossy())
        ));
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("{name}: {e}"))?;
    serde_json::from_str(&text).map_err(|e| format!("{name}: {e}"))
}

pub struct Ledger {
    pub findings: Vec<Map<String, Value>>,
    pub batches: Vec<Map<String, Value>>,
    pub errors: Vec<String>,
}

/// `reviews.load()`: findings and batches; errors make `check` fail.
pub fn load(root: &Path) -> Ledger {
    let mut l = Ledger {
        findings: Vec::new(),
        batches: Vec::new(),
        errors: Vec::new(),
    };
    let mut ids = BTreeSet::new();
    for (kind, folder) in [("finding", "findings"), ("batch", "batches")] {
        let dir = root.join(folder);
        for name in names(&dir) {
            let obj = match read(&dir.join(&name), &name) {
                Ok(v) => v,
                Err(e) => {
                    l.errors.push(e);
                    continue;
                }
            };
            let Value::Object(obj) = obj else {
                l.errors.push(format!("{name}: must be an object"));
                continue;
            };
            let mut e = if kind == "finding" {
                validate_finding(&obj, &name)
            } else {
                validate_batch(&obj, &name)
            };
            if e.is_empty() && s(&obj, "id") != stem(&name) {
                e = vec![format!(
                    "{name}: `id` must equal the file name ({})",
                    stem(&name)
                )];
            }
            if e.is_empty() && !ids.insert((kind, s(&obj, "id").to_string())) {
                e = vec![format!("{name}: duplicate id")];
            }
            if e.is_empty() {
                if kind == "finding" {
                    l.findings.push(obj);
                } else {
                    l.batches.push(obj);
                }
            }
            l.errors.extend(e);
        }
    }
    let reviewed = reviewed_prs(&l.batches);
    for f in &l.findings {
        if !reviewed.contains(&pr_key(f)) {
            l.errors.push(format!(
                "{}: {}#{} is in no review batch; add it to the batch that found it so the \
                 rate has a denominator",
                s(f, "id"),
                s(f, "repo"),
                int(f, "pr")
            ));
        }
    }
    l
}

const APPROVAL_SCHEMA: &str = "roma.review-approval/1";
const APPROVAL_FIELDS: [(&str, Ty); 10] = [
    ("schema", Str),
    ("repo", Str),
    ("pr", Int),
    ("head_sha", Str),
    ("reviewer", Str),
    ("reviewed_at", Str),
    ("result", Str),
    ("notes", Str),
    // Optional, so only checked where they are given. What `evidence` holds is
    // compared with GitHub by the handbook's tools/review_record.py.
    ("review_kind", Str),
    ("evidence", Dict),
];
const APPROVAL_OPTIONAL: [&str; 2] = ["review_kind", "evidence"];
const REVIEW_KINDS: [&str; 2] = ["independent", "same-session"];

/// `approval_name`: the file name the gate looks up, less `.json`.
fn approval_name(a: &Map<String, Value>) -> String {
    let own = match a.get("review_kind") {
        Some(k) if k == "same-session" => "-same-session",
        _ => "",
    };
    format!(
        "{}-{}-{}{own}",
        s(a, "repo").replace('/', "-").to_lowercase(),
        int(a, "pr"),
        s(a, "head_sha").chars().take(12).collect::<String>()
    )
}

/// `str.strip() == ""`: Python also strips U+001C to U+001F.
fn blank(text: &str) -> bool {
    text.chars()
        .all(|c| c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c))
}

/// Python's `\d`: any decimal digit, as the regex crate's Unicode `\d` is.
fn is_utc_time(text: &str) -> bool {
    regex::Regex::new(r"\A\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ\z")
        .expect("a fixed pattern")
        .is_match(text)
}

fn validate_approval(a: &Map<String, Value>, at: &str) -> Vec<String> {
    let mut fields = APPROVAL_FIELDS.to_vec();
    fields.retain(|(f, _)| !APPROVAL_OPTIONAL.contains(f) || a.contains_key(*f));
    let mut errs = check_fields(a, &fields, at);
    if !errs.is_empty() {
        return errs;
    }
    if s(a, "schema") != APPROVAL_SCHEMA {
        errs.push(format!("{at}: schema must be {APPROVAL_SCHEMA}"));
    }
    let sha = s(a, "head_sha");
    if sha.len() != 40 || !sha.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        errs.push(format!(
            "{at}: `head_sha` must be a full 40-character commit id"
        ));
    }
    if !["pass", "changes-requested"].contains(&s(a, "result")) {
        errs.push(format!(
            "{at}: `result` is {}; pass or changes-requested",
            str_repr(s(a, "result"))
        ));
    }
    if !is_utc_time(s(a, "reviewed_at")) {
        errs.push(format!(
            "{at}: `reviewed_at` must be UTC like 2026-12-12T09:30:00Z"
        ));
    }
    if !s(a, "repo").contains('/') {
        errs.push(format!("{at}: `repo` must be owner/name"));
    }
    let kind = a
        .get("review_kind")
        .map_or("independent", |k| k.as_str().expect("checked as str"));
    if !REVIEW_KINDS.contains(&kind) {
        errs.push(format!(
            "{at}: `review_kind` is {}; one of {}",
            str_repr(kind),
            list_repr(&REVIEW_KINDS)
        ));
    }
    if kind == "same-session" && blank(s(a, "notes")) {
        errs.push(format!(
            "{at}: a same-session review needs `notes` on what was run"
        ));
    }
    errs
}

/// The errors of `reviews.load_approvals()`. Every entry of `approvals/`
/// but its README is read, whatever its name: the gate looks records up by
/// name, so a misnamed one must fail here.
pub fn approval_errors(root: &Path) -> Vec<String> {
    let dir = root.join("approvals");
    let mut entries: Vec<(String, PathBuf)> = std::fs::read_dir(&dir)
        .map(|rd| {
            rd.flatten()
                .map(|e| {
                    let name = e.file_name();
                    (name.to_string_lossy().into_owned(), dir.join(name))
                })
                .filter(|(name, _)| name != "README.md")
                .collect()
        })
        .unwrap_or_default();
    entries.sort();
    let mut errs = Vec::new();
    for (name, path) in entries {
        match read(&path, &name) {
            Err(e) => errs.push(e),
            Ok(Value::Object(a)) => {
                let e = validate_approval(&a, &name);
                if e.is_empty() && name != format!("{}.json", approval_name(&a)) {
                    errs.push(format!(
                        "{name}: must be named {}.json or the gate won't find it",
                        approval_name(&a)
                    ));
                }
                errs.extend(e);
            }
            Ok(_) => errs.push(format!("{name}: must be an object")),
        }
    }
    errs
}

fn pr_key(o: &Map<String, Value>) -> (String, String) {
    (s(o, "repo").to_lowercase(), int(o, "pr"))
}

fn batch_prs(b: &Map<String, Value>) -> impl Iterator<Item = &Map<String, Value>> {
    b["prs"]
        .as_array()
        .expect("checked")
        .iter()
        .map(|p| p.as_object().expect("checked"))
}

fn reviewed_prs(batches: &[Map<String, Value>]) -> BTreeSet<(String, String)> {
    batches.iter().flat_map(batch_prs).map(pr_key).collect()
}

#[derive(Default)]
struct Group {
    reviewed: u64,
    with_defects: u64,
    defects: u64,
    kinds: BTreeMap<String, u64>,
    severities: BTreeMap<String, u64>,
}

struct Row {
    key: String,
    g: Group,
    rate: f64,
}

/// `rates()`: one row per author (`author_session` or `author_model`).
fn rates(l: &Ledger, key: &str) -> Vec<Row> {
    // per_pr: the first batch to list a PR names its author.
    let mut prs: Vec<((String, String), String, u64)> = Vec::new();
    let mut at: HashMap<(String, String), usize> = HashMap::new();
    for p in l.batches.iter().flat_map(batch_prs) {
        let k = pr_key(p);
        if !at.contains_key(&k) {
            at.insert(k.clone(), prs.len());
            prs.push((k, s(p, key).to_string(), 0));
        }
    }
    let counted: Vec<_> = l
        .findings
        .iter()
        .filter(|f| s(f, "status") != "retracted")
        .collect();
    for f in &counted {
        if let Some(&i) = at.get(&pr_key(f)) {
            prs[i].2 += 1;
        }
    }
    let who = |author: &str| {
        if author.is_empty() {
            "unknown".to_string()
        } else {
            author.to_string()
        }
    };
    let mut groups: BTreeMap<String, Group> = BTreeMap::new();
    for (_, author, defects) in &prs {
        let g = groups.entry(who(author)).or_default();
        g.reviewed += 1;
        g.with_defects += u64::from(*defects > 0);
        g.defects += defects;
    }
    for f in &counted {
        let Some(&i) = at.get(&pr_key(f)) else {
            continue;
        };
        let g = groups.entry(who(&prs[i].1)).or_default();
        *g.kinds.entry(s(f, "kind").into()).or_default() += 1;
        *g.severities.entry(s(f, "severity").into()).or_default() += 1;
    }
    groups
        .into_iter()
        .map(|(key, g)| {
            // Python's round(x, 3): correctly rounded, ties to even, as
            // Rust's fixed-precision formatting is.
            let rate = format!("{:.3}", g.with_defects as f64 / g.reviewed as f64)
                .parse()
                .expect("a formatted float parses");
            Row { key, g, rate }
        })
        .collect()
}

/// `table()`: columns padded to their widest cell, trailing spaces kept.
fn table(rows: &[Row], key: &str) -> String {
    let mut lines: Vec<Vec<String>> = vec![
        [key, "reviewed", "with defects", "rate", "defects", "kinds"]
            .map(String::from)
            .to_vec(),
    ];
    for r in rows {
        let kinds: Vec<String> = r.g.kinds.iter().map(|(k, v)| format!("{k} {v}")).collect();
        lines.push(vec![
            r.key.clone(),
            r.g.reviewed.to_string(),
            r.g.with_defects.to_string(),
            // Python's `:.0%` multiplies by 100 in floating point first.
            format!("{:.0}%", r.rate * 100.0),
            r.g.defects.to_string(),
            if kinds.is_empty() {
                "-".into()
            } else {
                kinds.join(", ")
            },
        ]);
    }
    let w: Vec<usize> = (0..6)
        .map(|i| {
            lines
                .iter()
                .map(|l| l[i].chars().count())
                .max()
                .unwrap_or(0)
        })
        .collect();
    lines
        .iter()
        .map(|l| {
            l.iter()
                .zip(&w)
                .map(|(c, &x)| format!("{c}{}", " ".repeat(x - c.chars().count())))
                .collect::<Vec<_>>()
                .join("  ")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// `json.dumps(s)` with the default `ensure_ascii=True`.
fn json_str(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            // Python escapes DEL (0x7f) too, as \u007f.
            c if (c as u32) < 0x20 || (c as u32) > 0x7e => {
                let mut buf = [0u16; 2];
                for u in c.encode_utf16(&mut buf) {
                    out.push_str(&format!("\\u{u:04x}"));
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A dict of counts as `json.dumps(..., indent=1)` prints it at `depth`.
fn json_counts(m: &BTreeMap<String, u64>, depth: usize) -> String {
    if m.is_empty() {
        return "{}".into();
    }
    let pad = " ".repeat(depth + 1);
    let items: Vec<String> = m
        .iter()
        .map(|(k, v)| format!("{pad}{}: {v}", json_str(k)))
        .collect();
    format!("{{\n{}\n{}}}", items.join(",\n"), " ".repeat(depth))
}

fn json_rows(rows: &[Row], key: &str) -> String {
    if rows.is_empty() {
        return "[]".into();
    }
    let items: Vec<String> = rows
        .iter()
        .map(|r| {
            format!(
                "  {{\n   {}: {},\n   \"reviewed\": {},\n   \"with_defects\": {},\n   \
                 \"defect_rate\": {},\n   \"defects\": {},\n   \"kinds\": {},\n   \
                 \"severities\": {}\n  }}",
                json_str(key),
                json_str(&r.key),
                r.g.reviewed,
                r.g.with_defects,
                float_repr(r.rate),
                r.g.defects,
                json_counts(&r.g.kinds, 3),
                json_counts(&r.g.severities, 3)
            )
        })
        .collect();
    format!("[\n{}\n ]", items.join(",\n"))
}

/// `harness defects [--json]`: what it prints, and the exit code.
pub fn defects(root: &Path, json: bool) -> (String, u8) {
    let l = load(root);
    if !l.errors.is_empty() {
        return (l.errors.join("\n"), 1);
    }
    let keys = ["author_session", "author_model"];
    if json {
        let parts: Vec<String> = keys
            .iter()
            .map(|k| format!(" {}: {}", json_str(k), json_rows(&rates(&l, k), k)))
            .collect();
        return (format!("{{\n{}\n}}", parts.join(",\n")), 0);
    }
    let mut out = String::new();
    for k in keys {
        let rows = rates(&l, k);
        out.push_str(&if rows.is_empty() {
            "No reviews recorded.".to_string()
        } else {
            table(&rows, k)
        });
        out.push_str("\n\n");
    }
    let counted = l
        .findings
        .iter()
        .filter(|f| s(f, "status") != "retracted")
        .count();
    out.push_str(&format!(
        "{counted} defects in {} reviewed PRs, {} review batches. Authors with under 10 \
         reviewed PRs are too few to rank.",
        reviewed_prs(&l.batches).len(),
        l.batches.len()
    ));
    (out, 0)
}

#[cfg(test)]
mod tests {
    use super::{json_str, stem};

    #[test]
    fn stem_matches_pathlib() {
        assert_eq!(stem("a.json"), "a");
        assert_eq!(stem("a.b.json"), "a.b");
        assert_eq!(stem(".json"), ".json");
        assert_eq!(stem("..json"), ".");
        assert_eq!(stem("a."), "a.");
    }

    #[test]
    fn json_str_is_ascii_like_python() {
        assert_eq!(json_str("a\"b\\c"), "\"a\\\"b\\\\c\"");
        assert_eq!(
            json_str("\u{1}\u{7f}é😀"),
            "\"\\u0001\\u007f\\u00e9\\ud83d\\ude00\""
        );
    }
}
