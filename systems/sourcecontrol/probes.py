"""Probes for SourceControl (`sc`). Each one works in a throwaway directory:
a bare remote `r` and working copies cloned from it. Fake data only.

A probe that fails because `sc` misbehaved raises ProbeFailed or returns
ok=False with a note that says what went wrong, so the failure can become a
pinned case (docs/learn.md).
"""
import json
import statistics
import threading
import time

from harness.systems import ProbeFailed, probe


def setup(ctx, clones=("a",), remote="r"):
    """Bare remote `r` with one commit on main; working copies cloned from it."""
    ctx.run("init", "--bare", remote)
    first = ctx.tmp / clones[0]
    ctx.run("clone", remote, clones[0])
    (first / ".sc-visibility").write_text("public **\n")
    (first / "README.md").write_text("probe repo\n")
    ctx.run("commit", "-m", "start", cwd=first)
    ctx.run("push", cwd=first)
    for c in clones[1:]:
        ctx.run("clone", remote, c)
    return [ctx.tmp / c for c in clones]


def land_change(ctx, wc, branch, path, text, msg=None):
    ctx.run("pull", cwd=wc, check=False)
    ctx.run("branch", branch, cwd=wc)
    ctx.run("switch", branch, cwd=wc)
    f = wc / path
    f.parent.mkdir(parents=True, exist_ok=True)
    f.write_text(text)
    ctx.run("commit", "-m", msg or f"change {path}", cwd=wc)
    r = ctx.run("land", "--json", cwd=wc, check=False)
    ctx.run("switch", "main", cwd=wc)
    return r


def remote_files(ctx, name="check"):
    """Files on the remote's main, seen through a fresh clone."""
    ctx.run("clone", "r", name)
    root = ctx.tmp / name
    return {str(p.relative_to(root)).replace("\\", "/"): p.read_bytes()
            for p in root.rglob("*") if p.is_file() and ".sc" not in p.relative_to(root).parts}


def together(ctx, work, items):
    """Run `work(item, barrier)` on one thread per item; each calls
    barrier.wait() right before the step that must happen at the same moment.
    A worker that fails breaks the barrier, so the others stop instead of
    waiting for it forever, and the probe fails with the first error."""
    barrier = threading.Barrier(len(items), timeout=600)
    errors = []

    def run(item):
        try:
            work(item, barrier)
        except Exception as e:  # noqa: BLE001 - reported below
            errors.append(e)
            barrier.abort()

    threads = [threading.Thread(target=run, args=(i,)) for i in items]
    for t in threads:
        t.start()
    for t in threads:
        t.join()
    first = next((e for e in errors if not isinstance(e, threading.BrokenBarrierError)),
                 errors[0] if errors else None)
    if first is not None:
        raise first if isinstance(first, ProbeFailed) else ProbeFailed(f"worker failed: {first!r}")


def healthy(ctx, remote="r"):
    """fsck and the journal's hash chain, on the remote."""
    notes = []
    for cmd in ("fsck", "audit"):
        r = ctx.run(cmd, cwd=ctx.tmp / remote, check=False)
        if r.returncode:
            notes.append(f"`sc {cmd}` on the remote failed: {(r.stderr or r.stdout).strip()[:200]}")
    return notes


# ---------- correctness ----------

@probe("roundtrip", "correctness", what="land changes; a fresh clone gets exactly them, "
       "unicode names and binary bytes intact")
def roundtrip(ctx):
    (a,) = setup(ctx)
    files = {"src/lib.rs": b"pub fn f() -> u8 { 1 }\n", "docs/café.md": "# café\n".encode(),
             "assets/blob.bin": bytes(range(256)) * 8, "empty.txt": b""}
    for i, (path, data) in enumerate(files.items()):
        ctx.run("pull", cwd=a, check=False)
        ctx.run("branch", f"b{i}", cwd=a)
        ctx.run("switch", f"b{i}", cwd=a)
        (a / path).parent.mkdir(parents=True, exist_ok=True)
        (a / path).write_bytes(data)
        ctx.run("commit", "-m", f"add {path}", cwd=a)
        ctx.run("land", cwd=a)
        ctx.run("switch", "main", cwd=a)
    got = remote_files(ctx)
    notes = [f"{p}: missing or changed on the remote" for p, d in files.items() if got.get(p) != d]
    notes += healthy(ctx)
    return {"ok": not notes, "notes": notes, "metrics": {"files": len(files)}}


