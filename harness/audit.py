"""Agent-infrastructure auditor: is this repo set up so agents finish simple
tasks fast without losing accuracy?

    python3 -m harness audit <repo> [<repo> ...] [--org-root DIR] [--json]
    python3 -m harness audit <repo> --fix      # safe mechanical fixes
    python3 -m harness audit <dir> --init      # build a starting setup

What it measures and why: docs/audit.md. Everything here reads files only;
it never runs a repo's code. The scoreboard (`harness prs`) supplies the
outcome numbers (green first try, CI minutes) to compare before and after.
"""
import json
import re
from dataclasses import dataclass, field
from pathlib import Path

# Budgets. AGENTS.md's own limit is the handbook's (repo_standard.py checks it);
# these cover what nothing else measures.
CONTEXT_WARN = 40_000   # bytes an agent must read before any task (~10k tokens)
CONTEXT_FAIL = 80_000
DUP_MIN_CHARS = 70      # a line this long, word for word in two loaded files, is a copy
MANDATORY = re.compile(r"\b(read|before|first|always|every task|any task|doing anything|start here|org context|how to work|follow)\b", re.I)
# In a "which page for which task" table only unconditional rows count.
TABLE_MANDATORY = re.compile(r"\b(doing anything|always|every task|any task)\b", re.I)
IMPORT = re.compile(r"^@(?:\./)?AGENTS\.md\s*$", re.M)
LINK = re.compile(r"\[[^\]]*\]\(([^)\s]+)\)|(https://github\.com/[\w.-]+/[\w.-]+/blob/[\w.-]+/[^\s)>`]+)")
GH_BLOB = re.compile(r"https://github\.com/([\w.-]+)/([\w.-]+)/blob/[\w.-]+/([^#?\s]+)")
PLACEHOLDER = re.compile(r"^\s*\|?\s*TODO\s*\|\s*TODO\s*\|?\s*$|<[A-Z][^>\n]{2,120}>|^\s*TODO\s*$", re.M)
# A workflow runs on PRs: a `pull_request:` key or list item, or inline `on: [push, pull_request]`.
ON_PR = re.compile(r"^\s*(?:-\s*)?[\"']?pull_request\b|^[\"']?on[\"']?\s*:.*\bpull_request\b", re.M)
HEAVY = re.compile(r"\b(cargo (build|test|clippy)|npm (test|run build)|pytest|xtask|make)\b")
WEIGHT = {"fail": 10, "warn": 3, "info": 0}


@dataclass
class Finding:
    id: str
    severity: str        # fail, warn, info
    message: str
    fix: str = ""
    fixable: bool = False


@dataclass
class Report:
    repo: str
    findings: list = field(default_factory=list)
    metrics: dict = field(default_factory=dict)

    def add(self, *a, **kw):
        self.findings.append(Finding(*a, **kw))

    @property
    def score(self):
        return max(0, 100 - sum(WEIGHT[f.severity] for f in self.findings))

    def to_json(self):
        return {"repo": self.repo, "score": self.score, "metrics": self.metrics,
                "findings": [f.__dict__ for f in self.findings]}


# ---------- context: what an agent must read before it can start ----------

def resolve(link, base, org_root):
    """A link as a local file, or None. GitHub blob links to sibling repos map
    to <org_root>/<repo>/<path> when that checkout exists."""
    link = link.split("#", 1)[0]
    if not link:
        return None
    m = GH_BLOB.match(link)
    if m:
        if not org_root:
            return None
        for cand in (org_root / m.group(2), org_root / m.group(2).lower()):
            p = cand / m.group(3)
            if p.exists():
                return p.resolve()
        for d in org_root.iterdir() if org_root.exists() else []:
            if d.name.lower() == m.group(2).lower() and (d / m.group(3)).exists():
                return (d / m.group(3)).resolve()
        return None
    if re.match(r"^[a-z]+:", link):
        return None
    p = (base.parent / link).resolve()
    return p if p.exists() else None


