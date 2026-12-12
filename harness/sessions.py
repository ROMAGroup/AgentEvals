"""Session analyzer: where an agent session's time and tokens went.

    python3 -m harness sessions <transcript.jsonl>... [--json] [--top 10]

Reads Claude Code transcripts (the JSONL files under ~/.claude/projects/, or
an export of remote session events) and reports time per phase and tool,
tokens, failed and retried commands, re-reads, sleeps and the slowest steps,
then names likely causes. Prints numbers and tool names only: never message
text, file contents or command output. Transcripts hold private work, so
they are never committed and nothing is sent anywhere. docs/sessions.md.
"""
import datetime as dt
import json
import re
from collections import Counter, defaultdict
from pathlib import Path

IDLE_GAP_S = 300          # a gap this long is waiting for a person, not work
PHASES = ("explore", "edit", "verify", "build", "vcs", "wait", "talk", "other")
VERIFY = re.compile(r"\b(cargo (test|clippy|fmt|xtask)|npm (test|run (check|test|lint))|vitest|pytest|"
                    r"unittest|harness (check|selftest)|tsc|check\.py|repo_standard|eslint|ruff)\b")
BUILD = re.compile(r"\b(cargo (build|run|install)|npm (ci|install|run build)|vite build|make\b|go build)")
VCS = re.compile(r"^\s*(git|gh)\b")
EXPLORE_CMD = re.compile(r"^\s*(cat|sed -n|head|tail|less|ls|find|grep|rg|wc|tree|file|stat)\b")
SLEEP = re.compile(r"\bsleep\s+(\d+(?:\.\d+)?)")


def _ts(s):
    if not s:
        return None
    try:
        return dt.datetime.fromisoformat(str(s).replace("Z", "+00:00"))
    except ValueError:
        return None


def turn_result(obj):
    """A remote session's per-turn `result` event, as plain numbers, or None."""
    r = obj.get("result")
    if not isinstance(r, dict):
        return None
    r = r.get("internal_anthropic_catchall", r)
    if not r.get("duration_ms") or not r.get("num_turns"):
        return None
    u = r.get("usage") or {}
    return {"duration_s": r["duration_ms"] / 1000, "api_s": (r.get("duration_api_ms") or 0) / 1000,
            "model_calls": r["num_turns"], "cost_usd": r.get("total_cost_usd"),
            "input": (u.get("input_tokens") or 0) + (u.get("cache_creation_input_tokens") or 0)
            + (u.get("cache_read_input_tokens") or 0),
            "cached": u.get("cache_read_input_tokens") or 0, "output": u.get("output_tokens") or 0,
            "thinking": (u.get("output_tokens_details") or {}).get("thinking_tokens") or 0}


def turn_summary(turns):
    """What per-turn results say: model share of time, context per call, cost."""
    if not turns:
        return None
    t = {k: sum(x[k] for x in turns) for k in ("duration_s", "api_s", "model_calls", "input",
                                                 "cached", "output", "thinking")}
    t["turns"] = len(turns)
    t["model_share"] = round(t["api_s"] / t["duration_s"], 3) if t["duration_s"] else None
    t["context_per_call"] = t["input"] // max(1, t["model_calls"])
    # Cumulative within a session's events: the latest of each session, summed.
    last = {}
    for x in turns:
        if x["cost_usd"] is not None:
            last[x.get("source")] = max(last.get(x.get("source"), 0), x["cost_usd"])
    t["cost_usd_list"] = round(sum(last.values()), 2) if last else None
    return t


def normalize(obj):
    """One transcript line as (kind, timestamp, message) or None. Accepts Claude
    Code's local JSONL and remote session events ({"assistant": {...}})."""
    for k in ("assistant", "user"):
        if isinstance(obj.get(k), dict):
            inner = obj[k].get("internal_anthropic_catchall", obj[k])
            msg = inner.get("message") or {}
            return k, _ts(inner.get("timestamp") or obj.get("created_at")), msg
    if obj.get("type") in ("assistant", "user") and isinstance(obj.get("message"), dict):
        if obj.get("isSidechain"):
            return None   # subagent turns are counted by their own tool call
        return obj["type"], _ts(obj.get("timestamp")), obj["message"]
    return None


def load_turns(path):
    out = []
    with open(path, encoding="utf-8", errors="replace") as f:
        for line in f:
            try:
                r = turn_result(json.loads(line))
            except (json.JSONDecodeError, AttributeError):
                continue
            if r:
                r["source"] = str(path)
                out.append(r)
    return out


