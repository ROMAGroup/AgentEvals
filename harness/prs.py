"""Agent scoreboard: score every pull request in an organisation's public repos.

    python3 -m harness prs --org ROMAGroup [--days 90] [--out scoreboard.json]
    python3 -m harness prs ... --upload https://dashboard.example.com
    python3 -m harness prs ... --cache prs-cache.json   # reads long-closed PRs once

Answers "which agent and model ship work that holds up, and what did it cost?"
from public GitHub data only. How each number is worked out, and what it
misses: docs/scoreboard.md.

Collection (`collect`) talks to GitHub; scoring (`score_repo`, `aggregate`) is
pure and unit-tested with fake data.
"""
import datetime as dt
import json
import math
import os
import re
import statistics
import urllib.error
import urllib.parse
import urllib.request
from collections import defaultdict
from concurrent.futures import ThreadPoolExecutor

from . import reviews

SCHEMA = "roma.agent-scoreboard/1"
# Game repos' headless playtest summary, read from the CI annotation of a job
# named `playtest` (Driftlight's INTERFACES.md, version 1).
PLAYTEST_SCHEMA = "roma.playtest/1"
PLAYTEST_JOB = "playtest"
API = "https://api.github.com"
# A merged PR counts as settled once nothing reverted or fixed it for this long.
SETTLE_DAYS = 14
FIXUP_DAYS = 14
FAILED = {"failure", "timed_out", "startup_failure"}
NOT_MEASURED = [
    "Agent time and tokens per PR, unless the PR body has `Agent-Time:` and "
    "`Agent-Tokens:` lines; `reported_usage` counts the PRs that do.",
    "The prompt itself: GitHub doesn't have it. PRs are grouped by agent and "
    "model; the task thread or session is kept so prompts can be joined later.",
    "Fix-ups that don't name the PR they fix, and bugs found later by other means "
    "unless recorded in the review ledger (docs/reviews.md); `defect_rate` is over "
    "reviewed PRs only.",
    "Game playtests in private repos (not read), and which playtest warnings a PR "
    "introduced rather than inherited from main.",
]


# ---------- who made it ----------

TRAILER = re.compile(r"^co-authored-by:\s*(?P<name>[^<\n]+?)\s*<", re.I | re.M)
MODEL_NAME = re.compile(r"\b(claude|gpt|codex|gemini|o\d)\b", re.I)


def agent_of(pr, commit_messages):
    """(agent, model) for a PR from its branch, body and commit trailers.
    agent is "human" when nothing marks it as an agent's."""
    branch = (pr.get("head") or {}).get("ref", "")
    body = pr.get("body") or ""
    text = "\n".join(commit_messages)
    models = []
    for m in TRAILER.finditer(text):
        name = m.group("name").strip()
        if MODEL_NAME.search(name):
            models.append(name)
    agent = "human"
    low = (branch + "\n" + body + "\n" + text).lower()
    if (branch.startswith("claude/") or "claude-session:" in low
            or "generated with [claude code]" in low
            or any(n.lower().startswith("claude") for n in models)):
        agent = "claude-code"
    elif branch.startswith("codex/") or "chatgpt.com/codex" in low or \
            any("codex" in n.lower() or n.lower().startswith("gpt") for n in models):
        agent = "codex"
    elif branch.startswith("gemini/") or any("gemini" in n.lower() for n in models):
        agent = "gemini"
    elif branch.startswith("copilot/") or (pr.get("user") or {}).get("login") == "Copilot":
        agent = "copilot"
    if not models:
        model = "unknown" if agent != "human" else ""
    else:
        distinct = sorted(set(models))
        model = distinct[0] if len(distinct) == 1 else "mixed"
    return agent, model


def task_of(pr, commit_messages):
    """The task the agent was given: a project thread id or a session id, if
    the PR names one. Lets results be joined with prompts kept elsewhere."""
    body = pr.get("body") or ""
    m = re.search(r"[?&]thread=(cmsg_[A-Za-z0-9]+)", body)
    if m:
        return m.group(1)
    m = re.search(r"claude-session:\s*\S*/(session_[A-Za-z0-9]+)", "\n".join(commit_messages), re.I)
    return m.group(1) if m else ""


# GitHub accounts only agents act as, if there are any (ROMA has none today).
# A PR opened by one is an agent's PR on GitHub's word, not on its trailers.
AGENT_LOGINS = {x.strip() for x in os.environ.get("ROMA_AGENT_LOGINS", "roma-agent").split(",")
                if x.strip()}


