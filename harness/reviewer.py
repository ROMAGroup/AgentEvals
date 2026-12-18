"""roma-reviewer: checks an AI review's verdict and posts it as the App.
See docs/reviewer.md. Run by .github/workflows/reviewer.yml.

    python3 -m harness.reviewer prepare --repo ROMAGroup/X --pr 12 --out pr.json
    python3 -m harness.reviewer post --repo ROMAGroup/X --pr 12 --head SHA --verdict claude.json [--publish]

The verdict comes from a job that ran the PR's code, so `post` trusts nothing
in it: it must name the head that was asked for, and be well formed.
"""
import argparse
import json
import os
import re
import sys
import urllib.request

ORG = "ROMAGroup"
MAX_BODY = 60000  # GitHub's limit is 65536
DOCS = re.compile(r"\.(md|txt)$|(^|/)LICENSE$", re.I)
_STR = {"type": "string"}


def _rows(*keys):
    return {"type": "array", "items": {"type": "object", "additionalProperties": False,
                                       "required": list(keys), "properties": {k: _STR for k in keys}}}


FIELDS = {"findings": ("where", "problem", "failing_input"),
          "sabotage": ("change", "failing_test"), "commands": ("command", "result")}
SCHEMA = {"type": "object", "additionalProperties": False,
          "required": ["head_sha", "result", "summary", *FIELDS],
          "properties": {"head_sha": _STR, "result": {"enum": ["pass", "changes-requested"]},
                         "summary": _STR, **{k: _rows(*v) for k, v in FIELDS.items()}}}


def api(path, body=None):
    headers = {"Accept": "application/vnd.github+json", "User-Agent": "roma-reviewer"}
    if os.environ.get("GITHUB_TOKEN"):
        headers["Authorization"] = "Bearer " + os.environ["GITHUB_TOKEN"]
    data = json.dumps(body).encode() if body is not None else None
    req = urllib.request.Request("https://api.github.com" + path, data=data, headers=headers)
    with urllib.request.urlopen(req, timeout=30) as r:
        return json.load(r)


def pages(path):
    out, page = [], 1
    while True:
        got = api(f"{path}?per_page=100&page={page}")
        out += got
        if len(got) < 100:
            return out
        page += 1


def target(repo, pr):
    """The repo and PR number, checked: they come from a person's input."""
    if not re.fullmatch(ORG + r"/[A-Za-z0-9._-]+", repo) or repo.split("/")[1] in (".", ".."):
        raise SystemExit(f"not a {ORG} repository: {repo!r}")
    if not re.fullmatch(r"[1-9][0-9]{0,8}", str(pr)):
        raise SystemExit(f"not a PR number: {pr!r}")
    return repo, int(pr)


def refuse(pr, repo):
    """Why this PR can't be reviewed, or None."""
    if pr["state"] != "open":
        return "the PR is not open"
    if ((pr["head"].get("repo") or {}).get("full_name") or "").lower() != repo.lower():
        return "the PR comes from a fork; its code is not run here"
    return None


def problems(v, head):
    """Why a verdict can't be used; [] when it can."""
    if not isinstance(v, dict):
        return ["no verdict"]
    errs = [f"`{k}` missing or not text" for k in ("head_sha", "result", "summary")
            if not isinstance(v.get(k), str) or not v[k].strip()]
    for name, keys in FIELDS.items():
        rows = v.get(name)
        if not isinstance(rows, list) or not all(
                isinstance(r, dict) and all(isinstance(r.get(k), str) and r[k].strip() for k in keys)
                for r in rows):
            errs.append(f"`{name}` is malformed")
    if errs:
        return errs
    if v["head_sha"] != head:
        errs.append("it is for another commit")
    if v["result"] not in ("pass", "changes-requested"):
        errs.append("result is not pass or changes-requested")
    if v["result"] == "pass" and v["findings"]:
        errs.append("a pass can't have findings")
    if v["result"] == "changes-requested" and not v["findings"]:
        errs.append("changes requested without a finding")
    return errs