def links(text):
    """(line, target) for every Markdown or GitHub blob link."""
    out = []
    for line in text.splitlines():
        for m in LINK.finditer(line):
            # A bare URL ending a clause ("...AGENTS.md, including") keeps no punctuation.
            out.append((line, m.group(1) or m.group(2).rstrip(".,;:!?")))
    return out


def context_set(repo, org_root, depth=3):
    """Files an agent is told to read before any task: AGENTS.md, files the
    provider stubs import, and links on lines that say read/before/first/always,
    followed `depth` levels. Returns {path: bytes} in reading order."""
    start = repo / "AGENTS.md"
    if not start.exists():
        return {}
    seen = {}
    frontier = [start.resolve()]
    for stub in ("CLAUDE.md", "GEMINI.md"):
        s = repo / stub
        if s.exists():
            for imp in re.findall(r"^@(\S+)", s.read_text(errors="replace"), re.M):
                p = (repo / imp).resolve()
                if p.exists():
                    frontier.append(p)
    for level in range(depth + 1):
        nxt = []
        for f in frontier:
            if f in seen or f.suffix.lower() != ".md" or "humans" in f.parts:
                continue
            text = f.read_text(errors="replace")
            seen[f] = len(text.encode())
            if level == depth:
                continue
            for line, target in links(text):
                rule = TABLE_MANDATORY if line.lstrip().startswith("|") else MANDATORY
                if not rule.search(line):
                    continue
                p = resolve(target, f, org_root)
                if p and p.is_file():
                    nxt.append(p)
        frontier = nxt
    return seen


def check_context(rep, repo, org_root):
    ctx = context_set(repo, org_root)
    total = sum(ctx.values())
    rep.metrics["context_bytes"] = total
    rep.metrics["context_tokens_est"] = total // 4
    rep.metrics["context_files"] = len(ctx)
    top = sorted(ctx.items(), key=lambda kv: -kv[1])[:5]
    rep.metrics["context_largest"] = [[_rel(p, repo, org_root), n] for p, n in top]
    if not ctx:
        return ctx
    msg = (f"Agents must read {total:,} bytes (~{total // 4:,} tokens) in {len(ctx)} files "
           "before any task.")
    fix = ("Move detail to pages read only by tasks that need them; keep the always-read "
           "set to what every task uses.")
    if total > CONTEXT_FAIL:
        rep.add("context-load", "fail", msg, fix)
    elif total > CONTEXT_WARN:
        rep.add("context-load", "warn", msg, fix)
    return ctx


def _rel(p, repo, org_root):
    for base in (repo.resolve(), org_root.resolve() if org_root else None):
        if base and p.is_relative_to(base):
            return str(p.relative_to(base))
    return str(p)


def check_duplicates(rep, ctx, repo, org_root):
    """The same long line in two always-read files: read twice, drifts apart."""
    where = {}
    for p in ctx:
        for line in p.read_text(errors="replace").splitlines():
            s = " ".join(line.split())
            # "This file..." lines describe their own file, so a copy is not a copied rule.
            if len(s) >= DUP_MIN_CHARS and not s.startswith(("|---", "```", "http")) \
                    and not re.search(r"\bthis (file|repo)\b", s, re.I):
                where.setdefault(s, set()).add(p)
    dups = [(s, ps) for s, ps in where.items() if len(ps) > 1]
    rep.metrics["duplicated_lines"] = len(dups)
    for s, ps in dups[:5]:
        names = ", ".join(sorted(_rel(p, repo, org_root) for p in ps))
        rep.add("duplicate-rule", "warn", f"Same text in {names}: \"{s[:90]}...\"",
                "State it once and link to it (handbook speed.md).")


def check_placeholders(rep, ctx, repo, org_root):
    for p in ctx:
        text = p.read_text(errors="replace")
        body = re.sub(r"```.*?```", lambda m: "\n" * m.group(0).count("\n"), text, flags=re.S)
        body = re.sub(r"`[^`\n]*`", "", body)
        for m in PLACEHOLDER.finditer(body):
            line = body[:m.start()].count("\n") + 1
            rep.add("placeholder", "warn",
                    f"{_rel(p, repo, org_root)}:{line} has a placeholder: {m.group(0).strip()[:60]}",
                    "Fill it in, delete it, or mark it TODO(<owner>) if only one person can decide.")


