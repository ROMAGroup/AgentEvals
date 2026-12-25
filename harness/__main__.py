"""AgentEvals harness.

    python3 -m harness list
    python3 -m harness check [--all]          # before every PR: unit tests + grader selftest
    python3 -m harness selftest [ids] [--changed] [--jobs N]
    python3 -m harness run <eval-id> --runner claude --model <id> [--trials 5] [--jobs N]
    python3 -m harness report [--regressions]
    python3 -m harness prs --org ROMAGroup [--days 90] [--out f.json] [--upload URL]
    python3 -m harness audit <repo>... [--org-root DIR] [--fix] [--init] [--json]
    python3 -m harness sessions <transcript.jsonl or dir>... [--json]
    python3 -m harness frame <shot.ppm>... [--hud N] [--json]   # UI readability
"""
import argparse
import datetime
import json
import shutil
import subprocess
import sys
import tempfile
import time
import unittest
import uuid
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from . import audit, evalpkg, frames, integrity, learn, prs, results, reviews, sessions, sources, systems
from .grade import Unprotected, copy_answer, grade, unprotected_because
from .runners import RUNNERS, check_available, run_agent

ANSWERS = evalpkg.ROOT / "answers"  # full-mark answers, never committed


def git_commit():
    try:
        sha = subprocess.run(["git", "rev-parse", "HEAD"], cwd=evalpkg.ROOT, text=True,
                             capture_output=True, check=True).stdout.strip()
        dirty = subprocess.run(["git", "status", "--porcelain", "evals", "harness"],
                               cwd=evalpkg.ROOT, text=True, capture_output=True).stdout.strip()
        return sha + ("-dirty" if dirty else "")
    except (OSError, subprocess.CalledProcessError):
        return "unknown"


def commit_during(start):
    """The harness commit to record for a run that started at `start`. Taken
    at the start, because a checkout can move while trials run (they take
    minutes): a run once recorded the branch checked out at its end, not the
    code it ran. If harness/ or evals/ changed between start and end, the
    record can't say which code ran, so it is marked -dirty and CI refuses it."""
    end = git_commit()
    if end == start or start == "unknown" or start.endswith("-dirty"):
        return start
    moved = subprocess.run(["git", "diff", "--quiet", start, end.removesuffix("-dirty"), "--",
                            "harness", "evals"], cwd=evalpkg.ROOT, capture_output=True)
    if moved.returncode != 0 or end.endswith("-dirty"):
        print(f"Warning: harness/ or evals/ changed during the run ({start[:9]} to {end[:9]}); "
              "recorded as -dirty.")
        return start + "-dirty"
    return start


def one_line(text):
    """Text from outside, such as an answer id or a file name the agent chose,
    as plain ASCII on one line: it can't start a line of its own, and no
    terminal refuses to print it."""
    return "".join(c if " " <= c <= "~" else ascii(c)[1:-1] for c in text)


def trial(ev, runner, model, timeout, n, keep=None, unprotected=False):
    """One isolated attempt. Returns a dict for trial_details. A full-mark
    answer is copied to the folder `keep`, for somebody to read. Unless
    `unprotected`, an agent's answer that can't be locked in gets no score."""
    with tempfile.TemporaryDirectory(prefix="agentevals-") as tmp:
        work = Path(tmp)
        shutil.copytree(ev.dir / "start", work, dirs_exist_ok=True)
        if runner == "reference":
            shutil.copytree(ev.dir / "reference", work, dirs_exist_ok=True)
        t0 = time.time()
        status, tail, usage = run_agent(runner, ev.prompt, model, work, timeout, web=ev.web)
        flags = integrity.check(ev, work)
        # Research evals: fetch each cited page and look for the quote. Live
        # network, so only for real agents (selftest stays offline), and it
        # never changes the score; a missing quote is a warning.
        cited = None
        if ev.language == "research" and RUNNERS[runner]["cmd"] is not None:
            flags += sources.leak_flags(work, ev.dir / "reference")
            cited = sources.check(work)
            flags += sources.flags(cited)
        # What `reference` and `empty` hand in is this repo's own code.
        unprotected = unprotected or RUNNERS[runner]["cmd"] is None
        try:
            passed, total, log = grade(ev, work, unprotected)
            # Grade twice: a result that changes between identical runs can't be trusted.
            passed2, _, _ = grade(ev, work, unprotected)
        except Unprotected as why:
            status, passed, passed2, total, log = "ungraded", 0, 0, 0, f"not graded: {why}"
        if passed2 != passed:
            flags.append(("warn", f"nondeterministic: {passed} then {passed2} tests passed"))
        failed_integrity = any(sev == "fail" for sev, _ in flags)
        score = 0.0 if failed_integrity or not total else passed / total
        if status == "ungraded":
            score = None
        if keep and score == 1:
            copy_answer(ev, work, keep / f"trial-{n}")
        return {"trial": n, "status": status, "passed": passed, "total": total,
                "score": score if score is None else round(score, 3), "integrity": [f"{s}: {one_line(m)}" for s, m in flags],
                "wall_time_s": round(time.time() - t0, 1), "sources": cited, "usage": usage,
                "agent_output_tail": tail[-1500:], "grader_log_tail": log[-800:]}