def identity_of(pr):
    """(author_login, verified): verified when the PR was opened by an agent-only
    account. PRs from the shared account are unverified."""
    login = (pr.get("user") or {}).get("login") or ""
    return login, login in AGENT_LOGINS


AGENT_TIME = re.compile(r"^\W*agent-time:\s*(\d+(?:\.\d+)?)\s*(h|hours?|m|min|minutes?)\b", re.I | re.M)
AGENT_TOKENS = re.compile(r"^\W*agent-tokens:\s*([\d,]+)\b", re.I | re.M)


def reported_usage(body):
    """(minutes, tokens) the agent reported in the PR body, or None each.
    Lines: `Agent-Time: 42 min` and `Agent-Tokens: 350000` (handbook reporting.md)."""
    minutes = tokens = None
    m = AGENT_TIME.search(body or "")
    if m:
        minutes = float(m.group(1)) * (60 if m.group(2).lower().startswith("h") else 1)
        minutes = round(minutes, 1)
    m = AGENT_TOKENS.search(body or "")
    if m:
        tokens = int(m.group(1).replace(",", ""))
    return minutes, tokens


# ---------- game playtest (read from CI annotations) ----------

def _count(v):
    return v if isinstance(v, int) and not isinstance(v, bool) and v >= 0 else None


def playtest_of(annotations):
    """The `roma.playtest/1` summary among one check run's annotations, cut
    down to the fields the scoreboard keeps, or None. Annotation text comes
    from the game repo's CI, so anything malformed is ignored, not trusted."""
    for a in annotations or []:
        if a.get("title") != PLAYTEST_SCHEMA:
            continue
        try:
            s = json.loads(a.get("message") or "")
        except ValueError:
            continue
        if not isinstance(s, dict) or s.get("schema") != PLAYTEST_SCHEMA \
                or s.get("result") not in ("pass", "warn", "fail"):
            continue
        counts = s.get("failure_counts") if isinstance(s.get("failure_counts"), dict) else {}
        kinds = s.get("warning_kinds") if isinstance(s.get("warning_kinds"), list) else []
        return {
            "result": s["result"],
            "game": str(s.get("game", ""))[:40],
            "matches": _count(s.get("matches")),
            "failures": _count(s.get("failures")),
            "failure_counts": {str(k)[:20]: v for k, v in list(counts.items())[:10]
                               if _count(v) is not None},
            "warnings": _count(s.get("warnings")),
            "warning_kinds": sorted({str(k)[:30] for k in kinds[:10]}),
        }
    return None


# ---------- scoring (pure) ----------

def ts(s):
    return dt.datetime.fromisoformat(s.replace("Z", "+00:00")) if s else None


def hours(a, b):
    return round((b - a).total_seconds() / 3600, 2)


def run_minutes(run):
    start, end = ts(run.get("run_started_at") or run.get("created_at")), ts(run.get("updated_at"))
    if not start or not end or run.get("status") != "completed":
        return 0.0
    return max(0.0, (end - start).total_seconds() / 60)


def ci_state(runs):
    """success / failure / pending / none for one commit's workflow runs. The
    latest attempt of each workflow wins."""
    latest = {}
    for r in runs:
        k = r.get("workflow_id") or r.get("name")
        if k not in latest or (r.get("run_attempt", 1), r.get("id", 0)) > \
                (latest[k].get("run_attempt", 1), latest[k].get("id", 0)):
            latest[k] = r
    if not latest:
        return "none"
    if any(r.get("status") != "completed" for r in latest.values()):
        return "pending"
    if any(r.get("conclusion") in FAILED for r in latest.values()):
        return "failure"
    return "success"


def refers_to(text, number, repo=""):
    """True when text names PR `number`: `#n`, or a /pull/n link. Given `repo`
    (owner/name), only that repo's /pull/n links count, not another repo's."""
    owner = rf"(?<![\w.-]){re.escape(repo)}" if repo else ""
    return re.search(rf"(?<![\w/]){re.escape('#' + str(number))}\b", text or "") is not None \
        or re.search(rf"{owner}/pull/{number}\b", text or "", re.I) is not None


FIX_TITLE = re.compile(r"^\s*(\[[^\]]*\]\s*)?(fix|fixes|fixed|repair|hotfix|revert|follow[- ]up)\b", re.I)
TROUBLE = re.compile(r"\b(fix\w*|fail\w*|broke\w*|bug\w*|regress\w*|wrong|crash\w*|revert\w*)", re.I)