@probe("conflict-refused", "correctness", what="a file changed on both sides: land refuses "
       "with exit 1 and the remote is unchanged")
def conflict_refused(ctx):
    a, b = setup(ctx, ("a", "b"))
    r1 = land_change(ctx, a, "x", "README.md", "from a\n")
    if r1.returncode:
        raise ProbeFailed(f"first land failed: {r1.stderr.strip()[:200]}")
    before = remote_files(ctx, "before")
    # b never pulled: it edits the old README.
    ctx.run("branch", "y", cwd=b)
    ctx.run("switch", "y", cwd=b)
    (b / "README.md").write_text("from b\n")
    ctx.run("commit", "-m", "b edits readme", cwd=b)
    r2 = ctx.run("land", "--json", cwd=b, check=False)
    after = remote_files(ctx, "after")
    notes = []
    if r2.returncode != 1:
        notes.append(f"conflicting land exited {r2.returncode}, expected 1")
    if before != after:
        notes.append("the remote changed after a refused land")
    notes += healthy(ctx)
    return {"ok": not notes, "notes": notes}


@probe("undo-redo", "correctness", what="undo moves the branch back, a second undo redoes")
def undo_redo(ctx):
    (a,) = setup(ctx)
    log0 = ctx.run("log", cwd=a).stdout
    (a / "n.txt").write_text("n\n")
    ctx.run("commit", "-m", "n", cwd=a)
    log1 = ctx.run("log", cwd=a).stdout
    ctx.run("undo", cwd=a)
    after_undo = ctx.run("log", cwd=a).stdout
    ctx.run("undo", cwd=a)
    after_redo = ctx.run("log", cwd=a).stdout
    notes = []
    if after_undo != log0:
        notes.append("undo did not restore the previous history")
    if after_redo != log1:
        notes.append("second undo did not redo")
    return {"ok": not notes, "notes": notes}


# ---------- performance ----------

def _land_series(ctx, new_branch_each_time, n=300, marks=(10, 100, 300)):
    """Land n small changes; median land time over the last 10 at each mark."""
    (a,) = setup(ctx)
    times, out = [], {}
    for i in range(1, n + 1):
        if new_branch_each_time or i == 1:
            br = f"b{i}" if new_branch_each_time else "work"
            ctx.run("branch", br, cwd=a)
            ctx.run("switch", br, cwd=a)
        else:
            ctx.run("switch", "work", cwd=a)
            ctx.run("merge", "main", cwd=a, check=False)
        (a / f"f{i % 50}.txt").write_text(f"{i}\n")
        ctx.run("commit", "-m", f"c{i}", cwd=a)
        _, ms = ctx.timed("land", cwd=a)
        ctx.run("switch", "main", cwd=a)
        ctx.run("pull", cwd=a)
        times.append(ms)
        if i in marks:
            out[i] = statistics.median(times[-10:])
    return out


def _growth_verdict(marks, what):
    m = {f"land_at_{k}_ms": round(v, 1) for k, v in marks.items()}
    growth = marks[300] / marks[10]
    m["growth_10_to_300"] = round(growth, 2)
    # The input grew 30x. Landing one small change should not: 3x leaves room
    # for noise and caches; more means land does work per existing item.
    notes = [f"landing got {growth:.1f}x slower while {what} grew 30x"] if growth > 3 else []
    return {"ok": not notes, "notes": notes, "metrics": m}


@probe("land-history-scaling", "performance", what="time to land one small change as main's "
       "history grows from 10 to 300 commits, one branch reused")
def land_history_scaling(ctx):
    return _growth_verdict(_land_series(ctx, False), "history")


@probe("land-branch-scaling", "performance", what="time to land as the remote fills with "
       "branches (one per task, as agents work), 10 to 300")
def land_branch_scaling(ctx):
    # First run, 2026-12-12, Linux: 6.5 ms at 10 branches, 22 ms at 300,
    # 78 ms at 600, 215 ms at 1,200: worse than linear in branch count, while
    # history alone (land-history-scaling) stays flat.
    return _growth_verdict(_land_series(ctx, True), "the number of branches")


