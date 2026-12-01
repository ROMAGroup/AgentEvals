"""Run an eval against an agent CLI and record the result.

    python3 -m harness list
    python3 -m harness run <eval-id> --runner claude --model <id> --trials 5
    python3 -m harness run <eval-id> --runner reference   # grader must pass
    python3 -m harness run <eval-id> --runner empty       # grader must fail

Each trial copies the eval's start/ into a fresh temp folder, runs the agent
there, then copies the hidden tests/ in and runs them. The agent never sees the
tests. Score per trial = fraction of tests passed.
"""
import argparse
import datetime
import json
import re
import shutil
import subprocess
import sys
import tempfile
import time
import uuid
from pathlib import Path

from .runners import RUNNERS, check_available, plan_env

ROOT = Path(__file__).resolve().parent.parent
EVALS = ROOT / "evals"
RESULTS = ROOT / "results"


def find_evals():
    return sorted(str(p.parent.relative_to(EVALS)) for p in EVALS.glob("*/*/eval.md")
                  if not p.parent.name.startswith("_"))


def eval_version(eval_dir):
    m = re.search(r"^- version:\s*(\d+)", (eval_dir / "eval.md").read_text(), re.M)
    if not m:
        raise SystemExit(f"{eval_dir}/eval.md has no '- version: N' line")
    return int(m.group(1))


def git_commit():
    try:
        sha = subprocess.run(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True,
                             capture_output=True, check=True).stdout.strip()
        dirty = subprocess.run(["git", "status", "--porcelain", "evals", "harness"],
                               cwd=ROOT, text=True, capture_output=True).stdout.strip()
        return sha + ("-dirty" if dirty else "")
    except (OSError, subprocess.CalledProcessError):
        return "unknown"


def run_agent(runner, prompt, model, workdir, timeout):
    """Returns (status, agent_output_tail)."""
    spec = RUNNERS[runner]
    if spec["cmd"] is None:
        return "complete", ""
    try:
        proc = subprocess.run(spec["cmd"](prompt, model), cwd=workdir, env=plan_env(),
                              text=True, capture_output=True, timeout=timeout,
                              stdin=subprocess.DEVNULL)
    except subprocess.TimeoutExpired:
        return "timeout", ""
    out = (proc.stdout + proc.stderr)[-4000:]
    if proc.returncode != 0:
        # Plan usage limits usually surface here. Record, don't hide.
        limited = re.search(r"usage limit|rate limit|quota|429", out, re.I)
        return ("rate_limited" if limited else "crashed"), out
    return "complete", out


def grade(eval_dir, workdir):
    """Copy hidden tests in and run them. Returns (passed, total)."""
    tests = workdir / "tests"
    if tests.exists():
        shutil.rmtree(tests)  # ignore anything the agent wrote there
    shutil.copytree(eval_dir / "tests", tests)
    (tests / "__init__.py").touch()
    proc = subprocess.run([sys.executable, "-I", "-m", "unittest", "discover",
                           "-s", "tests", "-t", "."], cwd=workdir, text=True,
                          capture_output=True, timeout=120)
    out = proc.stderr
    ran = re.search(r"Ran (\d+) test", out)
    total = int(ran.group(1)) if ran else 0
    bad = sum(int(n) for n in re.findall(r"(?:failures|errors)=(\d+)", out))
    if total == 0:
        # Usually an import or syntax error in the agent's code: that is a fail,
        # but print it so a broken grader can be told apart.
        print(out[-1500:], file=sys.stderr)
        return 0, expected_count(eval_dir)
    return total - bad, total


def expected_count(eval_dir):
    """Number of test methods in the eval, so an import crash scores 0/N, not 0/0."""
    return sum(len(re.findall(r"^\s+def test_", f.read_text(), re.M))
               for f in (eval_dir / "tests").glob("test_*.py"))