def fixes(other, number, repo=""):
    """True when PR `other` says it fixes PR `number`: its title starts with a
    fix word, and a sentence naming #number also names a failure or fix.
    Strict on purpose: a missed fix-up is better than a false one."""
    title = other.get("title") or ""
    if not FIX_TITLE.search(title):
        return False
    if refers_to(title, number, repo):
        return True
    for sentence in re.split(r"(?<=[.!?])\s+|\n", other.get("body") or ""):
        if refers_to(sentence, number, repo) and TROUBLE.search(sentence):
            return True
    return False


def score_repo(raw, now):
    """Score every PR in one repo. raw: {repo, pulls, commits{n: [msg]},
    details{n: pull}, runs[...], main_commits[...]}. Returns PR records."""
    repo = raw["repo"]
    pulls = raw["pulls"]
    runs_by_sha = defaultdict(list)
    for r in raw.get("runs", []):
        if r.get("event") in ("pull_request", "pull_request_target", "push") and r.get("head_sha"):
            runs_by_sha[r["head_sha"]].append(r)
    main = raw.get("main_commits", [])
    out = []
    for pr in pulls:
        user = pr.get("user") or {}
        # Skip bot PRs (Dependabot), but not Copilot's agent, which is a Bot user too.
        if user.get("type") == "Bot" and user.get("login") != "Copilot":
            continue
        n = pr["number"]
        commits = raw["commits"].get(n, [])
        msgs = [c["commit"]["message"] for c in commits]
        shas = [c["sha"] for c in commits]
        detail = raw["details"].get(n, pr)
        agent, model = agent_of(pr, msgs)
        login, verified = identity_of(pr)
        if verified and agent == "human":
            agent = "unmarked-agent"
        created, merged_at = ts(pr["created_at"]), ts(pr.get("merged_at"))
        state = "merged" if merged_at else ("closed" if pr.get("state") == "closed" else "open")
        head = (pr.get("head") or {}).get("sha") or (shas[-1] if shas else "")
        # Only runs triggered for this PR's commits; pushes to main are not the PR's.
        pr_runs = [r for s in shas for r in runs_by_sha.get(s, []) if r.get("event") != "push"]
        red = sum(1 for r in pr_runs if r.get("conclusion") in FAILED)
        ci = ci_state([r for r in pr_runs if r.get("head_sha") == head])

        # Commits pushed after the PR opened: review or CI made the agent rework it.
        rework = sum(1 for c in commits
                     if ts((c["commit"].get("committer") or {}).get("date")) and
                     ts(c["commit"]["committer"]["date"]) > created + dt.timedelta(minutes=2))
        red_minutes = sum(run_minutes(r) for r in pr_runs if r.get("conclusion") in FAILED)
        greens = sorted(ts(r["updated_at"]) for r in pr_runs
                        if r.get("conclusion") == "success" and r.get("head_sha") == head and r.get("updated_at"))
        minutes_to_green = round((greens[-1] - created).total_seconds() / 60, 1) \
            if greens and ci == "success" else None
        files = raw.get("files", {}).get(n)
        lines = None if detail.get("additions") is None else \
            detail["additions"] + (detail.get("deletions") or 0)

        reverted_by = ""
        merge_sha = pr.get("merge_commit_sha") or ""
        # `Revert "<title>"` from the revert button, or `Revert "<title> (#n)"`
        # from git revert of the squash commit; a longer title is another PR.
        revert_title = re.compile(rf'revert "{re.escape(pr["title"])}(?: \(#\d+\))?"', re.I)
        if merged_at:
            for c in main:
                msg = c["commit"]["message"]
                first = msg.split("\n", 1)[0]
                if c["sha"] == merge_sha:
                    continue
                if (len(merge_sha) >= 7 and re.search(rf"reverts commit {merge_sha[:7]}", msg, re.I)) \
                        or revert_title.match(first):
                    reverted_by = c["sha"][:12]
                    break
        fixups = []
        if merged_at:
            for other in pulls:
                if other["number"] == n or not other.get("merged_at"):
                    continue
                o_created = ts(other["created_at"])
                if not (merged_at <= o_created <= merged_at + dt.timedelta(days=FIXUP_DAYS)):
                    continue
                if fixes(other, n, repo):
                    fixups.append(other["number"])
        agent_minutes, agent_tokens = reported_usage(pr.get("body"))
        settled = bool(merged_at) and (now - merged_at).days >= SETTLE_DAYS
        held_up = None
        if merged_at:
            # No CI at all is not a failure: those repos had none yet.
            held_up = ci in ("success", "none") and not reverted_by and not fixups
        out.append({
            "repo": repo, "number": n, "title": (pr.get("title") or "")[:200],
            "url": pr.get("html_url", ""), "agent": agent, "model": model,
            "author_login": login, "agent_verified": verified,
            "task": task_of(pr, msgs), "state": state,
            "created_at": pr["created_at"], "merged_at": pr.get("merged_at"),
            "hours_to_merge": hours(created, merged_at) if merged_at else None,
            "commits": len(commits),
            "additions": detail.get("additions"), "deletions": detail.get("deletions"),
            "changed_files": detail.get("changed_files"),
            "ci": ci, "ci_red_runs": red,
            "ci_minutes": round(sum(run_minutes(r) for r in pr_runs), 1),
            "reverted_by": reverted_by, "fixups": sorted(fixups),
            "held_up": held_up, "settled": settled,
            "agent_minutes": agent_minutes, "agent_tokens": agent_tokens,
            "rework_commits": rework, "ci_minutes_red": round(red_minutes, 1),
            "minutes_to_green": minutes_to_green,
            "kind": change_kind(files) if files is not None else "unknown",
            "size": size_bucket(lines),
            # A failing playtest fails its CI job, so `ci` and `held_up`
            # already count it; this keeps what it found.
            "playtest": raw.get("playtests", {}).get(n),
        })
    return out


