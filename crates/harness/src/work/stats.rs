//! Is one arm faster or better than another, and how small a difference
//! could these trials have shown? Everything is compared within a job, so a
//! long job weighs on nobody.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::Trial;
use crate::tuneup::trial::{mean, permutation};

/// How a measure's numbers are read.
#[derive(Clone, Copy, PartialEq)]
enum Scale {
    /// Compared as a ratio (on logarithms): time, tokens, calls.
    Ratio,
    /// A share: the sum of the values over the sum of what was possible.
    Share,
    /// A plain count, shown and never called better or worse.
    Count,
}

/// Name, kind of job, scale, and a trial's value with what was possible.
type Measure = (
    &'static str,
    &'static str,
    Scale,
    fn(&Trial) -> Option<(f64, f64)>,
);

fn one(v: Option<f64>) -> Option<(f64, f64)> {
    v.filter(|v| *v > 0.0).map(|v| (v, 1.0))
}

const MEASURES: [Measure; 9] = [
    ("known defects found", "review", Scale::Share, |t| {
        Some((t.score, t.of))
    }),
    ("problems reported", "review", Scale::Count, |t| {
        Some((t.reported, 1.0))
    }),
    ("seconds", "review", Scale::Ratio, |t| one(Some(t.seconds))),
    ("tokens, thousand", "review", Scale::Ratio, |t| {
        one(t.usage.map(|u| u[0] / 1000.0))
    }),
    ("tool calls", "review", Scale::Ratio, |t| {
        one(t.usage.map(|u| u[1]))
    }),
    ("bugs fixed", "fix", Scale::Share, |t| Some((t.score, t.of))),
    ("seconds", "fix", Scale::Ratio, |t| one(Some(t.seconds))),
    ("tokens, thousand", "fix", Scale::Ratio, |t| {
        one(t.usage.map(|u| u[0] / 1000.0))
    }),
    ("tool calls", "fix", Scale::Ratio, |t| {
        one(t.usage.map(|u| u[1]))
    }),
];

/// Student's t from the normal quantile `z`, close enough from 4 degrees up.
fn t(z: f64, df: f64) -> f64 {
    let z3 = z.powi(3);
    let z5 = z.powi(5);
    let third = 3.0 * z.powi(7) + 19.0 * z5 + 17.0 * z3 - 15.0 * z;
    z + (z3 + z) / (4.0 * df)
        + (5.0 * z5 + 16.0 * z3 + 3.0 * z) / (96.0 * df * df)
        + third / (384.0 * df.powi(3))
}

/// One trial on one measure: job, arm, value.
type Row = (String, usize, f64);

/// The spread left once each job's own level in each arm is taken out, and
/// its degrees of freedom. `None` when no job ran twice in an arm.
fn spread(rows: &[Row]) -> Option<(f64, f64)> {
    let mut groups: BTreeMap<(&str, usize), Vec<f64>> = BTreeMap::new();
    for (job, arm, v) in rows {
        groups.entry((job, *arm)).or_default().push(*v);
    }
    let df = rows.len() as f64 - groups.len() as f64;
    let ss: f64 = groups
        .values()
        .map(|g| g.iter().map(|v| (v - mean(g)).powi(2)).sum::<f64>())
        .sum();
    (df > 0.0).then(|| ((ss / df).sqrt(), df))
}

/// The fewest failures among `n` trials that would show, against `n` that all
/// passed: two-sided Fisher, p < 0.05. `None` if not even all of them.
fn misses_that_show(n: usize) -> Option<usize> {
    // C(n, k) / C(2n, k): every failure landed in the same arm.
    let p = |k: usize| {
        (0..k)
            .map(|i| (n - i) as f64 / (2 * n - i) as f64)
            .product::<f64>()
            * 2.0
    };
    (1..=n).find(|&k| p(k) < 0.05)
}

fn round(v: f64) -> Value {
    json!((v * 1000.0).round() / 1000.0)
}

fn show(v: f64, s: Scale) -> String {
    match s {
        Scale::Share => format!("{:.0}%", 100.0 * v),
        _ if v < 100.0 => format!("{v:.1}"),
        _ => format!("{v:.0}"),
    }
}

/// What arm `a` comes to: a geometric mean, a share or a mean.
fn level(got: &[(f64, f64)], s: Scale) -> f64 {
    let sum = |f: fn(&(f64, f64)) -> f64| got.iter().map(f).sum::<f64>();
    match s {
        Scale::Ratio => (sum(|g| g.0.ln()) / got.len() as f64).exp(),
        Scale::Share => sum(|g| g.0) / sum(|g| g.1),
        Scale::Count => sum(|g| g.0) / got.len() as f64,
    }
}

