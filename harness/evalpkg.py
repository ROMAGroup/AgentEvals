"""Eval packages: a folder with eval.toml, task.md, start/, reference/, tests/."""
import subprocess
import tomllib
from dataclasses import dataclass, field
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
EVALS = ROOT / "evals"
REQUIRED = ["id", "version", "language", "category", "subject"]


@dataclass
class Eval:
    id: str
    version: int
    language: str
    category: str
    subject: str
    dir: Path
    timeout_s: int = 1200
    editable: list = field(default_factory=lambda: ["src/*"])
    allow_patterns: list = field(default_factory=list)
    web: bool = False  # the task needs live web access (research evals)

    @property
    def prompt(self):
        return (self.dir / "task.md").read_text()


def load(eval_id):
    d = EVALS / eval_id
    meta_path = d / "eval.toml"
    if not meta_path.exists():
        raise SystemExit(f"No eval at {d}")
    meta = tomllib.loads(meta_path.read_text())
    missing = [k for k in REQUIRED if k not in meta]
    if missing:
        raise SystemExit(f"{meta_path}: missing {missing}")
    if meta["id"] != eval_id:
        raise SystemExit(f"{meta_path}: id {meta['id']!r} doesn't match folder {eval_id!r}")
    if meta["language"] not in ("rust", "research"):
        raise SystemExit(f"{meta_path}: no grader for language {meta['language']!r}")
    for sub in ("task.md", "start", "reference", "tests", *(["judge"] if meta["language"] == "rust" else [])):
        if not (d / sub).exists():
            raise SystemExit(f"{d}: missing {sub}")
    known = {k: v for k, v in meta.items() if k in Eval.__dataclass_fields__}
    return Eval(dir=d, **known)


def all_ids():
    return sorted(p.parent.relative_to(EVALS).as_posix() for p in EVALS.glob("*/*/eval.toml"))


# Paths whose change can alter every eval's result: the Python harness, its
# Rust port (crates/harness, which CI's selftest will run) and CI.
AFFECT_ALL = ("harness/", "crates/harness/", ".github/", "rust-toolchain.toml")


def changed_ids(base="origin/main"):
    """Evals touched since `base`, including uncommitted changes. Harness, CI
    workflow and Rust version changes affect every eval, so they return all
    (AFFECT_ALL)."""
    def git(*args):
        # -z: NUL-separated and unquoted, so names with spaces or non-ASCII
        # characters keep their path (git otherwise quotes them).
        r = subprocess.run(["git", *args, "-z"], cwd=ROOT, text=True, capture_output=True)
        return [f for f in r.stdout.split("\0") if f] if r.returncode == 0 else None
    committed = git("diff", "--name-only", f"{base}...HEAD")
    if committed is None:
        return all_ids()  # unknown base: be safe
    files = set(committed) | set(git("diff", "--name-only", "HEAD") or []) \
        | set(git("ls-files", "--others", "--exclude-standard") or [])
    if any(f.startswith(AFFECT_ALL) for f in files):
        return all_ids()
    ids = set()
    for f in files:
        parts = f.split("/")
        if parts[0] == "evals" and len(parts) > 3 and (EVALS / parts[1] / parts[2] / "eval.toml").exists():
            ids.add(f"{parts[1]}/{parts[2]}")
    return sorted(ids)