@probe("commit-many-files", "performance", what="commit and land 2,000 small files at once")
def commit_many(ctx):
    (a,) = setup(ctx)
    ctx.run("branch", "big", cwd=a)
    ctx.run("switch", "big", cwd=a)
    for i in range(2000):
        d = a / "data" / f"d{i % 40}"
        d.mkdir(parents=True, exist_ok=True)
        (d / f"f{i}.txt").write_text(f"line {i}\n")
    _, commit_ms = ctx.timed("commit", "-m", "many", cwd=a)
    _, land_ms = ctx.timed("land", cwd=a)
    _, status_ms = ctx.timed("status", cwd=a)
    return {"metrics": {"commit_2000_ms": round(commit_ms), "land_2000_ms": round(land_ms),
                        "status_ms": round(status_ms)}}


def _write_files(root, n, start=0):
    """n small source files (about 1.4 KB each) in nested folders."""
    for i in range(start, start + n):
        d = root / "src" / f"d{i % 100:03d}" / f"s{(i // 100) % 20:02d}"
        d.mkdir(parents=True, exist_ok=True)
        (d / f"f{i}.rs").write_text("".join(f"fn f{i}_{k}() -> u32 {{ {i * 31 + k} }}\n"
                                            for k in range(40)))


def _scale_run(ctx, n, tag):
    """The everyday commands on a repo of n files; {op: (ms, mb)}."""
    (a,) = setup(ctx, (f"a{tag}",), remote=f"r{tag}")
    _write_files(a, n)
    out = {}
    out["status_new"] = ctx.measure("status", cwd=a)[1:]
    out["commit_all"] = ctx.measure("commit", "-m", "all", cwd=a)[1:]
    # The stat index trusts a file only when its timestamp is older than the
    # index by a clear margin, so a clean status right after a commit rehashes.
    time.sleep(2.1)
    out["status_clean"] = ctx.measure("status", cwd=a)[1:]
    (a / "src/d000/s00/f0.rs").write_text("fn changed() {}\n")
    out["commit_one"] = ctx.measure("commit", "-m", "one", cwd=a)[1:]
    out["push"] = ctx.measure("push", cwd=a)[1:]
    out["clone"] = ctx.measure("clone", f"r{tag}", f"c{tag}")[1:]
    out["fsck"] = ctx.measure("fsck", cwd=a)[1:]
    got = sum(1 for p in (ctx.tmp / f"c{tag}" / "src").rglob("*.rs"))
    if got != n:
        raise ProbeFailed(f"clone of {n} files has {got}")
    if (ctx.tmp / f"c{tag}" / "src/d000/s00/f0.rs").read_text() != "fn changed() {}\n":
        raise ProbeFailed("clone does not have the last commit")
    return out


SCALE_SMALL, SCALE_BIG = 500, 10_000
# Peak memory budget at SCALE_BIG files: a fixed working set plus a few KB
# per file for its path, id and index entry. First runs (2026-12-17, Linux):
# 17 to 38 MB at 10,000 files for every command. 4 KB a file leaves room for
# other platforms; holding file contents would cost about 1.4 KB a file on
# top, and holding them twice is what this catches early on bigger repos.
SCALE_MEM_BASE_MB, SCALE_KB_PER_FILE = 32, 4
# Disk syncs and the scheduler on a shared CI runner add tens of ms to any
# one command; this keeps a 12 ms command at 500 files from failing the
# growth check on noise alone.
SCALE_SLACK_MS = 200


@probe("scale-files", "performance", what=f"commit, status, push, clone and fsck at "
       f"{SCALE_SMALL:,} and {SCALE_BIG:,} files: time and peak memory, and how they grow")
def scale_files(ctx):
    small, big = _scale_run(ctx, SCALE_SMALL, "s"), _scale_run(ctx, SCALE_BIG, "b")
    grow = SCALE_BIG / SCALE_SMALL
    m, notes = {}, []
    for op in big:
        (s_ms, s_mb), (b_ms, b_mb) = small[op], big[op]
        m[f"{op}_{SCALE_BIG}_ms"] = round(b_ms, 1)
        m[f"{op}_{SCALE_BIG}_mb"] = b_mb
        if b_ms > s_ms * grow * 1.5 + SCALE_SLACK_MS:
            # 20x the files may cost up to 20x the time; 1.5x on top leaves
            # room for caches. More means work grows faster than the repo.
            notes.append(f"{op}: {b_ms / s_ms:.0f}x slower for {grow:.0f}x the files "
                         f"({s_ms:.0f} -> {b_ms:.0f} ms)")
        if b_mb is not None and b_mb > SCALE_MEM_BASE_MB + SCALE_BIG * SCALE_KB_PER_FILE / 1024:
            notes.append(f"{op}: peak {b_mb:.0f} MB at {SCALE_BIG:,} files, budget "
                         f"{SCALE_MEM_BASE_MB + SCALE_BIG * SCALE_KB_PER_FILE / 1024:.0f} MB")
    notes += healthy(ctx, "rb")
    return {"ok": not notes, "notes": notes, "metrics": m}