def load(path):
    out = []
    with open(path, encoding="utf-8", errors="replace") as f:
        for line in f:
            line = line.strip()
            if not line:
                continue
            try:
                n = normalize(json.loads(line))
            except json.JSONDecodeError:
                continue
            if n and n[1]:
                out.append(n)
    out.sort(key=lambda e: e[1])
    return out


def phase(name, inp):
    name_l = name.lower()
    if name in ("Read", "Grep", "Glob", "LS", "NotebookRead", "WebFetch", "WebSearch", "ToolSearch"):
        return "explore"
    if name in ("Edit", "Write", "MultiEdit", "NotebookEdit"):
        return "edit"
    if "hearthbot" in name_l or name_l.endswith(("post_message", "send_message")):
        return "talk"
    if name in ("Bash", "bash"):
        cmd = (inp or {}).get("command", "")
        if SLEEP.search(cmd) and len(cmd) < 200 and not VERIFY.search(cmd):
            return "wait"
        if VERIFY.search(cmd):
            return "verify"
        if BUILD.search(cmd):
            return "build"
        if VCS.search(cmd):
            return "vcs"
        if EXPLORE_CMD.search(cmd):
            return "explore"
        return "other"
    if name == "Agent" or name == "Task":
        return "other"
    return "other"


def command_key(cmd):
    """A command without its volatile parts, to spot the same command rerun."""
    cmd = re.sub(r"\s+", " ", cmd.strip())
    return cmd[:300]


# Programs whose second word is a subcommand (`git push`) or, for sleep, a
# duration. Any other second word is an argument: a path, URL or secret.
SUBCOMMANDS = {"git", "gh", "cargo", "npm", "npx", "pnpm", "yarn", "go", "docker", "kubectl",
               "pip", "pip3", "uv", "rustup", "make", "python", "python3", "sleep"}


def command_label(cmd):
    """A safe short label: the first program and subcommand, no arguments."""
    words = [w for w in re.split(r"[\s;&|]+", cmd.strip()) if w and "=" not in w]
    if not words:
        return "?"
    prog = words[0].rsplit("/", 1)[-1]
    if prog in SUBCOMMANDS and len(words) > 1 and re.fullmatch(r"-?[\w.-]+", words[1]) \
            and "/" not in words[1]:
        return f"{prog} {words[1]}"[:40]
    return prog[:40] or "?"