def check_links(rep, repo):
    broken = []
    for f in sorted(repo.rglob("*.md")):
        if any(part in (".git", "node_modules", "target") for part in f.parts):
            continue
        text = re.sub(r"```.*?```", "", f.read_text(errors="replace"), flags=re.S)
        for _, target in links(text):
            t = target.split("#", 1)[0]
            if not t or re.match(r"^[a-z]+:", t) or t.startswith("/"):
                continue
            if not (f.parent / t).exists():
                broken.append(f"{f.relative_to(repo)} -> {t}")
    rep.metrics["broken_links"] = len(broken)
    for b in broken[:10]:
        rep.add("broken-link", "warn", f"Broken link: {b}", "Fix or remove the link.")


# ---------- do the docs match the repo? ----------

PATHLIKE = re.compile(r"^(?:\.{0,2}/)?[\w.-]+(?:/[\w.-]+)*/?$")
SKIP_RUN = {"echo", "if", "then", "fi", "else", "cd", "git", "curl", "export", "set", "grep",
            "test", "[", "for", "do", "done", "exit", "mkdir", "cat", "ls", "rm", "cp", "mv",
            "sudo", "apt-get", "true", "false", "sleep", "printf", "tee", "while", "case", "esac",
            "changed=$(git", "chmod", "unzip", "tar", "{", "}", "wait", "local", "read", "shift"}


def doc_paths(text):
    """Backticked things in AGENTS.md that name a file or folder in this repo.
    Skips routes (`/v1`), `owner/repo` names, and files of another project
    (a line naming someone else's file: "impeccable's `SKILL.md`")."""
    out = []
    lines = text.splitlines()
    for i, line in enumerate(lines):
        prev = lines[i - 1] if i else ""
        for m in re.finditer(r"`([^`\n]+)`", line):
            c = m.group(1).strip()
            if " " in c or not PATHLIKE.match(c) or c.startswith(("-", "http", "/")) or "<" in c:
                continue
            if re.match(r"^[A-Z][\w-]*/[A-Z][\w.-]*$", c):
                continue  # ROMAGroup/Driftlight
            if re.match(r"^[\w.-]+/v?\d+$", c):
                continue  # a format id with a version: `roma.playtest/1`
            # The sentence may start on the line above ("then its\n`ref/x.md`").
            before = (prev + " " + line[:m.start()]) if prev.strip() else line[:m.start()]
            if (re.search(r"\b(\w+'s|its)\s*$", before)
                    or re.search(r"\b\w+'s\b[^`]*`[^`]*`[^`]*$", before)
                    or re.search(r"\b(\w+'s|its)\s*`[^`]*`\s*(,|and|or)?\s*$", before)):
                continue
            if "/" in c or re.search(r"\.(md|rs|py|ts|tsx|mjs|toml|sh|sql)$", c):
                out.append(c)
    return out


def check_doc_accuracy(rep, repo, org_root):
    """Paths and commands AGENTS.md names must exist, or agents go looking."""
    p = repo / "AGENTS.md"
    if not p.exists():
        return
    text = p.read_text(errors="replace")
    missing = []
    for c in doc_paths(text):
        bare = c.rstrip("/")
        if (repo / bare).exists() or any(repo.glob(f"*/{bare}")) or any(repo.glob(f"**/{bare}")):
            continue
        # Names a sibling repo's file, such as `tools/repo_standard.py` in the handbook.
        if org_root and any((d / bare).exists() for d in org_root.iterdir() if d.is_dir()):
            continue
        missing.append(c)
    scripts = {}
    for pkg in [repo / "package.json", *repo.glob("*/package.json")]:
        try:
            scripts.update(json.loads(pkg.read_text()).get("scripts") or {})
        except (OSError, json.JSONDecodeError):
            pass
    for name in re.findall(r"\bnpm run ([\w:-]+)", text):
        if name not in scripts:
            missing.append(f"npm run {name}")
    if re.search(r"\bcargo xtask\b", text) and not (repo / "xtask").exists():
        missing.append("cargo xtask")
    for mod in re.findall(r"python3? -m ([\w.]+)", text):
        top = mod.split(".")[0]
        if top in ("unittest", "pytest", "pip", "venv", "http", "json"):
            continue
        if not ((repo / top).is_dir() or (repo / f"{top}.py").exists()):
            missing.append(f"python3 -m {mod}")
    rep.metrics["doc_missing"] = len(missing)
    for m in sorted(set(missing))[:10]:
        rep.add("doc-accuracy", "warn", f"AGENTS.md names `{m}`, which isn't in the repo.",
                "Fix the name or remove it; a wrong path sends every agent searching.")


