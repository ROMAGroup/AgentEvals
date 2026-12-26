"""Review ledger: defects found in merged PRs, and which PRs were reviewed.

    python3 -m harness defects            # defect rate per author session and model
    python3 -m harness defects --json

The scoreboard (prs.py) shows which PRs held up as far as GitHub can tell.
This adds what an independent review found: every confirmed defect, who made
it, what kind it was and how it was caught, and every PR that was reviewed,
so a defect rate has a real denominator. Format and rules: docs/reviews.md.
"""
import json
import re
from collections import defaultdict
from pathlib import Path

from .evalpkg import ROOT

REVIEWS = ROOT / "reviews"
FINDING_SCHEMA = "roma.review-finding/1"
BATCH_SCHEMA = "roma.review-batch/1"

KINDS = {"logic-bug", "security", "test-gap", "weakened-check", "cross-repo",
         "docs-wrong", "ci", "data-loss", "performance"}
SEVERITIES = {"high", "medium", "low"}
CAUGHT_BY = {"independent-review", "author-later", "ci", "user", "production"}
HOW = {"read", "existing-tests", "new-test", "fuzz", "manual-run", "red-team"}
STATUS = {"confirmed", "fixed", "wont-fix", "retracted"}
FINDING_FIELDS = {
    "schema": str, "id": str, "found_on": str, "repo": str, "pr": int,
    "author_session": str, "author_model": str, "kind": str, "severity": str,
    "caught_by": str, "how": str, "status": str, "summary": str,
    "fix": str, "issue": str, "reviewer": str,
}
BATCH_FIELDS = {"schema": str, "id": str, "reviewed_on": str, "reviewer": str, "prs": list}
PR_FIELDS = {"repo": str, "pr": int, "author_session": str, "author_model": str}
APPROVAL_SCHEMA = "roma.review-approval/1"
APPROVAL_FIELDS = {"schema": str, "repo": str, "pr": int, "head_sha": str, "reviewer": str,
                   "reviewed_at": str, "result": str, "notes": str}
# Checked where they are given. What `evidence` holds is compared with GitHub
# by the handbook's tools/review_record.py.
APPROVAL_OPTIONAL = {"review_kind": str, "evidence": dict}
REVIEW_KINDS = {"independent", "same-session"}


def _check(obj, fields, where):
    errs = []
    for k, t in fields.items():
        if k not in obj:
            errs.append(f"{where}: missing `{k}`")
        elif not isinstance(obj[k], t) or (t is int and isinstance(obj[k], bool)):
            errs.append(f"{where}: `{k}` must be {t.__name__}")
    for k in obj:
        if k not in fields:
            errs.append(f"{where}: unknown field `{k}`")
    return errs


def validate_finding(f, where="finding"):
    errs = _check(f, FINDING_FIELDS, where)
    if errs:
        return errs
    if f["schema"] != FINDING_SCHEMA:
        errs.append(f"{where}: schema must be {FINDING_SCHEMA}")
    for k, allowed in (("kind", KINDS), ("severity", SEVERITIES), ("caught_by", CAUGHT_BY),
                       ("how", HOW), ("status", STATUS)):
        if f[k] not in allowed:
            errs.append(f"{where}: `{k}` is {f[k]!r}; one of {sorted(allowed)}")
    if f["status"] == "fixed" and not f["fix"]:
        errs.append(f"{where}: status `fixed` needs the fix PR in `fix`")
    if "/" not in f["repo"]:
        errs.append(f"{where}: `repo` must be owner/name")
    return errs


def validate_batch(b, where="batch"):
    errs = _check(b, BATCH_FIELDS, where)
    if errs:
        return errs
    if b["schema"] != BATCH_SCHEMA:
        errs.append(f"{where}: schema must be {BATCH_SCHEMA}")
    for i, p in enumerate(b["prs"]):
        errs += _check(p, PR_FIELDS, f"{where} prs[{i}]") if isinstance(p, dict) \
            else [f"{where} prs[{i}]: must be an object"]
    return errs


def load(root=REVIEWS):
    """(findings, batches, errors). Errors make `check` fail."""
    root = Path(root)
    findings, batches, errs, ids = [], [], [], set()
    for kind, folder, check, out in (("finding", "findings", validate_finding, findings),
                                     ("batch", "batches", validate_batch, batches)):
        for p in sorted((root / folder).glob("*.json")):
            try:
                obj = json.loads(p.read_text())
            except (ValueError, OSError) as e:
                errs.append(f"{p.name}: {e}")
                continue
            e = check(obj, p.name) if isinstance(obj, dict) else [f"{p.name}: must be an object"]
            if not e and obj["id"] != p.stem:
                e = [f"{p.name}: `id` must equal the file name ({p.stem})"]
            if not e and (kind, obj["id"]) in ids:
                e = [f"{p.name}: duplicate id"]
            errs += e
            if not e:
                ids.add((kind, obj["id"]))
                out.append(obj)
    reviewed = {(p["repo"].lower(), p["pr"]) for b in batches for p in b["prs"]}
    for f in findings:
        if (f["repo"].lower(), f["pr"]) not in reviewed:
            errs.append(f"{f['id']}: {f['repo']}#{f['pr']} is in no review batch; "
                        "add it to the batch that found it so the rate has a denominator")
    return findings, batches, errs


def approval_name(a):
    """An author's own review has its own name, so it never takes the place
    of another session's verdict on the same head."""
    own = "-same-session" if a.get("review_kind") == "same-session" else ""
    return f"{a['repo'].replace('/', '-').lower()}-{a['pr']}-{a['head_sha'][:12]}{own}"