def analyze(events):
    """Numbers for one session."""
    s = {"events": len(events), "tool_calls": 0, "errors": 0, "retries": 0, "rereads": 0,
         "sleep_s": 0.0, "phase_s": dict.fromkeys(PHASES, 0.0), "phase_calls": Counter(),
         "tool_s": defaultdict(float), "tool_calls_by": Counter(),
         "tokens": Counter(), "slowest": [], "models": Counter()}
    if not events:
        return s
    start, end = events[0][1], events[-1][1]
    s["wall_s"] = (end - start).total_seconds()
    busy = []               # (start, end) of long builds, checks and sleeps: work, not idle
    pending = {}            # tool_use id -> (name, input, time, phase)
    usage_by_msg = {}
    last_failed = set()     # command keys that failed most recently
    reads = Counter()
    edited_since = set()
    for kind, t, msg in events:
        content = msg.get("content")
        if kind == "assistant":
            if msg.get("id") and msg.get("usage"):
                usage_by_msg[msg["id"]] = msg["usage"]
            if msg.get("model"):
                s["models"][msg["model"]] += 1
        if not isinstance(content, list):
            continue
        for c in content:
            if not isinstance(c, dict):
                continue
            if c.get("type") == "tool_use":
                name, inp = c.get("name", "?"), c.get("input") or {}
                ph = phase(name, inp)
                pending[c.get("id")] = (name, inp, t, ph)
                s["tool_calls"] += 1
                s["tool_calls_by"][name] += 1
                s["phase_calls"][ph] += 1
                if name == "Read" and inp.get("file_path"):
                    fp = inp["file_path"]
                    if reads[fp] and fp not in edited_since:
                        s["rereads"] += 1
                    reads[fp] += 1
                    edited_since.discard(fp)
                if name in ("Edit", "Write", "MultiEdit") and inp.get("file_path"):
                    edited_since.add(inp["file_path"])
                if name in ("Bash", "bash"):
                    cmd = inp.get("command", "")
                    s["sleep_s"] += sum(float(x) for x in SLEEP.findall(cmd))
                    if command_key(cmd) in last_failed:
                        s["retries"] += 1
            elif c.get("type") == "tool_result":
                p = pending.pop(c.get("tool_use_id"), None)
                if not p:
                    continue
                name, inp, t0, ph = p
                dur = max(0.0, (t - t0).total_seconds())
                if dur >= IDLE_GAP_S and ph not in ("verify", "build", "wait"):
                    dur = 0.0   # a permission prompt or a person, not the tool
                elif dur >= IDLE_GAP_S:
                    busy.append((t0, t))
                s["phase_s"][ph] += dur
                s["tool_s"][name] += dur
                text = c.get("content")
                text = text if isinstance(text, str) else json.dumps(text)[:2000]
                failed = bool(c.get("is_error")) or bool(re.search(r"Exit code [1-9]", text or ""))
                if failed:
                    s["errors"] += 1
                if name in ("Bash", "bash"):
                    key = command_key(inp.get("command", ""))
                    (last_failed.add if failed else last_failed.discard)(key)
                label = command_label(inp.get("command", "")) if name in ("Bash", "bash") else ""
                s["slowest"].append((round(dur, 1), name, label, ph, failed))
    for u in usage_by_msg.values():
        for k in ("input_tokens", "cache_creation_input_tokens", "cache_read_input_tokens",
                  "output_tokens"):
            s["tokens"][k] += u.get(k) or 0
    s["assistant_messages"] = len(usage_by_msg)
    # A long gap is a person, unless a counted build, check or sleep spans it.
    s["idle_s"] = sum((b[1] - a[1]).total_seconds() for a, b in zip(events, events[1:])
                      if (b[1] - a[1]).total_seconds() >= IDLE_GAP_S
                      and not any(s0 <= a[1] and b[1] <= e0 for s0, e0 in busy))
    s["active_s"] = s["wall_s"] - s["idle_s"]
    s["slowest"].sort(reverse=True)
    accounted = sum(s["phase_s"].values())
    s["model_s"] = max(0.0, s["active_s"] - accounted)
    return s


def causes(s):
    """Likely reasons a session was slow, strongest first, from its numbers."""
    out = []
    active = s.get("active_s") or 0
    if not active:
        return out
    share = lambda x: x / active
    if share(s["phase_s"]["wait"]) > 0.1 or s["sleep_s"] > 300:
        out.append(f"Polling: {s['sleep_s'] / 60:.0f} min in sleep. Wait for an event (PR "
                   "subscription, notification) instead of sleeping.")
    if share(s["phase_s"]["build"]) > 0.15:
        out.append(f"Builds: {share(s['phase_s']['build']):.0%} of active time. Prebuild "
                   "dependencies in the environment's setup script or cache them.")
    if share(s["phase_s"]["verify"]) > 0.25:
        out.append(f"Checks: {share(s['phase_s']['verify']):.0%} of active time. Run the one "
                   "test or changed part while working; the full suite once before the PR.")
    if s["retries"] >= 3:
        out.append(f"Retries: {s['retries']} commands rerun after failing unchanged. Read the "
                   "error and change something first; fix unclear commands in AGENTS.md.")
    if s["tool_calls"] and s["errors"] / s["tool_calls"] > 0.15:
        out.append(f"Errors: {s['errors']} of {s['tool_calls']} tool calls failed. Look at the "
                   "failing commands for a wrong or missing instruction.")
    if s["rereads"] >= 5:
        out.append(f"Re-reads: {s['rereads']} files read again without a change. Read a file "
                   "once and keep notes, or read only the part needed.")
    if s.get("assistant_messages") and s["tokens"]["cache_read_input_tokens"] / s["assistant_messages"] > 150_000:
        out.append(f"Context: {s['tokens']['cache_read_input_tokens'] // s['assistant_messages']:,} "
                   "tokens re-read on every model call. Keep tool output short, send exploration "
                   "to a subagent, and batch commands into fewer calls.")
    if share(s["model_s"]) > 0.6:
        out.append(f"Thinking and writing: {share(s['model_s']):.0%} of active time went to the "
                   "model, not tools. Big contexts and long outputs cost here; split the task.")
    if s["phase_calls"]["explore"] > 2 * max(1, s["phase_calls"]["edit"]) + 20:
        out.append(f"Exploring: {s['phase_calls']['explore']} reads and searches for "
                   f"{s['phase_calls']['edit']} edits. AGENTS.md may not say where things are.")
    return out