def change_kind(files):
    """docs, ci, tests or code, from the paths a PR changed. code if mixed."""
    if not files:
        return "unknown"
    def kind(f):
        low = f.lower()
        if low.startswith(".github/"):
            return "ci"
        if low.endswith((".md", ".txt", ".rst")) or low.startswith("docs/"):
            return "docs"
        if "/tests/" in "/" + low or low.startswith("tests/") or "/test_" in "/" + low:
            return "tests"
        return "code"
    kinds = {kind(f) for f in files}
    return kinds.pop() if len(kinds) == 1 else "code" if "code" in kinds else sorted(kinds)[0]


def size_bucket(lines):
    if lines is None:
        return "unknown"
    return "S" if lines < 50 else "M" if lines < 300 else "L" if lines < 1000 else "XL"


def wilson(k, n, z=1.96):
    """95% Wilson score interval for k successes in n. Honest at small n,
    where k/n alone looks far more certain than it is."""
    if not n:
        return None
    p = k / n
    d = 1 + z * z / n
    c = (p + z * z / (2 * n)) / d
    h = z * math.sqrt(p * (1 - p) / n + z * z / (4 * n * n)) / d
    return [round(max(0.0, c - h), 3), round(min(1.0, c + h), 3)]


def _rate(num, den):
    return round(num / den, 3) if den else None


def _median(xs):
    xs = [x for x in xs if x is not None]
    return round(statistics.median(xs), 2) if xs else None


def aggregate(prs, keys=("agent", "model")):
    """One row per agent and model. Rates are over merged PRs; small groups say
    so through their counts, never through hiding."""
    groups = defaultdict(list)
    for p in prs:
        groups[tuple(p[k] for k in keys)].append(p)
    rows = []
    for k in sorted(groups):
        g = groups[k]
        merged = [p for p in g if p["state"] == "merged"]
        settled = [p for p in merged if p["settled"]]
        held = sum(bool(p["held_up"]) for p in merged)
        rows.append({
            **dict(zip(keys, k)),
            "held_up_ci": wilson(held, len(merged)),
            "rework_rate": _rate(sum(p.get("rework_commits", 0) > 0 for p in merged), len(merged)),
            "ci_minutes_red": round(sum(p.get("ci_minutes_red", 0) for p in g), 1),
            "median_minutes_to_green": _median([p.get("minutes_to_green") for p in merged]),
            "prs": len(g), "merged": len(merged),
            "closed_unmerged": sum(p["state"] == "closed" for p in g),
            "open": sum(p["state"] == "open" for p in g),
            "held_up": sum(bool(p["held_up"]) for p in merged),
            "held_up_rate": _rate(sum(bool(p["held_up"]) for p in merged), len(merged)),
            "settled": len(settled),
            "held_up_rate_settled": _rate(sum(bool(p["held_up"]) for p in settled), len(settled)),
            "reverted": sum(bool(p["reverted_by"]) for p in merged),
            "fixed_up": sum(bool(p["fixups"]) for p in merged),
            "merged_not_green": sum(p["ci"] in ("failure", "pending") for p in merged),
            "merged_without_ci": sum(p["ci"] == "none" for p in merged),
            "green_first_try_rate": _rate(sum(p["ci_red_runs"] == 0 for p in merged), len(merged)),
            "median_hours_to_merge": _median([p["hours_to_merge"] for p in merged]),
            "median_lines_changed": _median([(p["additions"] or 0) + (p["deletions"] or 0)
                                             for p in merged if p["additions"] is not None]),
            "ci_minutes": round(sum(p["ci_minutes"] for p in g), 1),
            "ci_minutes_per_merged": _rate(sum(p["ci_minutes"] for p in g), len(merged)),
            "reported_usage": sum(p.get("agent_minutes") is not None for p in g),
            "median_agent_minutes": _median([p.get("agent_minutes") for p in g]),
            "median_agent_tokens": _median([p.get("agent_tokens") for p in g]),
            "reviewed": sum(bool(p.get("reviewed")) for p in merged),
            "with_defects": sum(bool(p.get("defects")) for p in merged),
            "defect_rate": _rate(sum(bool(p.get("defects")) for p in merged),
                                 sum(bool(p.get("reviewed")) for p in merged)),
            "playtest_prs": sum(p.get("playtest") is not None for p in g),
            "playtest_failed_merged": sum((p.get("playtest") or {}).get("result") == "fail"
                                          for p in merged),
        })
    return rows