def run_commands(text):
    """The commands a workflow's `run:` steps execute, one per && or line."""
    cmds = []
    for m in re.finditer(r"^(\s*)(?:- )?run:\s*(\|)?(.*)$", text, re.M):
        if m.group(2):
            indent = len(m.group(1))
            block = []
            for line in text[m.end():].splitlines()[1:]:
                if line.strip() and len(line) - len(line.lstrip()) <= indent:
                    break
                block.append(line.strip())
            body = "\n".join(block)
        else:
            body = m.group(3)
        for part in re.split(r"&&|\|\||;|\n", body):
            part = part.strip()
            if part and not part.startswith("#"):
                cmds.append(part)
    return cmds


def command_head(cmd):
    """The part that names what runs: `cargo clippy`, `npm test`,
    `python3 -m harness check`, `python3 tools/check.py`."""
    words = [w for w in cmd.split() if "=" not in w or w.startswith("-")]
    if not words or words[0] in SKIP_RUN or words[0].startswith(("$", "(", "\"")):
        return None
    if words[0] in ("python", "python3") and len(words) > 2 and words[1] == "-m":
        return " ".join(words[:4] if words[2] == "harness" else words[:3])
    if words[0] in ("cargo", "npm", "npx", "node", "python", "python3", "make", "go", "pnpm", "yarn"):
        if len(words) > 1 and words[1] in ("run",) and len(words) > 2:
            return " ".join(words[:3])
        return " ".join(words[:2]) if len(words) > 1 else words[0]
    if "/" in words[0] or words[0].endswith(".sh"):
        return words[0]
    return None


def check_ci_parity(rep, repo):
    """What PR CI runs, AGENTS.md should show, so agents run it before pushing
    and don't learn about failures from red CI."""
    wf_dir = repo / ".github" / "workflows"
    agents = repo / "AGENTS.md"
    if not wf_dir.exists() or not agents.exists():
        return
    doc = " ".join(agents.read_text(errors="replace").split())
    unseen = set()
    for w in wf_dir.glob("*.y*ml"):
        text = w.read_text()
        if not re.search(r"^\s*pull_request\b", text, re.M):
            continue
        for c in run_commands(text):
            h = command_head(c)
            if h and h not in doc and h.split("/")[-1] not in doc:
                unseen.add(h)
    rep.metrics["ci_commands_not_in_agents_md"] = len(unseen)
    for h in sorted(unseen)[:8]:
        rep.add("ci-parity", "warn", f"PR CI runs `{h}`, which AGENTS.md never mentions.",
                "Add it to the build-and-test commands, or say why agents needn't run it.")


def check_stale_repo_links(rep, repo, org_root):
    """Links to sibling repos that aren't there: deleted or renamed repos."""
    if not org_root:
        return
    names = {d.name.lower() for d in org_root.iterdir() if d.is_dir()}
    owners = set()
    for f in [repo / "AGENTS.md"]:
        if f.exists():
            owners |= {m.group(1).lower() for m in GH_BLOB.finditer(f.read_text(errors="replace"))}
    stale = set()
    for f in repo.rglob("*.md"):
        if any(part in (".git", "node_modules", "target") for part in f.parts):
            continue
        for m in re.finditer(r"https://github\.com/([\w.-]+)/([\w.-]+)", f.read_text(errors="replace")):
            # "...https://github.com/Org/Repo." or a clone URL ending ".git" names Repo.
            name = re.sub(r"\.git$", "", m.group(2).rstrip(".,;:!?"), flags=re.I)
            if m.group(1).lower() in owners and name.lower() not in names:
                stale.add((name, str(f.relative_to(repo))))
    for name, where in sorted(stale)[:8]:
        rep.add("stale-repo", "warn", f"{where} links to {name}, which isn't in the org checkout "
                "(deleted, renamed or private?).", "Update or remove the link.")


