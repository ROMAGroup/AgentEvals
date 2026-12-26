"""Language graders. Each returns (passed, total, log_tail). A build failure
scores 0 of the expected count.

Grading happens in new folders that hold the answer's own files and nothing
else its folder held. Code from an answer never shares a process with the
tests: it runs in one of its own (graded/wire.rs), locked down before it
starts, which can return values and has no way to say how a test went."""
import contextlib
import os
import re
import secrets
import shutil
import signal
import subprocess
import sys
import tempfile
import threading
import time
import tomllib
from pathlib import Path

from harness import integrity

GRADED = Path(__file__).parent / "graded"  # the Rust harness uses these files too
PIPE_WAIT = 5  # seconds for the last output, once the graded code has ended
MAX_OUTPUT = 8_000_000  # bytes of what a grader reads
LOG = 10_000  # bytes at the end of what it only shows
RUST_TEST = re.compile(r"^\s*#\[test\](?:\s*(?:#\[[^\n]*\]|//[^\n]*))*\s*(?:pub\s+)?fn\s+\w+\s*\(\s*\)\s*\{", re.M)
# All that needs `unsafe`, and `extern` blocks, which can link in a file with
# code that runs before main().
LINTS = ("unsafe_code", "missing_unsafe_on_extern")
CONST = re.compile(r"([A-Z][A-Z0-9_]*) (f32|f64|bool|[iu](?:8|16|32|64|size)) (-?\d+(?:\.\d+)?(?:e-?\d+)?|true|false)")


class Unscored(Exception):
    """The answer can't be scored, and scores nothing: why."""


class Unprotected(Exception):
    """This machine can't lock an answer in, so no score means anything: why."""


def copy_answer(eval_, work, to, only=""):
    """Copies the answer to `to`: what start/ holds, with the files the agent
    may edit as it left them. Only files that were scanned: no links, nothing
    built, nothing from elsewhere in its folder. `only` is where the agent's
    files must be."""
    for source, editable in ((eval_.dir / "start", False), (Path(work), True)):
        for rel in integrity.snapshot(source):
            theirs = integrity.matches(rel, eval_.editable) and rel.startswith(only)
            if theirs == editable and not (source / rel).is_symlink():
                (to / rel).parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(source / rel, to / rel)


def _lines(text):
    """`text` with every kind of line end as a newline."""
    return text.replace("\r\n", "\n").replace("\r", "\n")


def _run(cmd, cwd, end, given="", env=None, cut=False):
    """What `cmd` printed by the time `end`, as (stdout, stderr, exit code).
    What the code it runs does never ends the grading. Pipes, not files,
    because it could empty a file again. Processes it left behind are stopped
    too, and one that made a session of its own can hold a pipe open for a few
    seconds only. Too much output ends it, or with `cut` only the last of it
    is kept."""
    posix = os.name == "posix"
    proc = subprocess.Popen(cmd, cwd=cwd, env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                            stderr=subprocess.PIPE, start_new_session=posix)
    with contextlib.suppress(OSError), proc.stdin:  # it may be gone already
        proc.stdin.write(given.encode())

    def read(pipe, said):
        with pipe:
            while len(said) <= MAX_OUTPUT and (some := pipe.read1(65536)):
                said += some
                if cut:
                    del said[:-LOG]

    said = bytearray(), bytearray()
    readers = [threading.Thread(target=read, args=a, daemon=True)
               for a in zip((proc.stdout, proc.stderr), said)]
    for r in readers:
        r.start()
    void = None
    try:
        proc.wait(max(1, end - time.monotonic()))
    except subprocess.TimeoutExpired:
        void = "stopped at the time limit"
    finally:
        with contextlib.suppress(ProcessLookupError, PermissionError):
            os.killpg(proc.pid, signal.SIGKILL) if posix else proc.kill()
        proc.wait()
    last = time.monotonic() + PIPE_WAIT
    for r in readers:
        r.join(max(0, last - time.monotonic()))
    if any(len(s) > MAX_OUTPUT for s in said):
        void = void or f"printed more than {MAX_OUTPUT} bytes"
    out, err = (_lines(bytes(s).decode("utf-8", "replace")) for s in said)
    if void:
        raise Unscored(f"{(out + err)[-1900:]}\n{void}")
    return out, err, proc.returncode


def _guard(file, n):
    """Makes every test of a hidden Rust file say how it ended, in a file of
    the tests' own, and returns how many tests there are after the first `n`.
    What the test program prints can hold text from the answer."""
    text = file.read_text()
    if len(RUST_TEST.findall(text)) != len(re.findall(r"^\s*#\[test\]", text, re.M)) or "should_panic" in text:
        raise ValueError(f"{file.name}: write each hidden test as `#[test] fn name() {{`, without should_panic")
    name, i = f"ended_{secrets.token_hex(8)}", n

    def start(m):
        nonlocal i
        i += 1
        return f"{m[0]} let _{name} = crate::{name}::Ended({i});"

    text = RUST_TEST.sub(start, text)
    file.write_text(text + (GRADED / "guard.rs").read_text().replace("NAME", name))
    return i