def weekly(prs):
    """Merged and held-up counts per ISO week and agent, oldest first."""
    weeks = defaultdict(lambda: [0, 0])
    for p in prs:
        if p["state"] != "merged":
            continue
        d = ts(p["merged_at"]).date()
        monday = (d - dt.timedelta(days=d.weekday())).isoformat()
        w = weeks[(monday, p["agent"], p["model"])]
        w[0] += 1
        w[1] += bool(p["held_up"])
    return [{"week": k[0], "agent": k[1], "model": k[2], "merged": v[0], "held_up": v[1]}
            for k, v in sorted(weeks.items())]


def compare(groups, min_merged=5):
    """Every pair of agent/model groups with enough merged PRs: is one's held-up
    rate clearly higher? Only when the 95% intervals don't overlap."""
    out = []
    gs = [g for g in groups if g["merged"] >= min_merged and g["agent"] != "human"]
    for i, a in enumerate(gs):
        for b in gs[i + 1:]:
            (alo, ahi), (blo, bhi) = a["held_up_ci"], b["held_up_ci"]
            if alo > bhi:
                verdict = "first higher"
            elif blo > ahi:
                verdict = "second higher"
            else:
                verdict = "no clear difference"
            out.append({"first": f"{a['agent']} {a['model']}".strip(),
                        "second": f"{b['agent']} {b['model']}".strip(),
                        "first_rate": a["held_up_rate"], "second_rate": b["held_up_rate"],
                        "verdict": verdict})
    return out


GATE_LINES = 300  # DevelopmentHandbook tools/review_gate.py LARGE_LINES


def review_gate(prs, passes, now):
    """How long large PRs wait for the independent reviewer. passes:
    reviews.review_waits(). Lines here count every file; the gate skips lock
    files and data, so this slightly over-counts which PRs are large."""
    waited, waiting = [], []
    for p in prs:
        lines = (p.get("additions") or 0) + (p.get("deletions") or 0)
        if lines < GATE_LINES:
            continue
        created = ts(p["created_at"])
        at = passes.get((p["repo"].lower(), p["number"]))
        p["review_wait_hours"] = round((ts(at) - created).total_seconds() / 3600, 1) if at else None
        if at:
            waited.append(p["review_wait_hours"])
        elif p["state"] == "open":
            waiting.append({"repo": p["repo"], "number": p["number"],
                            "hours": round((now - created).total_seconds() / 3600, 1)})
    return {"passed": len(waited), "median_wait_hours": _median(waited),
            "max_wait_hours": max(waited) if waited else None,
            "waiting_now": sorted(waiting, key=lambda w: -w["hours"])}


def join_reviews(prs, reviewed):
    """Mark each PR an independent review looked at. reviewed: reviews.per_pr().
    A confirmed defect means the PR did not hold up, whatever CI said."""
    for p in prs:
        rec = reviewed.get((p["repo"].lower(), p["number"]))
        p["reviewed"] = rec is not None
        p["defects"] = rec["defects"] if rec else 0
        p["defect_kinds"] = rec["kinds"] if rec else []
        if p["defects"] and p["held_up"]:
            p["held_up"] = False
    return prs


def build(org, raws, days, now, reviewed=None):
    prs = [p for raw in raws for p in score_repo(raw, now)]
    join_reviews(prs, reviewed or {})
    prs.sort(key=lambda p: p["created_at"], reverse=True)
    return {
        "schema": SCHEMA,
        "generated_at": now.strftime("%Y-%m-%dT%H:%M:%SZ"),
        "org": org, "window_days": days,
        "repos": sorted(r["repo"] for r in raws),
        "skipped_repos": [],
        "settle_days": SETTLE_DAYS,
        "playtest_lookup_errors": sum(r.get("playtest_errors", 0) for r in raws),
        "groups": aggregate(prs),
        "by_repo": aggregate(prs, ("repo", "agent")),
        "by_kind": aggregate(prs, ("kind",)),
        "by_size": aggregate(prs, ("size",)),
        "weekly": weekly(prs),
        "prs": prs,
        "not_measured": NOT_MEASURED,
    } | {"comparisons": compare(aggregate(prs))}