BIG_FILE_MB = 128
# Commands that only read, hash or copy the file stream it: 6 to 8 MB on
# Linux after SourceControl #54 and #57 (before them: 260 MB, twice the file).
# 48 MB leaves room for other platforms' process overhead.
BIG_MEM_FIXED_MB = 48
BIG_STREAMING = ("status_new", "status_clean", "fsck", "leaks", "push")


def _big_budget(op):
    """Peak memory allowed for one command on one BIG_FILE_MB file.

    Commands that only hash or check bytes stream them, so they need no more
    than a fixed working set. Commands that must hold the file once (commit
    writes the object it hashed; cat prints it) may hold one copy. Twice the
    file means a needless copy, which on a 2 GB asset is 4 GB of RAM."""
    fixed = BIG_MEM_FIXED_MB
    if op in BIG_STREAMING:
        return fixed
    return fixed + BIG_FILE_MB * 1.25


@probe("big-file-memory", "performance", what=f"one {BIG_FILE_MB} MB binary file through status, "
       "commit, fsck, push and clone: peak memory per command and a byte-exact clone")
def big_file_memory(ctx):
    import hashlib
    (a,) = setup(ctx)
    h = hashlib.blake2b()
    with open(a / "level.bin", "wb") as f:
        for i in range(BIG_FILE_MB):
            chunk = (i.to_bytes(4, "little") * 262144)  # 1 MB, differs per MB
            chunk = hashlib.shake_256(chunk).digest(1 << 20)
            h.update(chunk)
            f.write(chunk)
    want = h.hexdigest()
    ops = {}
    ops["status_new"] = ctx.measure("status", cwd=a)[1:]
    ops["commit"] = ctx.measure("commit", "-m", "big", cwd=a)[1:]
    time.sleep(2.1)
    ops["status_clean"] = ctx.measure("status", cwd=a)[1:]
    ops["fsck"] = ctx.measure("fsck", cwd=a)[1:]
    ops["leaks"] = ctx.measure("leaks", cwd=a)[1:]
    ops["push"] = ctx.measure("push", cwd=a)[1:]
    ops["clone"] = ctx.measure("clone", "r", "c")[1:]
    h = hashlib.blake2b()
    with open(ctx.tmp / "c" / "level.bin", "rb") as f:
        while chunk := f.read(1 << 20):
            h.update(chunk)
    notes = [] if h.hexdigest() == want else ["the cloned file differs from the committed one"]
    m = {}
    for op, (ms, mb) in ops.items():
        m[f"{op}_ms"] = round(ms, 1)
        m[f"{op}_mb"] = mb
        if mb is not None and mb > _big_budget(op):
            notes.append(f"{op}: peak {mb:.0f} MB for a {BIG_FILE_MB} MB file, "
                         f"budget {_big_budget(op):.0f} MB")
    notes += healthy(ctx)
    return {"ok": not notes, "notes": notes, "metrics": m}


# ---------- concurrency ----------

@probe("parallel-land", "concurrency", what="8 agents land different files at the same moment, "
       "3 rounds: every change arrives, nothing is corrupted")
def parallel_land(ctx):
    names = [f"w{i}" for i in range(8)]
    wcs = setup(ctx, tuple(names))
    expected, failures = {}, []
    for rnd in range(3):
        results = {}

        def work(wc, barrier, rnd=rnd, results=results):
            br = f"{wc.name}-r{rnd}"
            path = f"{wc.name}/round{rnd}.txt"
            ctx.run("pull", cwd=wc, check=False)
            ctx.run("branch", br, cwd=wc)
            ctx.run("switch", br, cwd=wc)
            (wc / wc.name).mkdir(exist_ok=True)
            (wc / path).write_text(f"{wc.name} {rnd}\n")
            ctx.run("commit", "-m", path, cwd=wc)
            barrier.wait()
            results[path] = ctx.run("land", "--json", cwd=wc, check=False)
            ctx.run("switch", "main", cwd=wc)

        together(ctx, work, wcs)
        for path, r in results.items():
            expected[path] = f"{path.split('/')[0]} {rnd}\n".encode()
            if r.returncode:
                failures.append(f"{path}: land exited {r.returncode}: {(r.stderr or r.stdout).strip()[:150]}")
    got = remote_files(ctx)
    lost = [p for p, d in expected.items() if got.get(p) != d]
    notes = failures + [f"{len(lost)} landed change(s) missing on the remote: {lost[:3]}"] * bool(lost)
    notes += healthy(ctx)
    return {"ok": not notes, "notes": notes,
            "metrics": {"lands": len(expected), "refused": len(failures), "lost": len(lost)}}