# ---------- agent files and the fast loop ----------

def check_agent_files(rep, repo):
    if not (repo / "AGENTS.md").exists():
        rep.add("agents-md", "fail", "No AGENTS.md: every agent starts by exploring.",
                "Run `python3 -m harness audit <repo> --init`.", fixable=True)
        return
    for stub in ("CLAUDE.md", "GEMINI.md"):
        p = repo / stub
        if not p.exists():
            rep.add("agent-stub", "warn", f"No {stub}: that provider won't read AGENTS.md.",
                    f"Create {stub} containing `@AGENTS.md`.", fixable=True)
        elif not IMPORT.search(p.read_text(errors="replace")):
            rep.add("agent-stub", "warn", f"{stub} doesn't import AGENTS.md, so rules can differ "
                    "by provider.", f"Make {stub} just `@AGENTS.md`.")
    text = (repo / "AGENTS.md").read_text(errors="replace")
    blocks = re.findall(r"```(?:sh|bash|shell|console)?\n(.*?)```", text, re.S)
    blocks += [c for c in re.findall(r"`([^`\n]+)`", text)
               if re.match(r"(python3?|cargo|npm|npx|node|make|go|pytest|bash|\./)\b", c)]
    rep.metrics["agents_md_bytes"] = len(text.encode())
    has_code = any(any(repo.glob(g)) for g in
                   ("Cargo.toml", "*/Cargo.toml", "package.json", "*/package.json", "pyproject.toml",
                    "*.py", "*/*.py", "go.mod", "Makefile"))
    if not blocks:
        rep.add("fast-loop", "warn" if has_code else "info",
                "AGENTS.md shows no commands to build or test.",
                "Add the exact check command, and a quick one for changed code.")
    elif HEAVY.search(" ".join(blocks)) and not re.search(
            r"changed|only|single|one test|selftest|--test |-p |fast|quick|filter", text, re.I):
        rep.add("fast-loop", "warn", "Only full-suite commands are documented; agents rerun "
                "everything after each edit.",
                "Document a seconds-long loop for one test or the changed part (handbook speed.md tier 1).")


def check_hooks(rep, repo):
    for name in (".claude/settings.json", ".claude/settings.local.json"):
        p = repo / name
        if not p.exists():
            continue
        try:
            data = json.loads(p.read_text())
        except json.JSONDecodeError:
            rep.add("hooks", "warn", f"{name} isn't valid JSON.")
            continue
        for event, entries in (data.get("hooks") or {}).items():
            cmds = [h.get("command", "") for e in entries for h in e.get("hooks", [])]
            heavy = [c for c in cmds if HEAVY.search(c)]
            if heavy and event in ("PostToolUse", "PreToolUse"):
                rep.add("hooks", "warn", f"{name}: a {event} hook runs `{heavy[0][:60]}` on every "
                        "tool call.", "Run heavy checks once before the PR, not per edit.")
        allow = (data.get("permissions") or {}).get("allow") or []
        if any(a in ("Bash", "Bash(*)", "*") for a in allow):
            rep.add("permissions", "warn", f"{name} allows every shell command.",
                    "Allow the repo's own commands by name instead.")


# ---------- CI ----------

def jobs(text):
    """(name, body, indent) of each job in a workflow, by indentation."""
    m = re.search(r"^jobs:\s*\n", text, re.M)
    if not m:
        return []
    rest = text[m.end():]
    found = list(re.finditer(r"^( +)([\w-]+):\s*$", rest, re.M))
    if not found:
        return []
    indent = min(len(f.group(1)) for f in found)
    tops = [f for f in found if len(f.group(1)) == indent]
    out = []
    for i, f in enumerate(tops):
        end = tops[i + 1].start() if i + 1 < len(tops) else len(rest)
        out.append((f.group(2), rest[f.start():end], indent))
    return out