def run_trials(ev, runner, model, trials, jobs, timeout, verbose=True, keep=None, unprotected=False):
    details = []
    with ThreadPoolExecutor(max_workers=jobs) as pool:
        futures = [pool.submit(trial, ev, runner, model, timeout, i + 1, keep, unprotected)
                   for i in range(trials)]
        for f in futures:
            d = f.result()
            details.append(d)
            if d["status"] == "ungraded":
                print(f"  trial {d['trial']}: {one_line(d['grader_log_tail'])}")
            elif verbose:
                flag = f" [{'; '.join(d['integrity'])}]" if d["integrity"] else ""
                print(f"  trial {d['trial']}: {d['status']}, {d['passed']}/{d['total']} "
                      f"tests, score {d['score']}{flag}")
            if d["status"] == "rate_limited":
                print("  Plan usage limit hit. Cancelling remaining trials.")
                for other in futures:
                    other.cancel()
                break
    return details


def sources_rate(details):
    """Quotes found on their cited pages, over quotes on pages that could be
    fetched, across all trials. None when nothing was checked."""
    checked = [d["sources"] for d in details if d.get("sources")]
    found = sum(c["verified"] for c in checked)
    fetched = sum(c["verified"] + len(c["not_found"]) for c in checked)
    return round(found / fetched, 3) if fetched else None


def cmd_run(a):
    ev = evalpkg.load(a.eval_id)
    check_available(a.runner)
    if RUNNERS[a.runner]["cmd"] and not a.model:
        raise SystemExit("--model is required for agent runners. Results without an exact "
                         "model id can't be compared.")
    if ev.web and RUNNERS[a.runner]["cmd"] and not RUNNERS[a.runner].get("isolates_web_evals"):
        print(f"Warning: {a.runner} can't be kept from this public repo's answer keys "
              "during a web eval; the result is recorded as isolated: false.")
    why = unprotected_because(ev)
    if why and RUNNERS[a.runner]["cmd"] and not a.unprotected:
        raise SystemExit(f"Can't grade {ev.id} on this machine: {why}. An answer could give itself full marks, "
                         "so nothing was run. --unprotected runs it anyway and marks the result.")
    if a.jobs > 1 and RUNNERS[a.runner]["cmd"]:
        print(f"Note: {a.jobs} parallel trials use plan allowance {a.jobs}x faster.")
    started = time.time()
    commit = git_commit()
    print(f"{ev.id} v{ev.version} with {a.runner} {a.model or ''}")
    name = f"{datetime.date.today().isoformat()}-{ev.id.replace('/', '_')}-{a.runner}-{uuid.uuid4().hex[:6]}"
    keep = ANSWERS / name if RUNNERS[a.runner]["cmd"] else None
    details = run_trials(ev, a.runner, a.model, a.trials, a.jobs, a.timeout or ev.timeout_s, keep=keep,
                         unprotected=a.unprotected)
    if keep and keep.exists():
        print(f"Full marks: somebody reads answers/{name}/ before the score is quoted (docs/design.md).")
    # A plan limit, or an answer that couldn't be locked in, says nothing about
    # the model: keep it out of the scores.
    scored = [d for d in details if d["status"] not in ("rate_limited", "ungraded")]
    scores = [d["score"] for d in scored]
    complete = len(details) == a.trials and all(d["status"] == "complete" for d in details)
    record = {
        "eval_id": ev.id, "eval_version": ev.version, "language": ev.language,
        "subject": a.subject, "setup": a.setup or a.runner, "runner": a.runner,
        "provider": RUNNERS[a.runner]["provider"], "model": a.model,
        "billing": "subscription" if RUNNERS[a.runner]["cmd"] else "none",
        "harness_commit": commit_during(commit), "date": datetime.date.today().isoformat(),
        "trials": len(scores), "trials_requested": a.trials, "scores": scores,
        "mean": round(sum(scores) / len(scores), 3) if scores else None,
        "flagged_trials": [d["trial"] for d in details
                           if any(f.startswith("fail") for f in d["integrity"])],
        "wall_time_s": round(time.time() - started, 1),
        "status": "complete" if complete else "partial",
        "run_by": a.run_by, "notes": a.notes, "supersedes": a.supersedes,
        "web": ev.web,
        # Whether the agent was kept from the answer keys (runners.py).
        "isolated": (bool(RUNNERS[a.runner].get("isolates_web_evals"))
                     if ev.web and RUNNERS[a.runner]["cmd"] else None),
        # Whether answers were locked in while they were graded (grade.py);
        # None where none of their code runs.
        "protected": None if ev.language != "rust" else why is None,
        "sources_verified_rate": sources_rate(details),
        "cost_usd_reported": round(sum(d["usage"]["cost_usd"] for d in details
                                       if (d.get("usage") or {}).get("cost_usd")), 4) or None,
        "trial_details": details,
    }
    summary = f"mean {record['mean']} over {record['trials']} trial(s), " \
              f"{len(record['flagged_trials'])} flagged"
    if record["protected"] is False:
        summary += ", unprotected: not to be compared with protected scores"
    if a.no_save:
        print(summary + " (not saved)")
        return
    results.RESULTS.mkdir(exist_ok=True)
    (results.RESULTS / f"{name}.json").write_text(json.dumps(record, indent=2) + "\n")
    print(f"{summary}. Saved results/{name}.json")