def validate_approval(a, where="approval"):
    """Pre-merge pass records the review gate reads (DevelopmentHandbook
    standards/review-before-merge.md). The gate re-checks them too."""
    errs = _check(a, APPROVAL_FIELDS | {k: t for k, t in APPROVAL_OPTIONAL.items() if k in a}, where)
    if errs:
        return errs
    if a["schema"] != APPROVAL_SCHEMA:
        errs.append(f"{where}: schema must be {APPROVAL_SCHEMA}")
    if not re.fullmatch(r"[0-9a-f]{40}", a["head_sha"]):
        errs.append(f"{where}: `head_sha` must be a full 40-character commit id")
    if a["result"] not in ("pass", "changes-requested"):
        errs.append(f"{where}: `result` is {a['result']!r}; pass or changes-requested")
    if not re.fullmatch(r"\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ", a["reviewed_at"]):
        errs.append(f"{where}: `reviewed_at` must be UTC like 2026-12-12T09:30:00Z")
    if "/" not in a["repo"]:
        errs.append(f"{where}: `repo` must be owner/name")
    # Optional: old records are all by another session. The gate ignores a
    # pass with a kind it doesn't know, so a typo must fail here.
    kind = a.get("review_kind", "independent")
    if kind not in REVIEW_KINDS:
        errs.append(f"{where}: `review_kind` is {kind!r}; one of {sorted(REVIEW_KINDS)}")
    if kind == "same-session" and not a["notes"].strip():
        errs.append(f"{where}: a same-session review needs `notes` on what was run")
    return errs


def load_approvals(root=REVIEWS):
    """(approvals, errors). The file name must be approval_name(record), which
    is what the gate looks up."""
    out, errs = [], []
    for p in sorted((Path(root) / "approvals").glob("*")):
        if p.name == "README.md":
            continue
        try:
            a = json.loads(p.read_text())
        except (ValueError, OSError) as e:
            errs.append(f"{p.name}: {e}")
            continue
        e = validate_approval(a, p.name) if isinstance(a, dict) else [f"{p.name}: must be an object"]
        if not e and p.name != approval_name(a) + ".json":
            e = [f"{p.name}: must be named {approval_name(a)}.json or the gate won't find it"]
        errs += e
        if not e:
            out.append(a)
    return out, errs


def review_waits(approvals):
    """{(repo, pr): first pass time} for the scoreboard's wait numbers."""
    out = {}
    for a in approvals:
        if a["result"] == "pass":
            k = (a["repo"].lower(), a["pr"])
            out[k] = min(out.get(k, a["reviewed_at"]), a["reviewed_at"])
    return out


def counted(findings):
    """Findings that count as defects: everything but retracted ones."""
    return [f for f in findings if f["status"] != "retracted"]


def per_pr(findings, batches):
    """{(repo, pr): {author_session, author_model, defects, kinds}} for every reviewed PR."""
    out = {}
    for b in batches:
        for p in b["prs"]:
            out.setdefault((p["repo"].lower(), p["pr"]), {
                "author_session": p["author_session"], "author_model": p["author_model"],
                "defects": 0, "kinds": []})
    for f in counted(findings):
        rec = out.get((f["repo"].lower(), f["pr"]))
        if rec is not None:
            rec["defects"] += 1
            rec["kinds"] = sorted(set(rec["kinds"]) | {f["kind"]})
    return out


def rates(findings, batches, key="author_session"):
    """One row per author: PRs reviewed, PRs with a defect, defect rate,
    defects by kind and severity."""
    prs = per_pr(findings, batches)
    groups = defaultdict(lambda: {"reviewed": 0, "with_defects": 0, "defects": 0,
                                  "kinds": defaultdict(int), "severities": defaultdict(int)})
    for rec in prs.values():
        g = groups[rec[key] or "unknown"]
        g["reviewed"] += 1
        g["with_defects"] += rec["defects"] > 0
        g["defects"] += rec["defects"]
    for f in counted(findings):
        rec = prs.get((f["repo"].lower(), f["pr"]))
        if rec is None:
            continue
        g = groups[rec[key] or "unknown"]
        g["kinds"][f["kind"]] += 1
        g["severities"][f["severity"]] += 1
    rows = []
    for k in sorted(groups):
        g = groups[k]
        rows.append({key: k, "reviewed": g["reviewed"], "with_defects": g["with_defects"],
                     "defect_rate": round(g["with_defects"] / g["reviewed"], 3),
                     "defects": g["defects"], "kinds": dict(sorted(g["kinds"].items())),
                     "severities": dict(sorted(g["severities"].items()))})
    return rows


def table(rows, key):
    head = (key, "reviewed", "with defects", "rate", "defects", "kinds")
    lines = [head] + [(r[key], r["reviewed"], r["with_defects"], f"{r['defect_rate']:.0%}",
                       r["defects"], ", ".join(f"{k} {v}" for k, v in r["kinds"].items()) or "-")
                      for r in rows]
    w = [max(len(str(l[i])) for l in lines) for i in range(len(head))]
    return "\n".join("  ".join(str(c).ljust(x) for c, x in zip(l, w)) for l in lines)


def cmd_defects(a):
    findings, batches, errs = load()
    if errs:
        print("\n".join(errs))
        return 1
    out = {k: rates(findings, batches, k) for k in ("author_session", "author_model")}
    if a.json:
        print(json.dumps(out, indent=1))
        return 0
    for k, rows in out.items():
        print(table(rows, k) if rows else "No reviews recorded.")
        print()
    n = len({(p["repo"].lower(), p["pr"]) for b in batches for p in b["prs"]})
    print(f"{len(counted(findings))} defects in {n} reviewed PRs, {len(batches)} review batches. "
          "Authors with under 10 reviewed PRs are too few to rank.")
    return 0