def check_ci(rep, repo):
    wf_dir = repo / ".github" / "workflows"
    wfs = sorted(wf_dir.glob("*.y*ml")) if wf_dir.exists() else []
    if not wfs:
        rep.add("ci", "warn", "No CI: nothing catches a broken change before merge.",
                "Add a workflow that runs the documented check command on PRs.", fixable=True)
        return
    on_pr = [w for w in wfs if ON_PR.search(w.read_text())]
    rep.metrics["pr_workflows"] = len(on_pr)
    for w in on_pr:
        text = w.read_text()
        name = w.relative_to(repo)
        runner_jobs = [(n, b) for n, b, _ in jobs(text) if "runs-on:" in b]
        no_timeout = [n for n, b in runner_jobs if "timeout-minutes" not in b]
        if no_timeout:
            rep.add("ci-timeout", "warn", f"{name}: jobs {', '.join(no_timeout)} have no "
                    "timeout-minutes; a hung job holds the PR for 6 hours.",
                    "Add timeout-minutes (10 fits the 5-minute job budget with margin).",
                    fixable=True)
        if "concurrency:" not in text:
            rep.add("ci-concurrency", "warn", f"{name}: no concurrency group, so every push to a "
                    "PR runs to the end even after a newer push.",
                    "Cancel superseded PR runs with a concurrency group.", fixable=True)
        # Only a project that CI builds in place (top or one level down) gains from a cache.
        has = lambda f: (repo / f).exists() or any(repo.glob(f"*/{f}"))
        uses_rust = ("rust-toolchain" in text or "cargo " in text) and has("Cargo.toml")
        uses_node = ("setup-node" in text or "npm " in text) and has("package.json")
        if uses_rust and "rust-cache" not in text and "actions/cache" not in text:
            rep.add("ci-cache", "warn", f"{name}: Rust builds from scratch every run.",
                    "Add Swatinem/rust-cache.")
        if uses_node and "cache:" not in text and "actions/cache" not in text:
            rep.add("ci-cache", "warn", f"{name}: npm installs from scratch every run.",
                    "Set `cache: npm` on setup-node.")


# ---------- fixes ----------

def fix(repo, rep):
    """Apply the fixable findings that are mechanical and safe. Returns what changed."""
    done = []
    for stub in ("CLAUDE.md", "GEMINI.md"):
        p = repo / stub
        if (repo / "AGENTS.md").exists() and not p.exists():
            p.write_text("@AGENTS.md\n")
            done.append(f"created {stub}")
    wf_dir = repo / ".github" / "workflows"
    for w in sorted(wf_dir.glob("*.y*ml")) if wf_dir.exists() else []:
        text = w.read_text()
        if not ON_PR.search(text):
            continue
        new = text
        for name, body, indent in jobs(text):
            if "runs-on:" in body and "timeout-minutes" not in body:
                m = re.search(r"^( +)runs-on:.*$", body, re.M)
                fixed = body[:m.end()] + f"\n{m.group(1)}timeout-minutes: 10" + body[m.end():]
                new = new.replace(body, fixed, 1)
        if "concurrency:" not in new:
            m = re.search(r"^jobs:\s*$", new, re.M)
            new = (new[:m.start()] + "concurrency:\n  group: ${{ github.workflow }}-${{ github.ref }}\n"
                   "  cancel-in-progress: ${{ github.event_name == 'pull_request' }}\n" + new[m.start():])
        if new != text:
            w.write_text(new)
            done.append(f"{w.relative_to(repo)}: timeouts and concurrency")
    return done


STACKS = [
    ("Cargo.toml", "cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test",
     "cargo test <name>          # one test, seconds"),
    ("package.json", "npm ci && npm run check --if-present && npm test",
     "npx vitest run <file>      # one file"),
    ("pyproject.toml", "python3 -m pytest", "python3 -m pytest -k <name>   # one test"),
]