/// Second arm against first: the difference, its 95% interval, the verdict.
fn compare(rows: &[Row], s: Scale, possible: f64) -> (String, Value) {
    let of = |arm: usize| {
        let v = rows.iter().filter(|r| r.1 == arm).map(|r| r.2);
        v.collect::<Vec<f64>>()
    };
    let (a, b) = (of(0), of(1));
    let gap = mean(&b) - mean(&a);
    let p = permutation(
        &rows
            .iter()
            .map(|(j, arm, v)| (j.clone(), *arm == 1, *v))
            .collect::<Vec<_>>(),
    );
    let half = spread(rows)
        .map(|(sd, df)| t(1.96, df) * sd * (1.0 / a.len() as f64 + 1.0 / b.len() as f64).sqrt());
    let percent = |d: f64| match s {
        Scale::Ratio => 100.0 * (d.exp() - 1.0),
        _ => 100.0 * d / possible,
    };
    let unit = if s == Scale::Ratio { "%" } else { " points" };
    let range = half.map_or(String::new(), |h| {
        format!(" ({:+.0} to {:+.0})", percent(gap - h), percent(gap + h))
    });
    let better = (gap > 0.0) == (s == Scale::Share);
    let verdict = match p {
        p if p >= 0.05 => "can't tell",
        _ if better => "second is better",
        _ => "second is worse",
    };
    let v = json!({"change": round(percent(gap)), "unit": unit.trim(), "p": round(p),
        "from": half.map(|h| round(percent(gap - h))),
        "to": half.map(|h| round(percent(gap + h))), "verdict": verdict});
    let text = format!("{:+.0}{unit}{range}, p = {p:.3}: {verdict}", percent(gap));
    (text, v)
}

/// What a second arm of the same size would have to differ by to be told from
/// this one, four times out of five.
fn shows(rows: &[Row], s: Scale, possible: f64) -> Option<(String, Value)> {
    let n = rows.len();
    let (sd, df) = spread(rows)?;
    if s == Scale::Share && sd == 0.0 {
        let all = rows.iter().all(|r| r.2 == possible);
        let k = misses_that_show(n).filter(|_| all)?;
        let to = 100.0 * (n - k) as f64 / n as f64;
        return Some((
            format!("only a drop to {to:.0}% or below; no gain"),
            json!({"drop_to": round(to)}),
        ));
    }
    let least = (t(1.96, df) + t(0.8416, df)) * sd * (2.0 / n as f64).sqrt();
    Some(match s {
        Scale::Ratio => {
            let (down, up) = (100.0 * ((-least).exp() - 1.0), 100.0 * (least.exp() - 1.0));
            let v = json!({"down_percent": round(down), "up_percent": round(up)});
            (format!("a change of {down:.0}% or {up:+.0}%"), v)
        }
        _ => {
            let least = 100.0 * least / possible;
            let v = json!({"points": round(least)});
            (format!("a change of {least:.0} points"), v)
        }
    })
}

/// The table and the same as JSON. One arm: what it came to and what a rerun
/// could show. Two: the second against the first. More are only shown.
pub fn report(trials: &[Trial]) -> (String, Value) {
    let mut arms: Vec<&str> = Vec::new();
    for t in trials {
        if !arms.contains(&t.arm.as_str()) {
            arms.push(&t.arm);
        }
    }
    let mut out = String::new();
    let mut json = serde_json::Map::new();
    for kind in ["review", "fix"] {
        let count = |a: &str| {
            let mine = trials.iter().filter(|t| t.kind == kind && t.arm == a);
            mine.count()
        };
        if arms.iter().all(|a| count(a) == 0) {
            continue;
        }
        out += &format!("{:<22}", format!("{kind} jobs"));
        for a in &arms {
            out += &format!("{:>16}", format!("{a} ({})", count(a)));
        }
        out += match arms.len() {
            1 => "   a rerun of this size could show",
            _ => "   second against first (95% range)",
        };
        out.push('\n');
        for (name, _, s, f) in MEASURES.iter().filter(|m| m.1 == kind) {
            let mut line = format!("  {name:<20}");
            let mut cell = serde_json::Map::new();
            let mut rows: Vec<Row> = Vec::new();
            let mut possible = Vec::new();
            for (k, a) in arms.iter().enumerate() {
                let mine = trials.iter().filter(|t| t.kind == kind && t.arm == *a);
                let got: Vec<(&Trial, (f64, f64))> =
                    mine.filter_map(|t| Some((t, f(t)?))).collect();
                if got.is_empty() {
                    line += &format!("{:>16}", "-");
                    continue;
                }
                let values: Vec<(f64, f64)> = got.iter().map(|g| g.1).collect();
                let l = level(&values, *s);
                line += &format!("{:>16}", show(l, *s));
                cell.insert(a.to_string(), round(l));
                if k < 2 {
                    possible.extend(values.iter().map(|v| v.1));
                    rows.extend(got.iter().map(|(t, (v, _))| {
                        let v = if *s == Scale::Ratio { v.ln() } else { *v };
                        (t.job.clone(), k, v)
                    }));
                }
            }
            let has = |arm: usize| rows.iter().any(|r| r.1 == arm);
            let said = match (*s, arms.len()) {
                (Scale::Count, _) => None,
                (s, 1) if has(0) => shows(&rows, s, mean(&possible)),
                (s, _) if has(0) && has(1) => Some(compare(&rows, s, mean(&possible))),
                _ => None,
            };
            if let Some((text, v)) = said {
                line += &format!("   {text}");
                cell.insert(
                    if arms.len() == 1 {
                        "could_show"
                    } else {
                        "compared"
                    }
                    .into(),
                    v,
                );
            }
            out += &(line.trim_end().to_string() + "\n");
            json.insert(format!("{kind}: {name}"), Value::Object(cell));
        }
    }
    (out, Value::Object(json))
}