def run(args):
    eval_dir = EVALS / args.eval_id
    if not (eval_dir / "eval.md").exists():
        raise SystemExit(f"No eval at {eval_dir}")
    check_available(args.runner)
    if RUNNERS[args.runner]["cmd"] and not args.model:
        raise SystemExit("--model is required for agent runners. Results without "
                         "an exact model id can't be compared.")
    prompt = (eval_dir / "task.md").read_text()
    scores, statuses, details = [], [], []
    started = time.time()
    for i in range(args.trials):
        with tempfile.TemporaryDirectory(prefix="agentevals-") as tmp:
            work = Path(tmp)
            src = eval_dir / ("reference" if args.runner == "reference" else "start")
            shutil.copytree(src, work, dirs_exist_ok=True)
            t0 = time.time()
            status, tail = run_agent(args.runner, prompt, args.model, work, args.timeout)
            passed, total = grade(eval_dir, work)
            score = passed / total if total else 0.0
            statuses.append(status)
            # A plan limit is not the model's failure: keep it out of the scores,
            # but keep it in trial_details.
            if status != "rate_limited":
                scores.append(round(score, 3))
            details.append({"trial": i + 1, "status": status, "passed": passed,
                            "total": total, "wall_time_s": round(time.time() - t0, 1),
                            "agent_output_tail": tail[-1500:]})
            print(f"trial {i + 1}/{args.trials}: {status}, {passed}/{total} tests")
            if status == "rate_limited":
                print("Plan usage limit hit. Stopping; partial result recorded.")
                break

    overall = "complete" if all(s == "complete" for s in statuses) \
        and len(statuses) == args.trials else "partial"
    record = {
        "eval_id": args.eval_id,
        "eval_version": eval_version(eval_dir),
        "subject": args.subject,
        "setup": args.setup or args.runner,
        "runner": args.runner,
        "provider": RUNNERS[args.runner]["provider"],
        "model": args.model,
        "billing": "subscription" if RUNNERS[args.runner]["cmd"] else "none",
        "harness_commit": git_commit(),
        "date": datetime.date.today().isoformat(),
        "trials": len(scores),
        "trials_requested": args.trials,
        "scores": scores,
        "mean": round(sum(scores) / len(scores), 3) if scores else None,
        "wall_time_s": round(time.time() - started, 1),
        "status": overall,
        "run_by": args.run_by,
        "notes": args.notes,
        "supersedes": None,
        "trial_details": details,
    }
    if args.no_save:
        print(json.dumps({k: v for k, v in record.items() if k != "trial_details"}, indent=2))
        return
    RESULTS.mkdir(exist_ok=True)
    name = f"{record['date']}-{args.eval_id.replace('/', '_')}-{args.runner}-{uuid.uuid4().hex[:6]}.json"
    (RESULTS / name).write_text(json.dumps(record, indent=2) + "\n")
    print(f"mean {record['mean']} over {record['trials']} trial(s). Saved results/{name}")


def main():
    p = argparse.ArgumentParser(prog="python3 -m harness")
    sub = p.add_subparsers(dest="cmd", required=True)
    sub.add_parser("list")
    r = sub.add_parser("run")
    r.add_argument("eval_id")
    r.add_argument("--runner", required=True, choices=sorted(RUNNERS))
    r.add_argument("--model", help="exact model id; recorded in the result")
    r.add_argument("--trials", type=int, default=5)
    r.add_argument("--timeout", type=int, default=1200, help="seconds per trial")
    r.add_argument("--subject", default="agent", choices=["agent", "workflow", "skill"])
    r.add_argument("--setup", help="label for skills or workflow used")
    r.add_argument("--run-by", default="unknown")
    r.add_argument("--notes", default="")
    r.add_argument("--no-save", action="store_true",
                   help="print only; for grader checks, not real runs")
    args = p.parse_args()
    if args.cmd == "list":
        print("\n".join(find_evals()))
    else:
        run(args)


if __name__ == "__main__":
    main()