def merge(stats):
    total = analyze([])
    for k in ("events", "tool_calls", "errors", "retries", "rereads", "sleep_s",
              "assistant_messages", "wall_s", "idle_s", "active_s", "model_s"):
        total[k] = sum(s.get(k, 0) for s in stats)
    for s in stats:
        for ph, v in s["phase_s"].items():
            total["phase_s"][ph] += v
        total["phase_calls"].update(s["phase_calls"])
        total["tool_calls_by"].update(s["tool_calls_by"])
        total["tokens"].update(s["tokens"])
        total["models"].update(s["models"])
        for name, v in s["tool_s"].items():
            total["tool_s"][name] += v
        total["slowest"] += s["slowest"]
    total["slowest"].sort(reverse=True)
    return total


def minutes(x):
    return f"{x / 60:.1f} min"


def report(s, n_sessions, top=10):
    lines = [f"{n_sessions} session(s): wall {minutes(s.get('wall_s', 0))}, active "
             f"{minutes(s.get('active_s', 0))} (gaps over {IDLE_GAP_S // 60} min count as waiting "
             "for a person)"]
    tok = s["tokens"]
    lines.append(f"tokens: {tok['input_tokens'] + tok['cache_creation_input_tokens'] + tok['cache_read_input_tokens']:,} in "
                 f"({tok['cache_read_input_tokens']:,} cached), {tok['output_tokens']:,} out, "
                 f"{s.get('assistant_messages', 0)} model calls")
    lines.append(f"tools: {s['tool_calls']} calls, {s['errors']} failed, {s['retries']} retried "
                 f"unchanged, {s['rereads']} re-reads, {minutes(s['sleep_s'])} sleeping")
    active = s.get("active_s") or 1
    lines.append("time by phase:")
    rows = sorted(((v, ph) for ph, v in s["phase_s"].items()), reverse=True)
    rows.append((s.get("model_s", 0), "model (thinking, writing)"))
    for v, ph in sorted(rows, reverse=True):
        if v:
            lines.append(f"  {ph:28} {minutes(v):>10}  {v / active:5.0%}  "
                         f"{s['phase_calls'].get(ph, '')}")
    lines.append(f"slowest {top} steps:")
    for dur, name, label, ph, failed in s["slowest"][:top]:
        lines.append(f"  {dur:7.1f} s  {name} {label}  [{ph}]{'  FAILED' if failed else ''}")
    cs = causes(s)
    lines.append("likely causes:" if cs else "likely causes: nothing stands out")
    lines += [f"  - {c}" for c in cs]
    return "\n".join(lines)


def to_json(s, n):
    return {"sessions": n, **{k: s.get(k) for k in (
        "wall_s", "active_s", "idle_s", "model_s", "tool_calls", "errors", "retries",
        "rereads", "sleep_s", "assistant_messages")},
        "phase_s": s["phase_s"], "phase_calls": dict(s["phase_calls"]),
        "tool_calls_by": dict(s["tool_calls_by"]), "tool_s": dict(s["tool_s"]),
        "tokens": dict(s["tokens"]), "models": dict(s["models"]),
        "slowest": s["slowest"][:20], "causes": causes(s)}


def cmd_sessions(a):
    paths = []
    for p in a.paths:
        q = Path(p).expanduser()
        paths += sorted(q.rglob("*.jsonl")) if q.is_dir() else [q]
    stats = [analyze(load(p)) for p in paths]
    stats = [s for s in stats if s["events"]]
    turns = turn_summary([t for p in paths for t in load_turns(p)])
    if turns and not a.json:
        print(f"{turns['turns']} turn result(s): {minutes(turns['duration_s'])}, model "
              f"{turns['model_share']:.0%} of it, {turns['model_calls']} model calls, "
              f"{turns['context_per_call']:,} tokens of context per call, "
              f"{turns['output']:,} out ({turns['thinking']:,} thinking)"
              + (f", ${turns['cost_usd_list']} at list price" if turns["cost_usd_list"] else ""))
    if not stats:
        if turns:
            if a.json:
                print(json.dumps({"turns": turns}, indent=1))
            return 0
        print("No transcript events found.")
        return 1
    total = merge(stats) if len(stats) > 1 else stats[0]
    if a.json:
        print(json.dumps(to_json(total, len(stats)) | {"turns": turns}, indent=1, default=str))
    else:
        print(report(total, len(stats), a.top))
    return 0
