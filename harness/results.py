"""Read result files: summary tables and regression checks."""
import json
import math
from collections import defaultdict

from .evalpkg import ROOT

RESULTS = ROOT / "results"


def load_all():
    out = []
    for p in sorted(RESULTS.glob("*.json")):
        r = json.loads(p.read_text())
        r["_file"] = p.name
        out.append(r)
    superseded = {r.get("supersedes") for r in out if r.get("supersedes")}
    return [r for r in out if r["_file"] not in superseded]


def key(r):
    """Runs that share a key are pooled. A web eval run kept from the answer
    keys (`isolated`) is a different setup from one that wasn't, and so is a
    run whose answers weren't locked in while they were graded."""
    setup = (r.get("setup") or "") + (" isolated" if r.get("isolated") else "")
    setup += " unprotected" if r.get("protected") is False else ""
    return (r["eval_id"], r["eval_version"], r["runner"], r["model"], setup)


def stats(scores):
    n = len(scores)
    if n == 0:
        return None, None, 0
    mean = sum(scores) / n
    sd = math.sqrt(sum((s - mean) ** 2 for s in scores) / (n - 1)) if n > 1 else 0.0
    return mean, sd, n


def table(rows):
    if not rows:
        return "No results."
    widths = [max(len(str(r[i])) for r in rows) for i in range(len(rows[0]))]
    return "\n".join("  ".join(str(c).ljust(w) for c, w in zip(r, widths)) for r in rows)


def report():
    groups = defaultdict(list)
    for r in load_all():
        groups[key(r)].append(r)
    rows = [("eval", "v", "runner", "model", "setup", "n", "mean", "sd", "flagged", "partial")]
    for k in sorted(groups):
        scores = [s for r in groups[k] for s in r["scores"]]
        mean, sd, n = stats(scores)
        flagged = sum(len(r.get("flagged_trials", [])) for r in groups[k])
        partial = sum(r["status"] != "complete" for r in groups[k])
        rows.append((*k, n, "-" if mean is None else f"{mean:.2f}",
                     "-" if sd is None else f"{sd:.2f}", flagged, partial))
    note = ("\nn < 5 is too few to rank anything. sd is per-trial spread, not "
            "a confidence interval.")
    return table(rows) + note


def regressions(min_drop=0.1):
    """Latest run per setup vs all earlier runs of the same setup. Flags a drop
    larger than min_drop and larger than two standard errors."""
    groups = defaultdict(list)
    for r in load_all():
        groups[key(r)].append(r)
    found = []
    for k, runs in sorted(groups.items()):
        runs.sort(key=lambda r: (r["date"], r["_file"]))
        if len(runs) < 2:
            continue
        old = [s for r in runs[:-1] for s in r["scores"]]
        new = runs[-1]["scores"]
        (m0, sd0, n0), (m1, sd1, n1) = stats(old), stats(new)
        if m0 is None or m1 is None:
            continue
        se = math.sqrt((sd0 ** 2) / max(n0, 1) + (sd1 ** 2) / max(n1, 1))
        if m0 - m1 > max(min_drop, 2 * se):
            found.append(f"{'/'.join(map(str, k))}: {m0:.2f} -> {m1:.2f} "
                         f"(n {n0} -> {n1}) in {runs[-1]['_file']}")
    return found