def event(v, files):
    """The GitHub review type. A pass on code that no sabotage run or command
    backs is only a comment, which the review gate never counts."""
    if v["result"] == "changes-requested":
        return "REQUEST_CHANGES"
    code = any(not DOCS.search(f) for f in files)
    return "COMMENT" if code and not (v["sabotage"] and v["commands"]) else "APPROVE"


def body(v, kind, run_url):
    def safe(s):  # model text: no pings, no hidden HTML
        return s.replace("@", "@\u200b").replace("<", "&lt;")
    out = [f"**{v['result']}** at `{v['head_sha'][:12]}`", "", safe(v["summary"])]
    if kind == "COMMENT":
        out += ["", "Not an approval: the review didn't run the code and sabotage it."]
    for name, keys in FIELDS.items():
        if v[name]:
            out += ["", f"### {name.capitalize()}"]
            out += ["- " + " -> ".join(safe(" ".join(r[k].split())) for k in keys) for r in v[name]]
    text = "\n".join(out)
    if len(text) > MAX_BODY:
        text = text[:MAX_BODY] + "\n\n(cut: too long)"
    return text + f"\n\nAI review by roma-reviewer. [Run]({run_url})"


def prepare(a):
    repo, n = target(a.repo, a.pr)
    pr = api(f"/repos/{repo}/pulls/{n}")
    why = refuse(pr, repo)
    if why:
        raise SystemExit(f"{repo}#{n}: {why}")
    past = [{"by": r["user"]["login"], "state": r["state"], "commit": r["commit_id"], "body": r["body"]}
            for r in pages(f"/repos/{repo}/pulls/{n}/reviews") if r.get("user")]
    with open(a.out, "w", encoding="utf-8") as f:
        json.dump({"repo": repo, "pr": n, "head_sha": pr["head"]["sha"], "base_ref": pr["base"]["ref"],
                   "title": pr["title"], "description": pr["body"], "earlier_reviews": past}, f, indent=1)
    if os.environ.get("GITHUB_OUTPUT"):
        with open(os.environ["GITHUB_OUTPUT"], "a") as f:
            f.write(f"head={pr['head']['sha']}\nname={repo.split('/')[1]}\n")


def post(a):
    repo, n = target(a.repo, a.pr)
    with open(a.verdict, encoding="utf-8") as f:
        run = json.load(f)
    v = None if run.get("is_error") else run.get("structured_output")
    errs = problems(v, a.head)
    if errs:
        raise SystemExit("verdict refused: " + "; ".join(errs))
    pr = api(f"/repos/{repo}/pulls/{n}")
    if refuse(pr, repo) or pr["head"]["sha"] != a.head:
        raise SystemExit("the PR closed or changed during the review: nothing posted")
    files = [f["filename"] for f in pages(f"/repos/{repo}/pulls/{n}/files")]
    kind = event(v, files)
    text = body(v, kind, os.environ.get("RUN_URL", ""))
    print(f"{repo}#{n}: {kind}\n\n{text}")
    if a.publish:
        done = api(f"/repos/{repo}/pulls/{n}/reviews", {"commit_id": a.head, "event": kind, "body": text})
        print("\nposted:", done["html_url"])


def main(argv=None):
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest="action", required=True)
    sub.add_parser("schema")
    for name in ("prepare", "post"):
        p = sub.add_parser(name)
        p.add_argument("--repo", required=True)
        p.add_argument("--pr", required=True)
        if name == "prepare":
            p.add_argument("--out", required=True)
        else:
            p.add_argument("--head", required=True)
            p.add_argument("--verdict", required=True)
            p.add_argument("--publish", action="store_true")
    a = ap.parse_args(argv)
    if a.action == "schema":
        print(json.dumps(SCHEMA))
    else:
        {"prepare": prepare, "post": post}[a.action](a)
    return 0


if __name__ == "__main__":
    sys.exit(main())