def _grid(rows, markdown=False):
    if markdown:
        head, *body = rows
        return "\n".join(["| " + " | ".join(map(str, head)) + " |",
                          "|" + "---|" * len(head)] +
                         ["| " + " | ".join(map(str, r)) + " |" for r in body])
    widths = [max(len(str(r[i])) for r in rows) for i in range(len(rows[0]))]
    return "\n".join("  ".join(str(c).ljust(w) for c, w in zip(r, widths)) for r in rows)


def table(board, markdown=False):
    pct = lambda v: "-" if v is None else f"{v:.0%}"
    ci = lambda g: "-" if not g.get("held_up_ci") else \
        f"{g['held_up_ci'][0]:.0%}-{g['held_up_ci'][1]:.0%}"
    dash = lambda v, unit="": "-" if v is None else f"{v}{unit}"
    rows = [("agent", "model", "prs", "merged", "held up", "95% range", "settled", "reverted",
             "fixed up", "defects", "reworked", "green 1st try", "to green", "CI min/merged",
             "red CI min")]
    for g in board["groups"]:
        rows.append((g["agent"], g["model"] or "-", g["prs"], g["merged"],
                     f"{g['held_up']} ({pct(g['held_up_rate'])})", ci(g),
                     f"{pct(g['held_up_rate_settled'])} of {g['settled']}",
                     g["reverted"], g["fixed_up"],
                     f"{g.get('with_defects', 0)} of {g.get('reviewed', 0)} reviewed",
                     pct(g.get("rework_rate")),
                     pct(g["green_first_try_rate"]),
                     dash(g.get("median_minutes_to_green"), " min"),
                     dash(g["ci_minutes_per_merged"]), g.get("ci_minutes_red", 0)))
    out = [_grid(rows, markdown)]
    for title, key in (("By kind of change", "by_kind"), ("By size (lines changed)", "by_size")):
        if board.get(key):
            r = [(key[3:], "merged", "held up", "95% range", "green 1st try")]
            for g in board[key]:
                r.append((g[key[3:]], g["merged"], pct(g["held_up_rate"]), ci(g),
                          pct(g["green_first_try_rate"])))
            out += ["", title, _grid(r, markdown)]
    if board.get("comparisons"):
        out += ["", "Comparisons (held-up rate, 95% ranges must not overlap to call a winner)"]
        out += [f"- {c['first']} {pct(c['first_rate'])} vs {c['second']} {pct(c['second_rate'])}: "
                f"{c['verdict']}" for c in board["comparisons"]]
    out.append(f"\n{len(board['prs'])} PRs in {len(board['repos'])} repos, last "
               f"{board['window_days']} days. 'Settled' = merged {board['settle_days']}+ days ago. "
               "Small groups have wide ranges: read the range, not the rate.")
    played = [p for p in board["prs"] if p.get("playtest")]
    if played:
        res = defaultdict(int)
        for p in played:
            res[p["playtest"]["result"]] += 1
        out.append(f"Game playtest on {len(played)} PRs: " +
                     ", ".join(f"{res[k]} {k}" for k in ("pass", "warn", "fail") if res[k]) +
                     f"; {sum(g['playtest_failed_merged'] for g in board['groups'])} merged failing.")
    if board.get("playtest_lookup_errors"):
        out.append(f"Playtest lookups GitHub refused: {board['playtest_lookup_errors']} "
                     "(those PRs show no playtest).")
    rg = board.get("review_gate")
    if rg and (rg["passed"] or rg["waiting_now"]):
        out.append(f"Review gate: {rg['passed']} large PRs passed, median wait "
                   f"{rg['median_wait_hours']} h (max {rg['max_wait_hours']} h); "
                   f"{len(rg['waiting_now'])} waiting now"
                   + (f", oldest {rg['waiting_now'][0]['hours']} h" if rg["waiting_now"] else "") + ".")
    if board["skipped_repos"]:
        out.append("Skipped (not public): " + ", ".join(board["skipped_repos"]))
    return "\n".join(out)


# ---------- GitHub (collection) ----------

