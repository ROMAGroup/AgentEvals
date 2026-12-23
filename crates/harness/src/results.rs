//! Result files: the summary table and regression check, as
//! `harness/results.py` `report()` and `regressions()` do them.

use crate::pyval::{self, PyNum, PyVal, truthy};
use serde_json::{Map, Value};
use std::cmp::Ordering;
use std::fs;
use std::path::Path;

/// One result file.
pub struct Record {
    pub file: String,
    pub data: Map<String, Value>,
}

type Key = [PyVal; 5];

/// Every `results/*.json`, in name order, minus files another result
/// supersedes. Any unreadable or malformed file is an error, as in Python.
pub fn load_all(dir: &Path) -> Result<Vec<Record>, String> {
    let mut names = Vec::new();
    if let Ok(rd) = fs::read_dir(dir) {
        for e in rd.flatten() {
            let name = e.file_name();
            // Python's glob reads only `*.json`; other names may be any bytes.
            if !name.as_encoded_bytes().ends_with(b".json") {
                continue;
            }
            let Some(name) = name.to_str() else {
                return Err(format!("not valid UTF-8: {}", e.path().display()));
            };
            names.push(name.to_owned());
        }
    }
    names.sort();
    let mut out = Vec::new();
    for name in names {
        let path = dir.join(&name);
        let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let v: Value =
            serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        let Value::Object(data) = v else {
            return Err(format!("{}: not a JSON object", path.display()));
        };
        out.push(Record { file: name, data });
    }
    let mut superseded = Vec::new();
    for r in &out {
        if let Some(s) = r.data.get("supersedes").filter(|s| truthy(s)) {
            match s {
                Value::Array(_) | Value::Object(_) => {
                    return Err(format!("{}: unhashable supersedes", r.file));
                }
                Value::String(s) => superseded.push(s.clone()),
                _ => {}
            }
        }
    }
    Ok(out
        .into_iter()
        .filter(|r| !superseded.contains(&r.file))
        .collect())
}

fn field<'a>(r: &'a Record, name: &str) -> Result<&'a Value, String> {
    r.data
        .get(name)
        .ok_or_else(|| format!("{}: KeyError: '{name}'", r.file))
}

/// Runs that share a key are pooled. A web eval run kept from the answer
/// keys (`isolated`) is a different setup from one that wasn't, and so is a run
/// whose answers weren't locked in while they were graded.
fn key(r: &Record) -> Result<Key, String> {
    let setup = match r.data.get("setup") {
        Some(v) if truthy(v) => match v {
            Value::String(s) => s.clone(),
            _ => return Err(format!("{}: setup is not a string", r.file)),
        },
        _ => String::new(),
    };
    let isolated = r.data.get("isolated").is_some_and(truthy);
    let setup = if isolated { setup + " isolated" } else { setup };
    let unprotected = r.data.get("protected") == Some(&Value::Bool(false));
    let setup = if unprotected {
        setup + " unprotected"
    } else {
        setup
    };
    let pv = |name| PyVal::from_json(field(r, name)?).map_err(|e| format!("{}: {e}", r.file));
    Ok([
        pv("eval_id")?,
        pv("eval_version")?,
        pv("runner")?,
        pv("model")?,
        PyVal::Str(setup),
    ])
}

/// Python tuple comparison; `None` where Python raises `TypeError`.
fn tuple_cmp(a: &[PyVal], b: &[PyVal]) -> Option<Ordering> {
    match a.iter().zip(b).find(|(x, y)| !x.py_eq(y)) {
        Some((x, y)) => x.py_cmp(y),
        None => Some(a.len().cmp(&b.len())),
    }
}

/// Sorts by key like Python's `sorted` (stable), or fails where Python
/// would raise `TypeError`.
fn sort_py<T>(items: Vec<T>, k: impl Fn(&T) -> Vec<PyVal>) -> Result<Vec<T>, String> {
    let mut keyed: Vec<(Vec<PyVal>, T)> = items.into_iter().map(|t| (k(&t), t)).collect();
    for (i, (a, _)) in keyed.iter().enumerate() {
        for (b, _) in &keyed[i + 1..] {
            if tuple_cmp(a, b).is_none() {
                return Err("TypeError: '<' not supported between these values".into());
            }
        }
    }
    keyed.sort_by(|(a, _), (b, _)| tuple_cmp(a, b).expect("checked comparable above"));
    Ok(keyed.into_iter().map(|(_, t)| t).collect())
}

/// Groups records by key, as a Python dict would (`1 == 1.0`), sorted by key.
fn groups(records: &[Record]) -> Result<Vec<(Key, Vec<&Record>)>, String> {
    let mut gs: Vec<(Key, Vec<&Record>)> = Vec::new();
    for r in records {
        let k = key(r)?;
        match gs
            .iter_mut()
            .find(|(g, _)| g.iter().zip(&k).all(|(a, b)| a.py_eq(b)))
        {
            Some((_, runs)) => runs.push(r),
            None => gs.push((k, vec![r])),
        }
    }
    sort_py(gs, |(k, _)| k.to_vec())
}

/// The items of `r["scores"]`, as Python would iterate them.
fn scores(r: &Record) -> Result<Vec<&Value>, String> {
    match field(r, "scores")? {
        Value::Array(a) => Ok(a.iter().collect()),
        Value::String(s) if s.is_empty() => Ok(Vec::new()),
        Value::Object(o) if o.is_empty() => Ok(Vec::new()),
        _ => Err(format!("{}: scores is not a list of numbers", r.file)),
    }
}