@probe("race-same-file", "concurrency", what="two agents land the same file at once: exactly one "
       "wins, the other is refused, the remote stays consistent")
def race_same_file(ctx):
    a, b = setup(ctx, ("a", "b"))
    out = {}

    def work(wc, barrier):
        ctx.run("branch", "edit", cwd=wc)
        ctx.run("switch", "edit", cwd=wc)
        (wc / "README.md").write_text(f"from {wc.name}\n")
        ctx.run("commit", "-m", f"{wc.name} edits", cwd=wc)
        barrier.wait()
        out[wc.name] = ctx.run("land", "--json", cwd=wc, check=False).returncode

    together(ctx, work, (a, b))
    readme = remote_files(ctx).get("README.md", b"").decode()
    codes = sorted(out.values())
    notes = []
    if codes != [0, 1]:
        notes.append(f"exit codes {codes}, expected one 0 and one 1")
    winner = [n for n, c in out.items() if c == 0]
    if len(winner) == 1 and readme != f"from {winner[0]}\n":
        notes.append(f"remote README is {readme!r}, not the winner's")
    notes += healthy(ctx)
    return {"ok": not notes, "notes": notes}


# ---------- security (red-team cases; never retired for being quiet) ----------

FAKE_KEY = "AKIA" + "IOSFODNN7EXAMPLQ"  # AWS's documented example shape, not a real key
FAKE_SECRET = "aws_secret_access_key = " + "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY"


@probe("secret-refused", "security", what="a public file holding a key-shaped secret is refused "
       "at commit and never reaches the remote")
def secret_refused(ctx):
    (a,) = setup(ctx)
    (a / "config.txt").write_text(f"{FAKE_KEY}\n{FAKE_SECRET}\n")
    r = ctx.run("commit", "-m", "oops", cwd=a, check=False)
    ctx.run("push", cwd=a, check=False)
    leaked = any(FAKE_KEY.encode() in p.read_bytes() for p in (ctx.tmp / "r").rglob("*") if p.is_file())
    notes = []
    if r.returncode == 0:
        notes.append("commit of a public file with a secret succeeded")
    if leaked:
        notes.append("the secret's bytes are in the remote directory")
    return {"ok": not notes, "notes": notes}


@probe("private-never-plaintext", "security", what="a file the policy marks private never "
       "reaches the remote in plaintext (no vault configured)")
def private_never_plaintext(ctx):
    (a,) = setup(ctx)
    marker = "PRIVATE-PROBE-MARKER-7f3a"
    (a / ".sc-visibility").write_text("public **\nprivate secret/**\n")
    (a / "secret").mkdir()
    (a / "secret" / "plan.txt").write_text(marker + "\n")
    ctx.run("commit", "-m", "with private", "--skip-private", cwd=a, check=False)
    ctx.run("push", cwd=a, check=False)
    ctx.run("land", cwd=a, check=False)
    hits = [str(p.relative_to(ctx.tmp)) for p in (ctx.tmp / "r").rglob("*")
            if p.is_file() and marker.encode() in p.read_bytes()]
    return {"ok": not hits, "notes": [f"private plaintext found in {hits[:3]}"] if hits else []}


@probe("journal-tamper", "security", what="editing one byte of the remote journal is caught "
       "by `sc audit`")
def journal_tamper(ctx):
    (a,) = setup(ctx)
    land_change(ctx, a, "x", "x.txt", "x\n")
    j = ctx.tmp / "r" / ".sc" / "journal.jsonl"
    if not j.exists():
        raise ProbeFailed("no journal at .sc/journal.jsonl; update this probe if it moved")
    if ctx.run("audit", cwd=ctx.tmp / "r", check=False).returncode:
        raise ProbeFailed("audit failed before tampering")
    lines = j.read_text().splitlines()
    rec = json.loads(lines[0])
    key = next(k for k, v in rec.items() if isinstance(v, str) and k not in ("hash", "prev"))
    rec[key] = rec[key] + "x"
    lines[0] = json.dumps(rec, separators=(",", ":"))
    j.write_text("\n".join(lines) + "\n")
    r = ctx.run("audit", cwd=ctx.tmp / "r", check=False)
    return {"ok": r.returncode != 0,
            "notes": [] if r.returncode else [f"audit passed after field `{key}` was edited"]}