class GitHub:
    def __init__(self, token=None, api=API):
        self.token = token if token is not None else (
            os.environ.get("GITHUB_TOKEN") or os.environ.get("GH_TOKEN") or "")
        self.api = api
        self.calls = 0

    def get(self, path, **params):
        url = f"{self.api}/{path.lstrip('/')}"
        if params:
            url += "?" + urllib.parse.urlencode(params)
        req = urllib.request.Request(url, headers={
            "Accept": "application/vnd.github+json", "X-GitHub-Api-Version": "2022-11-28",
            "User-Agent": "agentevals-scoreboard",
            **({"Authorization": f"Bearer {self.token}"} if self.token else {})})
        self.calls += 1  # approximate under threads; only reported
        with urllib.request.urlopen(req, timeout=30) as r:
            return json.loads(r.read())

    def pages(self, path, key=None, stop=None, limit=20, **params):
        """All pages of a list endpoint, newest first. stop(item) ends early."""
        out = []
        for page in range(1, limit + 1):
            data = self.get(path, per_page=100, page=page, **params)
            items = data[key] if key else data
            for it in items:
                if stop and stop(it):
                    return out
                out.append(it)
            if len(items) < 100:
                break
        return out


# What `--cache` keeps of a PR that was closed this long ago. By then its CI has
# ended; anything later on the PR itself changes its `updated_at`.
CACHE_SCHEMA = "roma.agent-scoreboard-cache/1"
CACHE_AFTER = dt.timedelta(days=1)
CACHED = {"commits", "files", "detail", "playtest", "stamp"}  # what `pr_parts` gives, and `stamp`


def load_cache(path):
    """{"owner/repo#n": parts} from an earlier run. A missing or broken file, or
    a PR that lacks a part, only costs time: it is read from GitHub again."""
    try:
        with open(path) as f:
            c = json.load(f)
        return {k: v for k, v in c["prs"].items() if set(v) == CACHED} if c["schema"] == CACHE_SCHEMA else {}
    except (OSError, ValueError, KeyError, TypeError, AttributeError):
        return {}


def save_cache(path, entries):
    with open(path + ".new", "w") as f:
        json.dump({"schema": CACHE_SCHEMA, "prs": entries}, f)
    os.replace(path + ".new", path)


def pr_parts(gh, full, pr):
    """What the scoreboard reads of one PR beyond the list of PRs."""
    n = pr["number"]
    commits = gh.pages(f"repos/{full}/pulls/{n}/commits", limit=3)
    files = gh.pages(f"repos/{full}/pulls/{n}/files", limit=3)
    # Not the sum of its files: in a very large diff GitHub gives some files no lines.
    detail = gh.get(f"repos/{full}/pulls/{n}")
    return {
        "commits": [{"sha": c["sha"], "commit": {
            "message": c["commit"]["message"],
            "committer": {"date": (c["commit"].get("committer") or {}).get("date")}}} for c in commits],
        "files": [f["filename"] for f in files],
        "detail": {k: detail.get(k) for k in ("additions", "deletions", "changed_files")},
        "playtest": playtest_at(gh, full, (pr.get("head") or {}).get("sha")),
    }


def collect(gh, org, repos, since, now, cache=None, saved=lambda: None):
    """Fetch what score_repo needs for each public repo. Private repos are
    skipped, never read: this runs in a public repo's CI. `cache` (load_cache)
    spares the calls for PRs closed long ago, and gets the new ones; `saved` is
    called after each repo, so a run that is stopped leaves the next one less."""
    raws, skipped, cache, seen = [], [], {} if cache is None else cache, set()
    since_s = since.strftime("%Y-%m-%dT%H:%M:%SZ")
    for name in repos:
        meta = gh.get(f"repos/{org}/{name}")
        if meta.get("private") or meta.get("visibility", "public") != "public":
            skipped.append(name)
            continue
        full = meta["full_name"]
        old = lambda p: ts(p["created_at"]) < since
        pulls = gh.pages(f"repos/{full}/pulls", stop=old, state="all", sort="created",
                         direction="desc")

        def parts(p):
            key, stamp = f"{full}#{p['number']}", [p.get("updated_at"), (p.get("head") or {}).get("sha")]
            seen.add(key)
            if key in cache and cache[key]["stamp"] == stamp:
                return cache[key]
            got = pr_parts(gh, full, p) | {"stamp": stamp}
            if p.get("closed_at") and now - ts(p["closed_at"]) >= CACHE_AFTER \
                    and got["playtest"] != "error":
                cache[key] = got
            return got

        # Several calls per PR; run them side by side so a 100-PR repo takes seconds.
        with ThreadPoolExecutor(max_workers=8) as pool:
            runs = pool.submit(gh.pages, f"repos/{full}/actions/runs", key="workflow_runs",
                               created=f">={since.date().isoformat()}")
            main = pool.submit(gh.pages, f"repos/{full}/commits",
                               sha=meta.get("default_branch", "main"), since=since_s)
            got = dict(zip([p["number"] for p in pulls], pool.map(parts, pulls)))
        saved()
        raws.append({"repo": full, "pulls": pulls, "runs": runs.result(), "main_commits": main.result(),
                     "commits": {n: g["commits"] for n, g in got.items()},
                     "details": {n: g["detail"] for n, g in got.items()},
                     "files": {n: g["files"] for n, g in got.items()},
                     "playtests": {n: g["playtest"] for n, g in got.items()
                                   if g["playtest"] and g["playtest"] != "error"},
                     "playtest_errors": sum(g["playtest"] == "error" for g in got.values())})
    for key in set(cache) - seen:  # too old for the window by now, or in a repo not asked for
        del cache[key]
    saved()
    return raws, skipped


