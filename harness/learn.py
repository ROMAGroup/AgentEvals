"""Learning loop: what to add, retire and tune, from evidence. It proposes;
it never changes an eval, probe or check by itself. Every change it suggests
lands as a PR with before-and-after numbers (docs/learn.md).

    python3 -m harness learn --board scoreboard.json
    python3 -m harness learn --board scoreboard.json --draft drafts/

Three questions:
1. Predictors: which PR traits actually go with PRs that did not hold up?
   Only call a trait predictive when the 95% ranges don't overlap.
2. Signal: which evals and probes still tell us anything? An eval every model
   aces, or none passes, separates nothing. A probe that never fails is not
   retired for that alone: security and correctness probes are regression
   guards, and a quiet guard is working.
3. Candidates: real failures (review findings, reverts, fix-ups, failed
   playtests, failed probes) not yet covered by an eval or probe.
"""
import json
import re
import statistics
from collections import defaultdict
from pathlib import Path

from . import evalpkg, results, reviews, systems
from .evalpkg import ROOT
from .prs import wilson

EVALS = ROOT / "evals"
REPLAYS = ROOT / "replays"
MIN_BAD = 5        # fewer bad PRs than this: no trait can be called predictive
MIN_TRIALS = 10    # fewer trials than this: no verdict on an eval's signal

TRAITS = {
    "large (L/XL)": lambda p: p.get("size") in ("L", "XL"),
    "code change": lambda p: p.get("kind") == "code",
    "reworked after opening": lambda p: (p.get("rework_commits") or 0) > 0,
    "red CI before green": lambda p: (p.get("ci_red_runs") or 0) > 0,
    "no CI ran": lambda p: p.get("ci") == "none",
    "agent-made": lambda p: p.get("agent") not in (None, "human"),
    "many files (>20)": lambda p: (p.get("changed_files") or 0) > 20,
    "merged within 10 min": lambda p: p.get("hours_to_merge") is not None
                                      and p["hours_to_merge"] < 10 / 60,
    "reported its time": lambda p: p.get("agent_minutes") is not None,
}


def is_bad(p):
    return (not p["held_up"]) or bool(p.get("defects"))


def predictors(board):
    """With independent review, only reviewed PRs count: an unreviewed PR that
    held up is "nothing found", not "clean", so mixing them in hides defects."""
    merged = [p for p in board["prs"] if p["state"] == "merged"]
    reviewed = [p for p in merged if p.get("reviewed")]
    basis = "reviewed PRs" if reviewed else "merged PRs (no review yet)"
    merged = reviewed or merged
    bad_total = sum(is_bad(p) for p in merged)
    out = []
    for name, has in TRAITS.items():
        w = [p for p in merged if has(p)]
        wo = [p for p in merged if not has(p)]
        bw, bwo = sum(is_bad(p) for p in w), sum(is_bad(p) for p in wo)
        cw, cwo = wilson(bw, len(w)), wilson(bwo, len(wo))
        if bad_total < MIN_BAD or not w or not wo:
            verdict = "not enough bad PRs yet" if bad_total < MIN_BAD else "trait on all or none"
        elif cw[0] > cwo[1]:
            verdict = "predicts trouble"
        elif cwo[0] > cw[1]:
            verdict = "predicts holding up"
        else:
            verdict = "no clear link"
        out.append({"trait": name, "with": len(w), "bad_with": bw, "without": len(wo),
                    "bad_without": bwo, "range_with": cw, "range_without": cwo,
                    "verdict": verdict})
    return {"basis": basis, "merged": len(merged), "bad": bad_total, "traits": out}