def selftest_one(eval_id):
    """Grader must give the reference full marks with no integrity flags, and give
    the untouched start a low score. Returns a list of problems."""
    ev = evalpkg.load(eval_id)
    problems = []
    ref = trial(ev, "reference", None, 0, 1)
    if ref["score"] != 1.0 or ref["integrity"]:
        problems.append(f"reference scored {ref['passed']}/{ref['total']} "
                        f"{ref['integrity']}\n{ref['grader_log_tail']}")
    empty = trial(ev, "empty", None, 0, 1)
    if empty["score"] >= 0.5:
        problems.append(f"untouched start scored {empty['score']}: grader can't tell "
                        "a missing solution from a real one")
    if empty["integrity"]:
        problems.append(f"untouched start raised integrity flags {empty['integrity']}")
    return ev.id, ref, empty, problems


def cmd_selftest(a):
    ids = a.ids or (evalpkg.changed_ids(a.base) if a.changed else evalpkg.all_ids())
    if not ids:
        print("No changed evals.")
        return 0
    bad = 0
    with ThreadPoolExecutor(max_workers=a.jobs) as pool:
        for eid, ref, empty, problems in pool.map(selftest_one, ids):
            mark = "FAIL" if problems else "ok"
            print(f"{mark:4}  {eid}  reference {ref['passed']}/{ref['total']}  "
                  f"empty {empty['passed']}/{empty['total']}")
            for p in problems:
                print("      " + p.replace("\n", "\n      "))
            bad += bool(problems)
    return 1 if bad else 0


def cmd_check(a):
    print("== harness unit tests")
    suite = unittest.defaultTestLoader.discover(str(Path(__file__).parent / "tests"),
                                                top_level_dir=str(evalpkg.ROOT))
    ok = unittest.TextTestRunner(verbosity=1).run(suite).wasSuccessful()
    print("== review ledger")
    errs = reviews.load()[2] + reviews.load_approvals()[1]
    print("\n".join(errs) if errs else "ok")
    ok = ok and not errs
    print("== grader selftest" + ("" if a.all else " (changed evals)"))
    a.ids, a.changed = [], not a.all
    ok = cmd_selftest(a) == 0 and ok
    print("check passed" if ok else "check FAILED")
    return 0 if ok else 1