def init(repo):
    """A starting setup for a repo with none: AGENTS.md with detected commands,
    provider stubs, and a PR workflow with a timeout and concurrency. Never
    overwrites a file."""
    repo.mkdir(parents=True, exist_ok=True)
    full, quick = [], []
    for marker, f, q in STACKS:
        if (repo / marker).exists():
            full.append(f)
            quick.append(q)
    if not full:
        full, quick = ["<exact command that builds and tests everything>"], \
            ["<command that tests one thing in seconds>"]
    setup = ""
    if (repo / "Cargo.toml").exists():
        setup += "      - uses: Swatinem/rust-cache@v2\n"
    if (repo / "package.json").exists():
        setup += "      - uses: actions/setup-node@v6\n        with:\n          cache: npm\n"
    made = []
    files = {
        "AGENTS.md": f"""# {repo.resolve().name}

<One paragraph: what this repo does and who uses it.>

This file is the single source of truth for agent instructions here.
`CLAUDE.md` and `GEMINI.md` only import it.

## Build and test
```sh
{chr(10).join(full)}
```
While working, run only what you changed:
```sh
{chr(10).join(quick)}
```

## Layout
| Path | What goes there |
|------|-----------------|
| `<path>` | <purpose> |

## Rules that differ from the defaults
<Each with its reason. Delete this section if there are none.>
""",
        "CLAUDE.md": "@AGENTS.md\n",
        "GEMINI.md": "@AGENTS.md\n",
        ".github/workflows/check.yml": f"""name: check
on:
  pull_request:
  push:
    branches: [main]
permissions:
  contents: read
concurrency:
  group: ${{{{ github.workflow }}}}-${{{{ github.ref }}}}
  cancel-in-progress: ${{{{ github.event_name == 'pull_request' }}}}
jobs:
  check:
    runs-on: ubuntu-latest
    timeout-minutes: 10
    steps:
      - uses: actions/checkout@v7
{setup}      - run: {' && '.join(full)}
""",
    }
    for rel, content in files.items():
        p = repo / rel
        if p.exists():
            continue
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_text(content)
        made.append(rel)
    return made


# ---------- entry points ----------

def audit(repo, org_root=None, check_all_links=True):
    repo = Path(repo)
    rep = Report(repo.resolve().name)
    check_agent_files(rep, repo)
    ctx = check_context(rep, repo, org_root)
    check_duplicates(rep, ctx, repo, org_root)
    check_placeholders(rep, ctx, repo, org_root)
    if check_all_links:
        check_links(rep, repo)
    check_hooks(rep, repo)
    check_ci(rep, repo)
    check_doc_accuracy(rep, repo, org_root)
    check_ci_parity(rep, repo)
    check_stale_repo_links(rep, repo, org_root)
    return rep


def text_report(reports):
    out = []
    for r in reports:
        m = r.metrics
        out.append(f"== {r.repo}: {r.score}/100  context {m.get('context_bytes', 0):,} B "
                   f"(~{m.get('context_tokens_est', 0):,} tokens, {m.get('context_files', 0)} files)")
        for f in r.findings:
            out.append(f"  {f.severity:4}  {f.id}: {f.message}")
            if f.fix:
                out.append(f"        fix: {f.fix}{' (--fix does this)' if f.fixable else ''}")
        if m.get("context_largest"):
            out.append("  largest always-read files: " +
                       ", ".join(f"{p} {n:,} B" for p, n in m["context_largest"]))
    return "\n".join(out)


def cmd_audit(a):
    org = Path(a.org_root) if a.org_root else None
    if a.init:
        for r in a.repos:
            print(f"{r}: created {', '.join(init(Path(r))) or 'nothing (all files exist)'}")
    reports = []
    for r in a.repos:
        rep = audit(Path(r), org)
        if a.fix:
            for d in fix(Path(r), rep):
                print(f"{r}: {d}")
            rep = audit(Path(r), org)
        reports.append(rep)
    if a.json:
        print(json.dumps([r.to_json() for r in reports], indent=1))
    else:
        print(text_report(reports))
    return 1 if any(f.severity == "fail" for r in reports for f in r.findings) else 0
