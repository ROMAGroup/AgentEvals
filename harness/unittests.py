"""Runs the harness's unit tests side by side, three processes for two CPUs, and
not again on files they passed on before.

    python3 -m harness.unittests <tests folder> <top folder>

Both harnesses' `check` run them through this file. The tests spend their time
waiting for cargo and for processes they start; one after another they took 45 s
on four CPUs that were mostly idle.

- What a test prints on stdout is kept and printed in the order of the tests, as
  if they had run one after another. A class with setUpClass, or a module with
  setUpModule, stays together in one process.
- When all passed, that is noted in the checkout's .git under a hash of every
  file but reviews/ (which `check` looks at each time), the Python and Rust
  versions, the machine and the user. The same again means the same tests on the
  same files, so what they printed is printed again. CI starts with no notes.
  AGENTEVALS_FRESH=1 runs them anyway."""
import hashlib
import io
import os
import platform
import shutil
import subprocess
import sys
import tempfile
import time
import traceback
import unittest
from concurrent.futures import ProcessPoolExecutor, as_completed
from concurrent.futures.process import BrokenProcessPool
from multiprocessing import get_context
from pathlib import Path

GROUPS = []  # what the workers run, by number; they are forked with it


def flat(suite):
    for t in suite:
        if isinstance(t, unittest.TestSuite):
            yield from flat(t)
        else:
            yield t


def together(test):
    """What `test` has to share a process with."""
    cls = type(test)
    module = sys.modules.get(cls.__module__)
    if any(hasattr(module, f) for f in ("setUpModule", "tearDownModule")):
        return cls.__module__
    # unittest's own are empty.
    if any(getattr(cls, f).__func__ is not getattr(unittest.TestCase, f).__func__ for f in ("setUpClass", "tearDownClass")):
        return f"{cls.__module__}.{cls.__qualname__}"
    return None


def grouped(tests):
    groups, shared = [], {}
    for t in tests:
        key = together(t)
        if key is None:
            groups.append([t])
        elif key in shared:
            shared[key].append(t)
        else:
            groups.append(shared.setdefault(key, [t]))
    return groups


def run_group(n):
    """(what it printed, tests run, dots, [(kind, title, traceback)], skipped)"""
    sys.stdout.flush()
    real = os.dup(1)
    with tempfile.TemporaryFile() as out:
        os.dup2(out.fileno(), 1)
        try:
            dots = io.StringIO()
            result = unittest.TextTestResult(unittest.runner._WritelnDecorator(dots), True, 1)
            unittest.TestSuite(GROUPS[n]).run(result)
            sys.stdout.flush()
        finally:
            os.dup2(real, 1)
            os.close(real)
        out.seek(0)
        said = out.read()
    bad = [(kind, result.getDescription(t), why) for kind, found in (("ERROR", result.errors), ("FAIL", result.failures))
           for t, why in found]
    bad += [("UNEXPECTED SUCCESS", result.getDescription(t), "") for t in result.unexpectedSuccesses]
    return said, result.testsRun, dots.getvalue(), bad, len(result.skipped)


def note(top):
    """The file that says these tests passed on these files; None when git
    can't list the files."""
    def git(*args):
        r = subprocess.run(["git", *args], cwd=top, capture_output=True)
        return r.stdout if r.returncode == 0 else None
    folder, listed = git("rev-parse", "--path-format=absolute", "--git-path", "agentevals-tested"), \
        git("ls-files", "-z", "--cached", "--others", "--exclude-standard", "--full-name")
    root = git("rev-parse", "--show-toplevel")
    if folder is None or listed is None or root is None or Path(os.fsdecode(root.strip())).resolve() != Path(top).resolve():
        return None
    try:
        rust = subprocess.run(["rustc", "-vV"], cwd=top, capture_output=True).stdout
    except OSError:
        rust = b""
    user = os.geteuid() if hasattr(os, "geteuid") else ""
    whole = hashlib.sha256(repr((sys.version, sys.executable, rust, platform.uname(), user)).encode())
    for name in sorted(set(listed.split(b"\0")) - {b""}):
        if name.startswith(b"reviews/"):
            continue
        path = Path(top) / os.fsdecode(name)
        try:
            kind, what = (b"link", os.fsencode(os.readlink(path))) if path.is_symlink() else \
                (b"%o" % path.stat().st_mode, path.read_bytes())
        except OSError:  # deleted, or a folder of another repo
            kind, what = b"none", b""
        for part in (name, kind, what):
            whole.update(b"%d " % len(part) + part)
    return Path(os.fsdecode(folder.strip())) / whole.hexdigest()