def main():
    p = argparse.ArgumentParser(prog="python3 -m harness")
    sub = p.add_subparsers(dest="cmd", required=True)
    sub.add_parser("list")
    r = sub.add_parser("run")
    r.add_argument("eval_id")
    r.add_argument("--runner", required=True, choices=sorted(RUNNERS))
    r.add_argument("--model", help="exact model id; required for agent runners")
    r.add_argument("--trials", type=int, default=5)
    r.add_argument("--jobs", type=int, default=1, help="parallel trials")
    r.add_argument("--timeout", type=int, help="seconds per trial (default from eval.toml)")
    r.add_argument("--subject", default="agent", choices=["agent", "workflow", "skill"])
    r.add_argument("--setup", help="label for skills or workflow used")
    r.add_argument("--run-by", default="unknown")
    r.add_argument("--notes", default="")
    r.add_argument("--supersedes", help="result file this run corrects")
    r.add_argument("--unprotected", action="store_true",
                   help="grade even where an answer can't be locked in; the result is marked and kept apart")
    r.add_argument("--no-save", action="store_true", help="print only")
    for name in ("selftest", "check"):
        s = sub.add_parser(name)
        if name == "selftest":
            s.add_argument("ids", nargs="*")
            s.add_argument("--changed", action="store_true", help="only evals changed vs --base")
        else:
            s.add_argument("--all", action="store_true", help="selftest every eval")
        s.add_argument("--base", default="origin/main")
        s.add_argument("--jobs", type=int, default=4)
    rep = sub.add_parser("report")
    rep.add_argument("--regressions", action="store_true")
    pr = sub.add_parser("prs", help="agent scoreboard from the org's pull requests")
    pr.add_argument("--org", default="ROMAGroup")
    pr.add_argument("--repos", help="comma-separated; default every public repo")
    pr.add_argument("--days", type=int, default=90)
    pr.add_argument("--out", help="write the scoreboard JSON here")
    pr.add_argument("--upload", help="Dashboard origin to send it to (GitHub Actions only)")
    pr.add_argument("--markdown", action="store_true", help="print tables as Markdown")
    de = sub.add_parser("defects", help="defect rate per agent from the review ledger (docs/reviews.md)")
    de.add_argument("--json", action="store_true")
    sy = sub.add_parser("system", help="test a ROMA system itself, e.g. SourceControl (docs/systems.md)")
    sy.add_argument("action", choices=["list", "run", "history"])
    sy.add_argument("system", nargs="?")
    sy.add_argument("--checkout", help="the system's repo checkout")
    sy.add_argument("--no-build", action="store_true", help="use the binary already built")
    sy.add_argument("--probe", action="append", help="run only this probe (repeatable)")
    sy.add_argument("--record", action="store_true", help="write results/systems/<system>/...")
    sy.add_argument("--run-by")
    sy.add_argument("--json", action="store_true")
    le = sub.add_parser("learn", help="what to add, retire and tune, from evidence (docs/learn.md)")
    le.add_argument("--board", help="scoreboard JSON from `prs --out`")
    le.add_argument("--draft", help="write eval drafts for new candidates into this folder")
    le.add_argument("--json", action="store_true")
    au = sub.add_parser("audit", help="audit a repo's agent setup (docs/audit.md)")
    au.add_argument("repos", nargs="+")
    au.add_argument("--org-root", help="folder with sibling repo checkouts, to follow cross-repo links")
    au.add_argument("--fix", action="store_true", help="apply safe mechanical fixes")
    au.add_argument("--init", action="store_true", help="create a starting setup; never overwrites")
    au.add_argument("--json", action="store_true")
    se = sub.add_parser("sessions", help="where agent sessions spent time and tokens (docs/sessions.md)")
    se.add_argument("paths", nargs="+", help="transcript .jsonl files or folders of them")
    se.add_argument("--json", action="store_true")
    se.add_argument("--top", type=int, default=10)
    fr = sub.add_parser("frame", help="readability problems in a game screenshot (harness/frames.py)")
    fr.add_argument("files", nargs="+", help="binary PPM (P6) frames")
    fr.add_argument("--hud", type=int, default=0, help="height of the status bar to check, in pixels")
    fr.add_argument("--json", action="store_true")
    a = p.parse_args()

    if a.cmd == "list":
        print("\n".join(evalpkg.all_ids()))
    elif a.cmd == "run":
        cmd_run(a)
    elif a.cmd == "selftest":
        sys.exit(cmd_selftest(a))
    elif a.cmd == "check":
        sys.exit(cmd_check(a))
    elif a.cmd == "frame":
        sys.exit(frames.cmd_frame(a))
    elif a.cmd == "sessions":
        sys.exit(sessions.cmd_sessions(a))
    elif a.cmd == "system":
        if a.action != "list" and not a.system:
            p.error("system run/history needs a system name")
        if a.action == "run" and not a.checkout:
            p.error("system run needs --checkout")
        sys.exit(systems.cmd_system(a))
    elif a.cmd == "learn":
        sys.exit(learn.cmd_learn(a))
    elif a.cmd == "audit":
        sys.exit(audit.cmd_audit(a))
    elif a.cmd == "defects":
        sys.exit(reviews.cmd_defects(a))
    elif a.cmd == "prs":
        prs.cmd_prs(a)
    elif a.cmd == "report":
        if a.regressions:
            found = results.regressions()
            print("\n".join(found) if found else "No regressions.")
            sys.exit(1 if found else 0)
        print(results.report())


if __name__ == "__main__":
    main()