/// Per job and arm: what was found or fixed, and the time it took.
pub fn by_job(trials: &[Trial]) -> String {
    let mut groups: BTreeMap<(&str, &str), Vec<&Trial>> = BTreeMap::new();
    for t in trials {
        groups.entry((&t.job, &t.arm)).or_default().push(t);
    }
    let line = |((job, arm), of): (&(&str, &str), &Vec<&Trial>)| {
        let score = of.iter().map(|t| t.score).sum::<f64>();
        let possible = of.iter().map(|t| t.of).sum::<f64>();
        let mut s: Vec<f64> = of.iter().map(|t| t.seconds).collect();
        s.sort_by(f64::total_cmp);
        let secs: Vec<String> = s.iter().map(|s| format!("{s:.0}")).collect();
        format!(
            "  {job:<30} {arm:<10} {score:.0} of {possible:.0}   seconds {}\n",
            secs.join(" ")
        )
    };
    groups.iter().map(line).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trial(job: &str, arm: &str, score: f64, seconds: f64) -> Trial {
        Trial {
            id: String::new(),
            arm: arm.into(),
            job: job.into(),
            kind: "review".into(),
            round: 1,
            model: "m".into(),
            score,
            of: 4.0,
            reported: 5.0,
            seconds,
            usage: None,
            detail: Value::Null,
        }
    }

    /// 4 jobs of very different length, 4 trials each, `by` times as long.
    fn arm(name: &str, by: f64, score: f64) -> Vec<Trial> {
        let mut out = Vec::new();
        for (j, long) in [("a", 60.0), ("b", 200.0), ("c", 500.0), ("d", 900.0)] {
            for noise in [0.9, 0.97, 1.03, 1.1] {
                out.push(trial(j, name, score, long * by * noise));
            }
        }
        out
    }

    #[test]
    fn t_is_close_to_the_tables() {
        for (df, want) in [(4.0, 2.776), (8.0, 2.306), (20.0, 2.086), (120.0, 1.980)] {
            assert!((t(1.96, df) - want).abs() < 0.02, "{df}: {}", t(1.96, df));
        }
    }

    #[test]
    fn a_faster_arm_shows_though_jobs_differ_more_than_arms() {
        let trials = [arm("old", 1.0, 3.0), arm("new", 0.7, 3.0)].concat();
        let (text, v) = report(&trials);
        let c = &v["review: seconds"]["compared"];
        assert_eq!(c["verdict"], "second is better", "{text}");
        assert_eq!(c["change"], -30.0);
        let (from, to) = (c["from"].as_f64().unwrap(), c["to"].as_f64().unwrap());
        assert!(from < -30.0 && -30.0 < to && to < -20.0, "{text}");
        assert_eq!(
            v["review: known defects found"]["compared"]["verdict"],
            "can't tell"
        );
        // The other way round it is worse, not better.
        let trials = [arm("old", 0.7, 3.0), arm("new", 1.0, 3.0)].concat();
        let (_, v) = report(&trials);
        assert_eq!(
            v["review: seconds"]["compared"]["verdict"],
            "second is worse"
        );
    }

    #[test]
    fn finding_more_is_better_and_counts_by_defect() {
        let trials = [arm("old", 1.0, 1.0), arm("new", 1.0, 3.0)].concat();
        let (text, v) = report(&trials);
        let m = &v["review: known defects found"];
        assert_eq!(
            (&m["old"], &m["new"]),
            (&json!(0.25), &json!(0.75)),
            "{text}"
        );
        assert_eq!(m["compared"]["change"], 50.0);
        assert_eq!(m["compared"]["verdict"], "second is better");
        assert!(v["review: problems reported"].get("compared").is_none());
    }

    #[test]
    fn one_arm_says_what_a_rerun_could_show() {
        let (text, v) = report(&arm("now", 1.0, 4.0));
        let up = v["review: seconds"]["could_show"]["up_percent"]
            .as_f64()
            .unwrap();
        // sd 0.084 on logs, 16 trials an arm: about 9%.
        assert!((7.0..12.0).contains(&up), "{text}");
        // All found, always: 5 misses of 16 are the fewest that show.
        assert_eq!(
            v["review: known defects found"]["could_show"]["drop_to"],
            68.75
        );
        assert_eq!(misses_that_show(12), Some(5));
        assert_eq!(misses_that_show(3), None);
    }
}
