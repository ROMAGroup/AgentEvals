//! Is one arm faster or better than another, and how small a difference
//! could these trials have shown? Everything is compared within a job, so a
//! long job weighs on nobody.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::Trial;
use crate::tuneup::trial::{Rng, mean};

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

/// One trial on one measure: job, arm, value, and what was possible.
type Row = (String, usize, f64, f64);

/// The spread left once each job's own level in each arm is taken out, and
/// its degrees of freedom. `None` when no job ran twice in an arm.
fn spread(rows: &[Row]) -> Option<(f64, f64)> {
    let mut groups: BTreeMap<(&str, usize), Vec<f64>> = BTreeMap::new();
    for (job, arm, v, _) in rows {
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

/// The difference between the arms within each job, and how much each job
/// says: the weighted mean difference, the same for what was possible, and the
/// sum of the weights. A plain difference of means would take a long trial
/// missing from one arm for speed. `None` when the arms share no job.
fn within(rows: &[Row]) -> Option<(f64, f64, f64)> {
    // What was possible, then per arm the sum of its values and their number.
    type Both = (f64, [(f64, f64); 2]);
    let mut jobs: BTreeMap<&str, Both> = BTreeMap::new();
    for (job, arm, v, possible) in rows {
        let (of, arms) = jobs.entry(job).or_default();
        *of = *possible;
        arms[*arm] = (arms[*arm].0 + v, arms[*arm].1 + 1.0);
    }
    let (mut gap, mut of, mut weight) = (0.0, 0.0, 0.0);
    for (possible, [a, b]) in jobs.values().filter(|j| j.1[0].1 * j.1[1].1 > 0.0) {
        let w = a.1 * b.1 / (a.1 + b.1);
        gap += w * (b.0 / b.1 - a.0 / a.1);
        of += w * possible;
        weight += w;
    }
    (weight > 0.0).then_some((gap / weight, of / weight, weight))
}

/// How often a gap at least this big turns up when the arms' names are dealt
/// out at random within each job. Two-sided.
fn chance(rows: &[Row], gap: f64) -> f64 {
    let mut jobs: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (i, r) in rows.iter().enumerate() {
        jobs.entry(&r.0).or_default().push(i);
    }
    let mut rng = Rng(1);
    let mut dealt = rows.to_vec();
    const DEALS: usize = 10_000;
    let mut as_big = 0;
    for _ in 0..DEALS {
        for of in jobs.values() {
            let mut arms: Vec<usize> = of.iter().map(|&i| rows[i].1).collect();
            rng.shuffle(&mut arms);
            for (&i, a) in of.iter().zip(arms) {
                dealt[i].1 = a;
            }
        }
        // Each job keeps its number of trials per arm, so there is a gap.
        if within(&dealt).is_some_and(|d| d.0.abs() >= gap.abs() - 1e-9) {
            as_big += 1;
        }
    }
    (as_big + 1) as f64 / (DEALS + 1) as f64
}

/// Arm 1 against arm 0: the difference, its 95% interval, the verdict.
/// `None` when they share no job.
fn compare(rows: &[Row], s: Scale) -> Option<(String, Value)> {
    let (gap, possible, weight) = within(rows)?;
    let p = chance(rows, gap);
    let half = spread(rows).map(|(sd, df)| t(1.96, df) * sd / weight.sqrt());
    let percent = |d: f64| match s {
        Scale::Ratio => 100.0 * (d.exp() - 1.0),
        _ => 100.0 * d / possible,
    };
    let unit = if s == Scale::Ratio { "%" } else { " points" };
    let range = half.map_or(String::new(), |h| {
        format!(" ({:+.0} to {:+.0})", percent(gap - h), percent(gap + h))
    });
    let verdict = match p {
        p if p >= 0.05 => "can't tell",
        _ if (gap > 0.0) == (s == Scale::Share) => "better",
        _ => "worse",
    };
    let v = json!({"change": round(percent(gap)), "unit": unit.trim(), "p": round(p),
        "from": half.map(|h| round(percent(gap - h))),
        "to": half.map(|h| round(percent(gap + h))), "verdict": verdict});
    let text = format!("{:+.0}{unit}{range}, p = {p:.3}: {verdict}", percent(gap));
    Some((text, v))
}

/// What a second arm of the same size would have to differ by to be told from
/// this one, four times out of five.
fn shows(rows: &[Row], s: Scale) -> Option<(String, Value)> {
    let possible = mean(&rows.iter().map(|r| r.3).collect::<Vec<_>>());
    let n = rows.len();
    let (sd, df) = spread(rows)?;
    if s == Scale::Share && sd == 0.0 {
        let all = rows.iter().all(|r| r.2 == r.3);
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
/// could show. More: each against the one before it, in the order they come.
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
        let of = |a: &str| -> Vec<&Trial> {
            let mine = trials.iter().filter(|t| t.kind == kind && t.arm == a);
            mine.collect()
        };
        if arms.iter().all(|a| of(a).is_empty()) {
            continue;
        }
        out += &format!("{:<22}", format!("{kind} jobs"));
        for a in &arms {
            out += &format!("{:>16}", format!("{a} ({})", of(a).len()));
        }
        if arms.len() == 1 {
            out += "   a rerun of this size could show";
        }
        out.push('\n');
        for (name, _, s, f) in MEASURES.iter().filter(|m| m.1 == kind) {
            let s = *s;
            let mut line = format!("  {name:<20}");
            let mut cell = serde_json::Map::new();
            // Per arm: job, value, what was possible.
            let got: Vec<Vec<(&str, f64, f64)>> = arms
                .iter()
                .map(|a| {
                    let mine = of(a).into_iter();
                    mine.filter_map(|t| f(t).map(|(v, of)| (t.job.as_str(), v, of)))
                        .collect()
                })
                .collect();
            for (a, got) in arms.iter().zip(&got) {
                if got.is_empty() {
                    line += &format!("{:>16}", "-");
                    continue;
                }
                let l = level(&got.iter().map(|g| (g.1, g.2)).collect::<Vec<_>>(), s);
                line += &format!("{:>16}", show(l, s));
                cell.insert(a.to_string(), round(l));
            }
            let rows = |arm: usize, side: usize| -> Vec<Row> {
                let on = |v: f64| if s == Scale::Ratio { v.ln() } else { v };
                let all = got[arm]
                    .iter()
                    .map(|g| (g.0.to_string(), side, on(g.1), g.2));
                all.collect()
            };
            if arms.len() == 1
                && s != Scale::Count
                && !got[0].is_empty()
                && let Some((text, v)) = shows(&rows(0, 0), s)
            {
                line += &format!("   {text}");
                cell.insert("could_show".into(), v);
            }
            out += &(line.trim_end().to_string() + "\n");
            for k in 1..arms.len() {
                if s == Scale::Count || got[k].is_empty() || got[k - 1].is_empty() {
                    continue;
                }
                let both = [rows(k - 1, 0), rows(k, 1)].concat();
                if let Some((text, v)) = compare(&both, s) {
                    let who = format!("{} against {}", arms[k], arms[k - 1]);
                    out += &format!("      {who}: {text}\n");
                    cell.insert(who, v);
                }
            }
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
        let c = &v["review: seconds"]["new against old"];
        assert_eq!(c["verdict"], "better", "{text}");
        assert_eq!(c["change"], -30.0);
        let (from, to) = (c["from"].as_f64().unwrap(), c["to"].as_f64().unwrap());
        assert!(from < -30.0 && -30.0 < to && to < -20.0, "{text}");
        assert_eq!(
            v["review: known defects found"]["new against old"]["verdict"],
            "can't tell"
        );
        // The other way round it is worse, not better.
        let trials = [arm("old", 0.7, 3.0), arm("new", 1.0, 3.0)].concat();
        let (_, v) = report(&trials);
        assert_eq!(v["review: seconds"]["new against old"]["verdict"], "worse");
    }

    #[test]
    fn a_lost_trial_does_not_make_equal_arms_differ() {
        for lost in [0, 15, 20] {
            let mut trials = [arm("old", 1.0, 3.0), arm("new", 1.0, 3.0)].concat();
            trials.remove(lost);
            let (text, v) = report(&trials);
            let c = &v["review: seconds"]["new against old"];
            let (from, to) = (c["from"].as_f64().unwrap(), c["to"].as_f64().unwrap());
            assert!(from <= 0.0 && 0.0 <= to, "{lost}: {text}");
            assert_eq!(c["verdict"], "can't tell", "{lost}: {text}");
        }
    }

    #[test]
    fn a_real_change_shows_without_a_job_that_only_one_arm_did() {
        let mut trials = [arm("old", 1.0, 3.0), arm("new", 0.7, 3.0)].concat();
        trials.retain(|t| !(t.job == "d" && t.arm == "new"));
        trials.remove(0);
        let (text, v) = report(&trials);
        let c = &v["review: seconds"]["new against old"];
        assert_eq!(c["verdict"], "better", "{text}");
        let change = c["change"].as_f64().unwrap();
        assert!((-34.0..-27.0).contains(&change), "{text}");
    }

    #[test]
    fn points_are_out_of_what_the_shared_jobs_held() {
        let of = |job: &str, name: &str, score: f64, of: f64| {
            let t = trial(job, name, score, 60.0);
            vec![Trial { of, ..t }; 4]
        };
        let trials = [
            of("small", "old", 0.0, 1.0),
            of("small", "new", 1.0, 1.0),
            of("big", "old", 5.0, 5.0),
        ];
        let (text, v) = report(&trials.concat());
        let found = &v["review: known defects found"]["new against old"];
        assert_eq!(found["change"], 100.0, "{text}");
    }

    #[test]
    fn the_range_is_as_wide_as_the_noise_says() {
        let trials = [arm("old", 1.0, 3.0), arm("new", 1.0, 3.0)].concat();
        let c = report(&trials).1["review: seconds"]["new against old"].clone();
        // On logarithms: sd 0.0855 with 24 degrees of freedom, 16 trials an
        // arm, so 2.064 x 0.0855 x sqrt(2/16) = 0.0624 each way.
        assert!((c["to"].as_f64().unwrap() - 6.47).abs() < 0.1, "{c}");
        assert!((c["from"].as_f64().unwrap() + 6.08).abs() < 0.1, "{c}");
    }

    #[test]
    fn three_arms_are_each_held_against_the_one_before() {
        let trials = [
            arm("before", 1.0, 1.0),
            arm("model", 0.7, 1.0),
            arm("after", 0.7, 3.0),
        ];
        let (text, v) = report(&trials.concat());
        let secs = &v["review: seconds"];
        assert_eq!(secs["model against before"]["verdict"], "better", "{text}");
        assert_eq!(secs["after against model"]["change"], 0.0, "{text}");
        let found = &v["review: known defects found"];
        assert_eq!(found["after against model"]["verdict"], "better", "{text}");
        assert!(found.get("after against before").is_none());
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
        assert_eq!(m["new against old"]["change"], 50.0);
        assert_eq!(m["new against old"]["verdict"], "better");
        assert!(
            v["review: problems reported"]
                .get("new against old")
                .is_none()
        );
    }

    #[test]
    fn everything_found_shows_in_jobs_of_any_size() {
        let mut trials = arm("now", 1.0, 1.0);
        for t in &mut trials {
            t.of = if t.job == "a" { 5.0 } else { 1.0 };
            t.score = t.of;
        }
        let could = |trials: &[Trial]| {
            report(trials).1["review: known defects found"]["could_show"].clone()
        };
        // 11 of 16: five misses are the fewest that tell, against none.
        assert_eq!(could(&trials)["drop_to"], 68.75);
        // The same everywhere, but not everything: a rerun shows nothing.
        for t in &mut trials {
            t.of = 5.0;
            t.score = 4.0;
        }
        assert_eq!(could(&trials), Value::Null);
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