/// Mean, sample standard deviation and count; `None` mean and sd for no
/// scores.
fn stats(scores: &[&Value]) -> Result<(Option<f64>, Option<f64>, usize), String> {
    let n = scores.len();
    if n == 0 {
        return Ok((None, None, 0));
    }
    let err = || "TypeError: scores must be numbers".to_string();
    let mean = match pyval::py_sum(scores).ok_or_else(err)? {
        PyNum::Int(i) => i as f64 / n as f64,
        PyNum::Float(f) => f / n as f64,
    };
    let sd = if n > 1 {
        let sq: Vec<f64> = scores
            .iter()
            .map(|s| pyval::as_f64(s).map(|x| (x - mean) * (x - mean)))
            .collect::<Option<_>>()
            .ok_or_else(err)?;
        (pyval::py_sum_floats(&sq).as_f64() / (n - 1) as f64).sqrt()
    } else {
        0.0
    };
    Ok((Some(mean), Some(sd), n))
}

/// Python's `len()` of `r.get("flagged_trials", [])`.
fn flagged(r: &Record) -> Result<usize, String> {
    match r.data.get("flagged_trials") {
        None => Ok(0),
        Some(Value::Array(a)) => Ok(a.len()),
        Some(Value::Object(o)) => Ok(o.len()),
        Some(Value::String(s)) => Ok(s.chars().count()),
        Some(_) => Err(format!("{}: flagged_trials has no len()", r.file)),
    }
}

fn table(rows: &[Vec<String>]) -> String {
    if rows.is_empty() {
        return "No results.".into();
    }
    let widths: Vec<usize> = (0..rows[0].len())
        .map(|i| rows.iter().map(|r| r[i].chars().count()).max().unwrap_or(0))
        .collect();
    rows.iter()
        .map(|r| {
            r.iter()
                .zip(&widths)
                .map(|(c, w)| format!("{c}{}", " ".repeat(w - c.chars().count())))
                .collect::<Vec<_>>()
                .join("  ")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn fmt2(x: Option<f64>) -> String {
    x.map_or_else(|| "-".into(), f2)
}

/// Python's `f"{x:.2f}"`: like Rust's `{:.2}` except NaN prints as `nan`.
fn f2(x: f64) -> String {
    if x.is_nan() {
        "nan".into()
    } else {
        format!("{x:.2}")
    }
}

/// The summary table `python3 -m harness report` prints.
pub fn report(dir: &Path) -> Result<String, String> {
    let records = load_all(dir)?;
    let header = [
        "eval", "v", "runner", "model", "setup", "n", "mean", "sd", "flagged", "partial",
    ];
    let mut rows = vec![header.iter().map(|s| s.to_string()).collect::<Vec<_>>()];
    for (k, runs) in groups(&records)? {
        let mut all = Vec::new();
        for r in &runs {
            all.extend(scores(r)?);
        }
        let (mean, sd, n) = stats(&all)?;
        let mut flagged_n = 0;
        let mut partial = 0;
        for r in &runs {
            flagged_n += flagged(r)?;
            partial += usize::from(field(r, "status")? != "complete");
        }
        let mut row: Vec<String> = k.iter().map(PyVal::display).collect();
        row.extend([
            n.to_string(),
            fmt2(mean),
            fmt2(sd),
            flagged_n.to_string(),
            partial.to_string(),
        ]);
        rows.push(row);
    }
    let note = "\nn < 5 is too few to rank anything. sd is per-trial spread, not \
                a confidence interval.";
    Ok(table(&rows) + note)
}

/// Latest run per setup vs all earlier runs of the same setup. Flags a drop
/// larger than `min_drop` and larger than two standard errors.
pub fn regressions(dir: &Path, min_drop: f64) -> Result<Vec<String>, String> {
    let records = load_all(dir)?;
    let mut found = Vec::new();
    for (k, runs) in groups(&records)? {
        // Python reads every run's date but only compares them with two or
        // more runs, so any date is fine alone. With two or more, a list or
        // dict date is an error here (Python can order lists).
        for r in &runs {
            field(r, "date")?;
        }
        if runs.len() < 2 {
            continue;
        }
        let mut dated = Vec::new();
        for r in runs {
            let date =
                PyVal::from_json(field(r, "date")?).map_err(|e| format!("{}: {e}", r.file))?;
            dated.push((date, r));
        }
        let runs: Vec<&Record> =
            sort_py(dated, |(d, r)| vec![d.clone(), PyVal::Str(r.file.clone())])?
                .into_iter()
                .map(|(_, r)| r)
                .collect();
        if runs.len() < 2 {
            continue;
        }
        let (last, earlier) = runs.split_last().expect("two or more runs");
        let mut old = Vec::new();
        for r in earlier {
            old.extend(scores(r)?);
        }
        let new = scores(last)?;
        let ((m0, sd0, n0), (m1, sd1, n1)) = (stats(&old)?, stats(&new)?);
        let (Some(m0), Some(m1), Some(sd0), Some(sd1)) = (m0, m1, sd0, sd1) else {
            continue;
        };
        let se = (sd0 * sd0 / n0.max(1) as f64 + sd1 * sd1 / n1.max(1) as f64).sqrt();
        if m0 - m1 > min_drop.max(2.0 * se) {
            let name: Vec<String> = k.iter().map(PyVal::display).collect();
            found.push(format!(
                "{}: {} -> {} (n {n0} -> {n1}) in {}",
                name.join("/"),
                f2(m0),
                f2(m1),
                last.file
            ));
        }
    }
    Ok(found)
}