def run(tests, top, jobs=None):
    """Whether every test under the folder `tests` passed, now or on the same
    files before."""
    before = None if os.environ.get("AGENTEVALS_FRESH") else note(top)
    if before and before.is_file():
        write(before.read_bytes())
        print("The unit tests passed on these files before (AGENTEVALS_FRESH=1 runs them again).", file=sys.stderr)
        return True
    passed, said = run_now(tests, top, jobs)
    if passed and before and said is not None and note(top) == before:
        shutil.rmtree(before.parent, ignore_errors=True)  # only the newest is any use
        before.parent.mkdir(parents=True, exist_ok=True)
        part = before.with_suffix(f".{os.getpid()}")
        part.write_bytes(said)
        part.replace(before)
    return passed


def write(said):
    sys.stdout.flush()
    if hasattr(sys.stdout, "buffer"):
        sys.stdout.buffer.write(said)
    else:
        sys.stdout.write(said.decode("utf-8", "replace"))
    sys.stdout.flush()


def run_now(tests, top, jobs=None):
    """(whether every test passed, what they printed on stdout; None when that
    wasn't kept)."""
    global GROUPS
    suite = unittest.defaultTestLoader.discover(str(tests), top_level_dir=str(top))
    # Some tests only wait, so more than one for each CPU.
    jobs = jobs or (os.cpu_count() or 1) * 3 // 2
    GROUPS = grouped(flat(suite))
    if jobs == 1 or len(GROUPS) < 2 or os.name != "posix":
        return unittest.TextTestRunner(verbosity=1).run(suite).wasSuccessful(), None
    started, err = time.perf_counter(), sys.stderr
    done, broken = {}, []
    with ProcessPoolExecutor(min(jobs, len(GROUPS)), mp_context=get_context("fork")) as pool:
        waits = {pool.submit(run_group, n): n for n in range(len(GROUPS))}
        for w in as_completed(waits):
            n = waits[w]
            try:
                done[n] = w.result()
                err.write(done[n][2])
            except BrokenProcessPool:
                broken.append(n)
            except Exception:  # not a test's own failure: those are in the result
                done[n] = (b"", len(GROUPS[n]), "E", [("ERROR", str(GROUPS[n][0]), traceback.format_exc())], 0)
            err.flush()
    # One test ended its worker, and every test then under way or waiting has
    # no result. Which one can't be told from here: run them again, each group
    # alone. The run has failed either way: when none does it again, that is said.
    again = []
    for n in sorted(broken):
        with ProcessPoolExecutor(1, mp_context=get_context("fork")) as pool:
            try:
                done[n] = pool.submit(run_group, n).result()
                err.write(done[n][2])
            except BrokenProcessPool:
                names = ", ".join(t.id() for t in GROUPS[n])
                again.append(n)
                done[n] = (b"", len(GROUPS[n]), "E", [("ERROR", names, "ended the process it ran in\n")], 0)
    results = [done[n] for n in range(len(GROUPS))]
    said = b"".join(r[0] for r in results)
    write(said)
    err.write("\n")
    bad = [b for r in results for b in r[3]]
    if broken and not again:
        bad.append(("ERROR", "a test ended the process it ran in, but not when run again alone",
                    "one of: " + ", ".join(t.id() for n in sorted(broken) for t in GROUPS[n]) + "\n"))
    for kind, title, why in bad:
        err.write(f"{'=' * 70}\n{kind}: {title}\n{'-' * 70}\n{why}\n")
    skipped = sum(r[4] for r in results)
    err.write(f"{'-' * 70}\nRan {sum(r[1] for r in results)} tests in {time.perf_counter() - started:.3f}s\n\n"
              + (f"FAILED (problems={len(bad)})" if bad else "OK") + (f" (skipped={skipped})" if skipped else "") + "\n")
    err.flush()
    return not bad, said


if __name__ == "__main__":
    sys.exit(0 if run(*sys.argv[1:3]) else 1)