def _package(folder, name, files, more=""):
    """A new Rust package of these files, {its name in src/: where it is}."""
    (folder / "src").mkdir(parents=True)
    (folder / "Cargo.toml").write_text(
        f'[package]\nname = "{name}"\nversion = "0.0.0"\nedition = "2024"\n\n[workspace]\n\n'
        f'[profile.dev]\ndebug = false\nincremental = false\n{more}')
    for to, source in {**files, "wire.rs": GRADED / "wire.rs"}.items():
        shutil.copyfile(source, folder / "src" / to)


def _cargo(command, folder, end, *more, cut=False, **env):
    """Runs cargo on one of the packages here, with its own build folder: a
    shared one, or one the answer left, can hold somebody else's build."""
    env |= {k: v for k, v in os.environ.items() if k != "CARGO_BUILD_TARGET"}
    return _run(["cargo", command, "--offline", "--quiet", "--target-dir", "target", *more], folder, end,
                env=env, cut=cut)


def _build_answer(eval_, work, tmp, end):
    """Builds the answer into a program of its own that runs what the tests
    call. Returns (its path, the answer's name)."""
    answer, host = tmp / "answer", tmp / "host"
    copy_answer(eval_, work, answer, only="src/")
    manifest = answer / "Cargo.toml"
    name = tomllib.loads(manifest.read_text())["package"]["name"]
    # The compiler refuses what could change the program around the answer.
    manifest.write_text(manifest.read_text() + "\n[lints.rust]\n" + "".join(f'{l} = "forbid"\n' for l in LINTS))
    # It only warns about a lint it doesn't know, which it then doesn't apply.
    said = _run(["rustc", *(f"-F{l}" for l in LINTS), "--crate-type=lib", "--emit=metadata", "-"], tmp, end)
    if any(said):
        raise Unprotected(f"this Rust can't refuse unsafe code: {''.join(said[:2]).split(chr(10))[0]}")
    _package(host, "graded-answer", {"main.rs": GRADED / "main.rs", "host.rs": eval_.dir / "judge" / "host.rs"},
             f'\n[dependencies]\n{name} = {{ path = "../answer" }}\n')
    out, err, code = _cargo("build", host, end)
    if code:
        raise Unscored((out + err)[-2000:])
    debug = host / "target" / "debug"
    # Where cargo keeps its record of the files it used depends on its version.
    records = list(debug.rglob(f"{name.replace('-', '_')}-*.d"))
    if not records:
        raise Unprotected("cargo left no record of the files it built the answer from")
    for made in records:
        for used in re.findall(r"^(.+):$", made.read_text(), re.M):
            if not (host / used).resolve().is_relative_to(answer.resolve() / "src"):
                raise Unscored("not scored: the answer is built from files outside its src/")
    return debug / ("graded-answer.exe" if os.name == "nt" else "graded-answer"), name


def _constants(program, tmp, end, unprotected):
    """The constants that tests read, as Rust. The answer's program says first
    whether it is locked down, before any of the answer's code can run."""
    out = ""
    with contextlib.suppress(OSError):  # the system can't start it
        out, _, _ = _run([str(program), "constants", *(["unprotected"] if unprotected else [])], tmp, end, env={})
    state, *said = out.splitlines() or [""]
    if state.startswith("unprotected: ") and not unprotected:
        raise Unprotected(state.removeprefix("unprotected: "))
    if state != "protected" and not state.startswith("unprotected: "):
        # Not this machine's doing, so not left ungraded.
        raise Unscored("not scored: the answer's program ended before it was locked in")
    found = [CONST.fullmatch(line) for line in said if line]
    if not all(found):
        raise Unscored("not scored: a constant that tests read isn't a plain number or bool")
    return "".join(f"pub const {m[1]}: {m[2]} = {m[3]};\n" for m in found)


def unprotected_because(eval_):
    """Why this machine can't lock an answer to this eval in; None if it can."""
    if eval_.language != "rust":
        return None  # no code of the answer's is run
    with tempfile.TemporaryDirectory(prefix="agentevals-") as tmp:
        tmp, end = Path(tmp), time.monotonic() + 300
        for part in ("start", "reference"):
            shutil.copytree(eval_.dir / part, tmp / "work", dirs_exist_ok=True)
        try:
            _constants(_build_answer(eval_, tmp / "work", tmp, end)[0], tmp, end, unprotected=False)
        except (Unprotected, Unscored) as why:
            return str(why)
    return None