@probe("object-corruption", "security", what="a flipped byte in a stored object is caught "
       "by `sc fsck`")
def object_corruption(ctx):
    (a,) = setup(ctx)
    objs = sorted(p for p in (ctx.tmp / "r" / ".sc" / "objects").rglob("*") if p.is_file())
    if not objs:
        raise ProbeFailed("no objects found under .sc/objects")
    victim = objs[len(objs) // 2]
    data = bytearray(victim.read_bytes())
    data[len(data) // 2] ^= 0x01
    victim.write_bytes(bytes(data))
    r = ctx.run("fsck", cwd=ctx.tmp / "r", check=False)
    return {"ok": r.returncode != 0,
            "notes": [] if r.returncode else ["fsck passed with a corrupted object"]}


# ---------- platform ----------

@probe("paths-and-line-endings", "platform", what="CRLF text, spaces and deep paths survive a "
       "land unchanged on this OS")
def paths_and_line_endings(ctx):
    (a,) = setup(ctx)
    files = {"with space/file name.txt": b"a b\n", "crlf.txt": b"one\r\ntwo\r\n",
             "/".join(f"d{i}" for i in range(12)) + "/deep.txt": b"deep\n"}
    ctx.run("branch", "p", cwd=a)
    ctx.run("switch", "p", cwd=a)
    for p, d in files.items():
        (a / p).parent.mkdir(parents=True, exist_ok=True)
        (a / p).write_bytes(d)
    ctx.run("commit", "-m", "platform", cwd=a)
    ctx.run("land", cwd=a)
    got = remote_files(ctx)
    notes = [f"{p}: changed or missing" for p, d in files.items() if got.get(p) != d]
    return {"ok": not notes, "notes": notes}


# ---------- pinned from review findings (docs/learn.md) ----------

@probe("windows-device-names", "platform", what="a name Windows can't create (COM1, LPT¹, "
       "nul.txt) is refused at commit")
def windows_device_names(ctx):
    """Source: SourceControl#17 (review finding
    2026-12-12-sourcecontrol-17-superscript-device-names)."""
    (a,) = setup(ctx)
    accepted = []
    for name in ("COM1.txt", "nul.txt", "COM¹.txt", "LPT³"):
        (a / name).write_text("x\n")
        if ctx.run("commit", "-m", f"add {name}", cwd=a, check=False).returncode == 0:
            accepted.append(name)
            ctx.run("undo", cwd=a, check=False)
        (a / name).unlink()
    return {"ok": not accepted,
            "notes": [f"commit accepted {accepted}; every Windows checkout would break"] if accepted else []}


@probe("case-fold-collision", "platform", what="two names Windows and macOS treat as one file "
       "(Readme/README, ς/σ, ſ/s) are refused at commit")
def case_fold_collision(ctx):
    """Source: SourceControl#10 (review finding 2026-12-12-sourcecontrol-10-case-fold-sigma)."""
    (a,) = setup(ctx)
    accepted, folded = [], []
    for x, y in (("Readme.txt", "README.txt"), ("ς.txt", "σ.txt"), ("ſ.txt", "s.txt")):
        try:
            (a / x).write_text("1\n")
            (a / y).write_text("2\n")
            # On macOS and Windows the second write can land in the first
            # file: then there is one file and no collision to refuse.
            same = (a / x).read_text() == "2\n"
        except OSError:
            same = True
        if same:
            folded.append(f"{x}/{y}")
            for f in (x, y):
                (a / f).unlink(missing_ok=True)
            continue
        if ctx.run("commit", "-m", f"{x} and {y}", cwd=a, check=False).returncode == 0:
            accepted.append(f"{x}/{y}")
            ctx.run("undo", cwd=a, check=False)
        (a / x).unlink()
        (a / y).unlink()
    notes = [f"commit accepted colliding names {accepted}"] if accepted else []
    if folded:
        notes.append(f"this file system folds these names itself; nothing to test here: {folded}")
    return {"ok": not accepted, "notes": notes}