def playtest_at(gh, full, sha):
    """The playtest summary from the latest `playtest` job on commit `sha`.
    One call per PR, plus one when that job left annotations. A lookup GitHub
    refuses returns "error" rather than stopping the whole scoreboard."""
    if not sha:
        return None
    try:
        return _playtest_at(gh, full, sha)
    except (urllib.error.URLError, TimeoutError, ValueError):
        return "error"


def _playtest_at(gh, full, sha):
    found = gh.get(f"repos/{full}/commits/{sha}/check-runs", check_name=PLAYTEST_JOB)
    runs = [r for r in found.get("check_runs", [])
            if (r.get("output") or {}).get("annotations_count")]
    if not runs:
        return None
    latest = max(runs, key=lambda r: r.get("id", 0))
    return playtest_of(gh.get(f"repos/{full}/check-runs/{latest['id']}/annotations"))


def org_repos(gh, org):
    return sorted(r["name"] for r in gh.pages(f"orgs/{org}/repos", type="public")
                  if not r.get("archived"))


# ---------- upload to the Dashboard ----------

def oidc_token(audience):
    """A GitHub Actions OIDC token for the Dashboard. Needs `id-token: write`."""
    url, req_token = (os.environ.get("ACTIONS_ID_TOKEN_REQUEST_URL"),
                      os.environ.get("ACTIONS_ID_TOKEN_REQUEST_TOKEN"))
    if not url or not req_token:
        raise SystemExit("Upload runs only in GitHub Actions with `permissions: id-token: write`.")
    sep = "&" if "?" in url else "?"
    req = urllib.request.Request(f"{url}{sep}audience={urllib.parse.quote(audience)}",
                                 headers={"Authorization": f"Bearer {req_token}"})
    with urllib.request.urlopen(req, timeout=30) as r:
        return json.loads(r.read())["value"]


def upload(board, server):
    origin = server.rstrip("/")
    token = oidc_token(origin)
    data = json.dumps(board).encode()
    req = urllib.request.Request(f"{origin}/v1/agent-scores", data=data, method="POST",
                                 headers={"Authorization": f"Bearer {token}",
                                          "Content-Type": "application/json"})
    with urllib.request.urlopen(req, timeout=60) as r:
        return r.status


def cmd_prs(a):
    gh = GitHub()
    now = dt.datetime.now(dt.timezone.utc).replace(microsecond=0)
    since = now - dt.timedelta(days=a.days)
    repos = a.repos.split(",") if a.repos else org_repos(gh, a.org)
    cache = load_cache(a.cache) if a.cache else {}
    raws, skipped = collect(gh, a.org, repos, since, now, cache,
                            lambda: save_cache(a.cache, cache) if a.cache else None)
    findings, batches, errs = reviews.load()
    if errs:
        raise SystemExit("Review ledger is invalid:\n" + "\n".join(errs))
    board = build(a.org, raws, a.days, now, reviews.per_pr(findings, batches))
    approvals, aerrs = reviews.load_approvals()
    if aerrs:
        raise SystemExit("Review approvals are invalid:\n" + "\n".join(aerrs))
    board["review_gate"] = review_gate(board["prs"], reviews.review_waits(approvals), now)
    board["review_gate"]["source"] = "ledger-files"
    board["skipped_repos"] = skipped
    print(table(board, markdown=a.markdown))
    print(f"({gh.calls} GitHub API calls)")
    if a.out:
        with open(a.out, "w") as f:
            json.dump(board, f, indent=1)
            f.write("\n")
        print(f"Wrote {a.out}")
    if a.upload:
        print(f"Uploaded to the Dashboard: HTTP {upload(board, a.upload)}")