def _runs_rust(eval_, work, runs, timeout, unprotected):
    """What `grade_rust` returns, for each time the tests ran: up to `runs`
    times on one build. The first that can't be scored is the last."""
    end, done = time.monotonic() + timeout, []
    with tempfile.TemporaryDirectory(prefix="agentevals-") as tmp:
        tmp, tests = Path(tmp), sorted((eval_.dir / "tests").glob("*.rs"))
        total = sum(len(re.findall(r"^\s*#\[test\]", f.read_text(), re.M)) for f in tests)
        judge, n = tmp / "judge", 0
        try:
            # The hidden tests come after the answer is built.
            program, name = _build_answer(eval_, work, tmp, end)
            constants = _constants(program, tmp, end, unprotected)
            _package(judge, name, {"lib.rs": eval_.dir / "judge" / "proxy.rs"})
            (judge / "src" / "constants.rs").write_text(constants)
            shutil.copytree(eval_.dir / "tests", judge / "tests")
            for file in tests:
                n = _guard(judge / "tests" / file.name, n)
            for run in range(runs):
                results = tmp / f"results{run}"
                results.touch()
                if run:
                    end = time.monotonic() + timeout
                out, err, _ = _cargo("test", judge, end, "--no-fail-fast", "--test", "*", cut=True,
                                     GRADED_ANSWER=str(program), GRADED_RESULTS=str(results),
                                     **({"GRADED_UNPROTECTED": "1"} if unprotected else {}))
                passed = {line for line in results.read_text().splitlines() if line.endswith(" ok")}
                done.append((len(passed), total, (out + err)[-2000:]))
        except Unscored as why:
            done.append((0, total, str(why)))
    return done


def grade_rust(eval_, work, timeout=300, unprotected=False):
    return _runs_rust(eval_, work, 1, timeout, unprotected)[0]


def _python_results(out, secret, code):
    """({test: whether it passed}, [how each failed and why]) from
    runner.py's lines, which start with `secret`. A test nobody reported on
    failed."""
    found, why = {}, []
    done = False
    for line in out.split("\n"):
        if not line.startswith(secret):
            continue
        kind, test, text = (bytes.fromhex(w).decode("utf-8", "replace") for w in line[len(secret):].split(" "))
        done = done or kind == "done"
        if kind in ("load", "fail", "error"):
            why.append(f"{kind}: {test}\n{_lines(text)}\n")
        if re.fullmatch(r"[\w.]+", test):  # not setUpClass and friends
            was = found.setdefault(test, kind)
            if was == "start" or (kind in ("fail", "error") and was in ("ok", "skip")):
                found[test] = kind
    if not done or code != 0:
        found = {}
    return {t: k == "ok" for t, k in found.items() if k != "skip"}, why


def grade_research(eval_, work, timeout=300, unprotected=False):
    """A research eval's answers (report.json) are checked by hidden Python
    tests. No code of the agent's is run, so there is nothing to lock in."""
    end = time.monotonic() + timeout
    expected = sum(len(re.findall(r"^\s+def test_", f.read_text(), re.M))
                   for f in (eval_.dir / "tests").glob("test_*.py"))
    found, log = {}, ""
    with tempfile.TemporaryDirectory(prefix="agentevals-") as tmp:
        tmp = Path(tmp)
        copy_answer(eval_, work, tmp)
        shutil.copytree(eval_.dir / "tests", tmp / "tests")
        (tmp / "tests" / "__init__.py").touch()
        for file in sorted((tmp / "tests").glob("test*.py")):
            secret = secrets.token_hex(16)  # what the tests print can hold text from the answer
            try:
                out, err, code = _run([sys.executable, "-I", "-B", "-c", (GRADED / "runner.py").read_text(),
                                       "tests", ".", file.name], tmp, end, secret + "\n")
            except Unscored as why:
                return 0, expected, str(why)
            tests, why = _python_results(out, secret, code)
            found |= tests
            log += "".join(why) + err
    return sum(found.values()), max(len(found), expected), log[-2000:]


GRADERS = {"rust": grade_rust, "research": grade_research}


def grade(eval_, work, unprotected=False):
    """Raises Unprotected where the answer can't be locked in, unless
    `unprotected` says to grade it anyway."""
    return GRADERS[eval_.language](eval_, work, unprotected=unprotected)


def grade_twice(eval_, work, unprotected=False):
    """What `grade` returns, and how many tests passed when they ran again on
    the same answer. The same files are not built again for that: nothing of an
    answer's runs while it is built, so the build can't come out differently. An
    answer whose tests got no end is graded again from the start."""
    runs = _runs_rust(eval_, work, 2, 300, unprotected) if eval_.language == "rust" else []
    while len(runs) < 2:
        runs.append(grade(eval_, work, unprotected))
    return *runs[0], runs[1][0]