def eval_signal(rows=None):
    """The current version of each eval: is it still separating anything?
    A row is one recorded run (results/*.json) with per-trial `scores`;
    runs of older versions are not comparable and are left out, and so are
    runs whose answers could have written their own scores."""
    rows = results.load_all() if rows is None else rows
    known = {p.parent.relative_to(EVALS).as_posix() for p in EVALS.glob("*/*/eval.toml")}
    out = []
    for eid in sorted(known):
        version = evalpkg.load(eid).version
        real = [r for r in rows if r["eval_id"] == eid and r["eval_version"] == version
                and r["runner"] not in ("reference", "empty") and r.get("protected") is not False]
        trials = [(r["model"], s) for r in real for s in r.get("scores") or []]
        scores = [s for _, s in trials]
        models = {m for m, _ in trials}
        if len(scores) < MIN_TRIALS or len(models) < 2:
            verdict = f"not enough runs ({len(scores)} trials, {len(models)} models)"
        elif min(scores) >= 0.99:
            verdict = "too easy: every model aces it; harden or retire"
        elif max(scores) <= 0.01:
            verdict = "nobody passes: check the task and grader"
        else:
            means = {m: statistics.mean(s for n, s in trials if n == m) for m in models}
            spread = max(means.values()) - min(means.values())
            verdict = ("separates models" if spread >= 0.15 else
                       "models score alike: low signal for comparisons")
        out.append({"eval": eid, "trials": len(scores), "models": len(models), "verdict": verdict})
    return out


def probe_signal():
    out = []
    for name in systems.systems():
        runs = systems.load_runs(name)
        _, probes = systems.load(name)
        for p in probes:
            hist = [q for r in runs for q in r["probes"] if q["id"] == p["id"]
                    and q["version"] == p["version"]]
            fails = sum(not q["ok"] for q in hist)
            secs = statistics.median([q["seconds"] for q in hist]) if hist else None
            if not hist:
                verdict = "no recorded runs"
            elif fails:
                verdict = f"caught {fails} failure(s): keep, and pin each as a case"
            elif p["kind"] in ("security", "correctness"):
                verdict = "quiet regression guard: keep"
            elif len(hist) >= 20 and secs and secs > 30:
                verdict = "slow and quiet: run it weekly instead of every time"
            else:
                verdict = "keep"
            out.append({"system": name, "probe": p["id"], "kind": p["kind"], "runs": len(hist),
                        "failures": fails, "median_seconds": secs, "verdict": verdict})
    return out


def covered():
    """Sources already turned into an eval or probe: `source = "Repo#12"` in
    eval.toml, or "Source: Repo#12" anywhere in an eval.md or probes.py."""
    text = ""
    for p in list(EVALS.glob("*/*/eval.toml")) + list(EVALS.glob("*/*/eval.md")) + \
            list(systems.SYSTEMS.glob("*/probes.py")):
        text += p.read_text(errors="replace") + "\n"
    return set(re.findall(r"[Ss]ource\s*[:=]\s*\"?([\w.-]+#\d+|[\w.-]+/[\w.-]+)", text))


def replayed():
    """Findings that are replay cases: `harness replay` (Rust, docs/replays.md)
    grades agents on them."""
    cases = [json.loads(p.read_text()) for p in REPLAYS.glob("*.json")]
    return {f for c in cases if not c["retired"] for f in c["findings"]}


def candidates(board=None):
    out = []
    cases = replayed()
    findings, _, errs = reviews.load()
    for f in findings:
        if f["status"] in ("retracted",):
            continue
        repo = f["repo"].split("/")[-1]
        out.append({"source": f"{repo}#{f['pr']}", "from": f"review finding {f['id']}",
                    "kind": f["kind"], "severity": f["severity"], "summary": f["summary"],
                    "replayed": f["id"] in cases})
    for p in (board or {}).get("prs", []):
        repo = p["repo"].split("/")[-1]
        why = []
        if p.get("reverted_by"):
            why.append("reverted")
        if p.get("fixups"):
            why.append(f"fixed up by #{', #'.join(map(str, p['fixups']))}")
        if (p.get("playtest") or {}).get("result") == "fail" and p["state"] == "merged":
            why.append("merged with a failing playtest")
        if why:
            out.append({"source": f"{repo}#{p['number']}", "from": "scoreboard",
                        "kind": "regression", "severity": "medium",
                        "summary": f"{p['title']} ({'; '.join(why)})"})
    for name in systems.systems():
        runs = systems.load_runs(name)
        if runs:
            for q in runs[-1]["probes"]:
                if not q["ok"]:
                    out.append({"source": f"{name}/{q['id']}", "from": "system probe",
                                "kind": q["kind"], "severity": "high",
                                "summary": (q["error"] or "; ".join(q["notes"]))[:300]})
    seen = covered()
    uniq = {}
    for c in out:
        # A failing probe is its own pinned case; what it needs is a fix in the system.
        c["covered"] = (c.pop("replayed", False) or c["source"] in seen
                        or c["from"] == "system probe")
        uniq.setdefault((c["source"], c["summary"]), c)
    return list(uniq.values()), errs


def draft(c, root):
    """A starting folder for an eval built from one real failure. Not runnable:
    a person or agent writes the task, start state and hidden tests, then moves
    it under evals/ in a PR."""
    slug = re.sub(r"[^a-z0-9]+", "-", c["source"].lower()).strip("-")
    d = Path(root) / slug
    d.mkdir(parents=True, exist_ok=True)
    (d / "eval.md").write_text(
        f"# Draft from {c['source']}\n\nSource: {c['source']}\nFound by: {c['from']}\n"
        f"Kind: {c['kind']}, severity {c['severity']}\n\nWhat went wrong:\n{c['summary']}\n\n"
        "To finish: reduce the failure to the smallest task that still triggers it, with no\n"
        "private details; write start/, reference/ and hidden tests/ (copy evals/_template/);\n"
        "selftest must pass. For a system failure, add a probe to systems/<name>/probes.py\n"
        "with `Source:` in its docstring instead.\n")
    return d


def table(rows, cols):
    rows = [cols] + [[str(r.get(c, "")) for c in cols] for r in rows]
    w = [max(len(r[i]) for r in rows) for i in range(len(cols))]
    return "\n".join("  ".join(c.ljust(x) for c, x in zip(r, w)).rstrip() for r in rows)


def cmd_learn(a):
    board = json.loads(Path(a.board).read_text()) if a.board else None
    out = {"eval_signal": eval_signal(), "probe_signal": probe_signal()}
    cands, errs = candidates(board)
    out["candidates"] = cands
    if board:
        out["predictors"] = predictors(board)
    if a.json:
        print(json.dumps(out, indent=2))
    else:
        if board:
            pr = out["predictors"]
            print(f"Which traits go with bad PRs: {pr['bad']} of {pr['merged']} {pr['basis']} "
                  "had a defect or did not hold up")
            rows = [{**t, "bad rate with": f"{t['bad_with']}/{t['with']}",
                     "without": f"{t['bad_without']}/{t['without']}"} for t in pr["traits"]]
            print(table(rows, ["trait", "bad rate with", "without", "verdict"]) + "\n")
        print("Agent evals: still telling us anything?")
        print(table(out["eval_signal"], ["eval", "trials", "models", "verdict"]) + "\n")
        print("System probes")
        print(table(out["probe_signal"], ["system", "probe", "kind", "runs", "failures", "verdict"]) + "\n")
        kinds = defaultdict(int)
        for c in cands:
            if c["from"].startswith("review finding"):
                kinds[c["kind"]] += 1
        if kinds:
            print("Review findings by kind: " + ", ".join(f"{k} {v}" for k, v in
                                                          sorted(kinds.items(), key=lambda x: -x[1])))
        new = [c for c in cands if not c["covered"]]
        for c in cands:
            if c["from"] == "system probe":
                print(f"Failing probe, fix it in the system: {c['source']}: {c['summary'][:120]}")
        print(f"Real failures not yet covered by an eval, replay or probe: {len(new)}")
        for c in new:
            print(f"  {c['source']}  [{c['from']}, {c['kind']}]  {c['summary'][:120]}")
        if errs:
            print("Review ledger errors: " + "; ".join(errs))
    if a.draft:
        for c in cands:
            if not c["covered"]:
                print(f"drafted {draft(c, a.draft)}")
    return 0
