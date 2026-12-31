"""System evals: test a ROMA system itself, not an agent.

    python3 -m harness system list
    python3 -m harness system run sourcecontrol --checkout ../SourceControl
    python3 -m harness system run sourcecontrol --checkout ../SourceControl --record --run-by <name>
    python3 -m harness system history sourcecontrol

Each system is a folder `systems/<name>/` with `system.toml` (how to build it,
where the binary lands) and `probes.py` (the probes). A probe drives the built
program from outside, in a throwaway directory, and returns pass/fail plus
numbers. Kinds: correctness, performance, concurrency, security, platform.
Docs: docs/systems.md.
"""
import datetime as dt
import importlib.util
import json
import os
import platform
import shutil
import subprocess
import sys
import tempfile
import threading
import time
import tomllib
from pathlib import Path

from .evalpkg import ROOT

SYSTEMS = ROOT / "systems"
RESULTS = ROOT / "results" / "systems"
SCHEMA = "roma.system-run/1"
KINDS = ("correctness", "performance", "concurrency", "security", "platform")
_REGISTRY = []


def probe(id, kind, version=1, what=""):
    """Register a probe function `fn(ctx) -> dict`. The dict may hold `ok`
    (default True), `metrics` (numbers), `notes` (list of str)."""
    if kind not in KINDS:
        raise ValueError(f"probe {id}: kind {kind!r} not in {KINDS}")

    def wrap(fn):
        _REGISTRY.append({"id": id, "kind": kind, "version": version, "what": what, "fn": fn})
        return fn
    return wrap


class Ctx:
    """What a probe gets: the binary, a fresh temp dir, and helpers."""

    def __init__(self, binary, env=None, clear=()):
        self.binary = str(binary)
        self.env = {k: v for k, v in os.environ.items() if k not in set(clear)}
        self.env.update(env or {})
        self.tmp = Path(tempfile.mkdtemp(prefix="probe-"))

    def run(self, *args, cwd=None, check=True, env=None, timeout=120):
        r = subprocess.run([self.binary, *map(str, args)], cwd=cwd or self.tmp,
                           env={**self.env, **(env or {})}, capture_output=True, text=True,
                           timeout=timeout)
        if check and r.returncode != 0:
            raise ProbeFailed(f"`{Path(self.binary).name} {' '.join(map(str, args))}` exited "
                              f"{r.returncode}: {(r.stderr or r.stdout).strip()[:300]}")
        return r

    def timed(self, *args, **kw):
        t = time.perf_counter()
        r = self.run(*args, **kw)
        return r, (time.perf_counter() - t) * 1000

    def measure(self, *args, cwd=None, check=True, env=None, timeout=300):
        """Run like `run`, and also return wall time in ms and the program's
        peak memory (resident set) in MB: `(result, ms, peak_mb)`."""
        argv = [self.binary, *map(str, args)]
        r, ms, mb = run_measured(argv, cwd or self.tmp, {**self.env, **(env or {})}, timeout)
        if check and r.returncode != 0:
            raise ProbeFailed(f"`{Path(self.binary).name} {' '.join(map(str, args))}` exited "
                              f"{r.returncode}: {(r.stderr or r.stdout).strip()[:300]}")
        return r, ms, mb

    def close(self):
        shutil.rmtree(self.tmp, ignore_errors=True)


class ProbeFailed(Exception):
    pass


def _self_peak_kb():
    import resource
    v = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss
    return v / 1024 if sys.platform == "darwin" else v  # macOS reports bytes


def _proc_hwm_kb(pid):
    """Linux: the process's own peak resident set so far (VmHWM), or 0."""
    try:
        with open(f"/proc/{pid}/status") as f:
            for line in f:
                if line.startswith("VmHWM:"):
                    return int(line.split()[1])
    except (OSError, ValueError):
        pass
    return 0


def _stack_start(pid):
    """Linux: where the process's stack starts, or None. A copy of us has it
    where we do; a program that was loaded has its own."""
    try:
        with open(f"/proc/{pid}/stat") as f:
            return int(f.read().rpartition(")")[2].split()[25])
    except (OSError, ValueError, IndexError):
        return None


def _windows_peak_mb(handle):
    import ctypes
    from ctypes import wintypes

    class Counters(ctypes.Structure):
        _fields_ = [("cb", wintypes.DWORD), ("PageFaultCount", wintypes.DWORD),
                    ("PeakWorkingSetSize", ctypes.c_size_t), ("WorkingSetSize", ctypes.c_size_t),
                    ("QuotaPeakPagedPoolUsage", ctypes.c_size_t),
                    ("QuotaPagedPoolUsage", ctypes.c_size_t),
                    ("QuotaPeakNonPagedPoolUsage", ctypes.c_size_t),
                    ("QuotaNonPagedPoolUsage", ctypes.c_size_t),
                    ("PagefileUsage", ctypes.c_size_t), ("PeakPagefileUsage", ctypes.c_size_t)]
    c = Counters()
    c.cb = ctypes.sizeof(c)
    ok = ctypes.WinDLL("psapi").GetProcessMemoryInfo(wintypes.HANDLE(int(handle)),
                                                     ctypes.byref(c), c.cb)
    return c.PeakWorkingSetSize / 1048576 if ok else None


def run_measured(argv, cwd, env, timeout):
    """Run `argv` to completion; return `(CompletedProcess, ms, peak_mb)`.

    Peak memory is the child's own peak resident set. On Linux and macOS the
    kernel's figure for a child also counts this Python process's size at the
    moment it started the child (the copy made before the new program
    loads). So when that figure is not above our own size, the child was
    smaller than us: on Linux the child's own peak, sampled from /proc while
    it runs, is used instead (it can miss a spike in its last millisecond).
    Popen can return while the child is still that copy (seen on Linux 7.0), so
    samples count only once its stack is not where ours is.
    If no sample was taken (the child exited within a few ms, or macOS),
    its own peak is unknown and is returned as None, never as our size.
    On Windows the figure comes from the process handle and is exact.
    """
    with tempfile.TemporaryFile() as out, tempfile.TemporaryFile() as err:
        t = time.perf_counter()
        p = subprocess.Popen(argv, cwd=cwd, env=env, stdout=out, stderr=err)
        sampled = [0]
        done = threading.Event()
        killed = threading.Event()

        def kill():
            killed.set()
            p.kill()

        timer = threading.Timer(timeout, kill)
        timer.start()
        if sys.platform.startswith("linux"):
            ours = _stack_start(os.getpid())

            def sample():
                loaded = False
                while not done.is_set():
                    # In this order: the size read next is then the program's too.
                    loaded = loaded or _stack_start(p.pid) not in (ours, None)
                    if loaded:
                        sampled[0] = max(sampled[0], _proc_hwm_kb(p.pid))
                    done.wait(0.002)
            threading.Thread(target=sample, daemon=True).start()
        try:
            if sys.platform == "win32":
                p.wait()
                ms = (time.perf_counter() - t) * 1000
                peak_mb = _windows_peak_mb(p._handle)
            else:
                _, status, ru = os.wait4(p.pid, 0)
                ms = (time.perf_counter() - t) * 1000
                p.returncode = os.waitstatus_to_exitcode(status)
                child_kb = ru.ru_maxrss / 1024 if sys.platform == "darwin" else ru.ru_maxrss
                # Our own peak only grows, so read it after the child: the size
                # copied into the child at its start can't be above it.
                floor_kb = _self_peak_kb()
                peak_kb = child_kb if child_kb > floor_kb else sampled[0]
                peak_mb = peak_kb / 1024 if peak_kb else None
        finally:
            done.set()
            timer.cancel()
        if killed.is_set():
            raise subprocess.TimeoutExpired(argv, timeout)
        out.seek(0)
        err.seek(0)
        r = subprocess.CompletedProcess(argv, p.returncode,
                                        out.read().decode(errors="replace"),
                                        err.read().decode(errors="replace"))
    return r, ms, None if peak_mb is None else round(peak_mb, 1)


def systems():
    return sorted(p.parent.name for p in SYSTEMS.glob("*/system.toml"))


def load(name, root=None):
    d = Path(root or SYSTEMS) / name
    cfg = tomllib.loads((d / "system.toml").read_text())
    _REGISTRY.clear()
    spec = importlib.util.spec_from_file_location(f"systems_{name}_probes", d / "probes.py")
    mod = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = mod
    spec.loader.exec_module(mod)
    return cfg, list(_REGISTRY)


def binary_path(cfg, checkout):
    b = Path(checkout) / cfg["binary"]
    if sys.platform == "win32" and not b.suffix:
        b = b.with_suffix(".exe")
    return b


def build(cfg, checkout):
    t = time.perf_counter()
    r = subprocess.run(cfg["build"], shell=True, cwd=checkout, capture_output=True, text=True)
    if r.returncode != 0:
        raise SystemExit(f"build failed ({cfg['build']}):\n{r.stderr[-2000:]}")
    return round(time.perf_counter() - t, 1)


def run_probes(probes, binary, only=None, env=None, clear=()):
    """`clear`: environment variables the probes must not inherit, such as
    the person's own settings for the system (its real data store)."""
    out = []
    for p in probes:
        if only and p["id"] not in only:
            continue
        ctx = Ctx(binary, env, clear)
        t = time.perf_counter()
        try:
            res = p["fn"](ctx) or {}
            ok, err = bool(res.get("ok", True)), None
        except ProbeFailed as e:
            res, ok, err = {}, False, str(e)
        except subprocess.TimeoutExpired as e:
            res, ok, err = {}, False, f"timed out: {e}"
        finally:
            ctx.close()
        out.append({"id": p["id"], "kind": p["kind"], "version": p["version"], "ok": ok,
                    "seconds": round(time.perf_counter() - t, 2),
                    "metrics": res.get("metrics", {}), "notes": res.get("notes", []),
                    "error": err})
    return out


def host():
    """Enough to tell whether two performance runs are comparable. No hostname."""
    return {"os": platform.system(), "machine": platform.machine(),
            "cpus": os.cpu_count(), "python": platform.python_version()}


def git_rev(path):
    r = subprocess.run(["git", "rev-parse", "HEAD"], cwd=path, capture_output=True, text=True)
    if r.returncode:
        return None
    dirty = subprocess.run(["git", "status", "--porcelain"], cwd=path, capture_output=True,
                           text=True).stdout.strip()
    return r.stdout.strip()[:12] + ("-dirty" if dirty else "")


def report(run):
    rows = [("probe", "kind", "result", "seconds", "numbers")]
    for p in run["probes"]:
        nums = ", ".join(f"{k}={v}" for k, v in p["metrics"].items())
        rows.append((p["id"], p["kind"], "pass" if p["ok"] else "FAIL", p["seconds"], nums))
    w = [max(len(str(r[i])) for r in rows) for i in range(len(rows[0]))]
    lines = ["  ".join(str(c).ljust(x) for c, x in zip(r, w)).rstrip() for r in rows]
    for p in run["probes"]:
        for n in ([p["error"]] if p["error"] else []) + p["notes"]:
            lines.append(f"  {p['id']}: {n}")
    failed = sum(not p["ok"] for p in run["probes"])
    lines.append(f"\n{run['system']} at {run['system_commit']}: {len(run['probes']) - failed} "
                 f"passed, {failed} failed on {run['host']['os']} {run['host']['machine']}.")
    return "\n".join(lines)


def load_runs(name):
    return [json.loads(p.read_text()) for p in sorted((RESULTS / name).glob("*.json"))]


def compare(prev, cur, tolerance=0.25):
    """Performance numbers that got worse by more than `tolerance` since the last
    recorded run on a comparable host. Metrics named *_ms (time) and *_mb (peak
    memory) count; lower is better."""
    if prev["host"] != cur["host"]:
        return []
    before = {p["id"]: p for p in prev["probes"]}
    out = []
    for p in cur["probes"]:
        b = before.get(p["id"])
        if not b or b["version"] != p["version"]:
            continue
        for k, v in p["metrics"].items():
            old = b["metrics"].get(k)
            unit = k.rsplit("_", 1)[-1]
            if unit in ("ms", "mb") and isinstance(old, (int, float)) and old > 0 \
                    and isinstance(v, (int, float)) and v > old * (1 + tolerance):
                out.append(f"{p['id']}.{k}: {old} -> {v} {unit.upper() if unit == 'mb' else unit} "
                           f"(+{(v / old - 1):.0%})")
    return out


def cmd_system(a):
    if a.action == "list":
        for name in systems():
            cfg, probes = load(name)
            print(f"{name}: {cfg.get('what', '')}")
            for p in probes:
                print(f"  {p['id']:<28} {p['kind']:<12} v{p['version']}  {p['what']}")
        return 0
    if a.action == "history":
        for r in load_runs(a.system):
            failed = [p["id"] for p in r["probes"] if not p["ok"]]
            print(f"{r['started']}  {r['system_commit']}  {r['host']['os']}  "
                  f"{'failed: ' + ', '.join(failed) if failed else 'all passed'}")
        return 0
    cfg, probes = load(a.system)
    checkout = Path(a.checkout).resolve()
    build_s = None if a.no_build else build(cfg, checkout)
    binary = binary_path(cfg, checkout)
    if not binary.exists():
        raise SystemExit(f"{binary} not found; build it or drop --no-build")
    started = dt.datetime.now(dt.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
    run = {"schema": SCHEMA, "system": a.system, "started": started,
           "system_commit": git_rev(checkout), "harness_commit": git_rev(ROOT),
           "host": host(), "build_seconds": build_s, "run_by": a.run_by,
           "probes": run_probes(probes, binary, set(a.probe or []), cfg.get("env"),
                                cfg.get("clear_env", ()))}
    print(report(run))
    same_host = [r for r in load_runs(a.system) if r["host"] == run["host"]]
    if same_host:
        worse = compare(same_host[-1], run)
        if worse:
            print("\nSlower than the last recorded run on this kind of host:")
            print("\n".join("  " + w for w in worse))
    if a.json:
        print(json.dumps(run, indent=2))
    if a.record:
        if not a.run_by:
            raise SystemExit("--record needs --run-by")
        if a.probe:
            raise SystemExit("--record needs every probe; drop --probe")
        if any(str(run[k] or "").endswith("-dirty") for k in ("system_commit", "harness_commit")):
            raise SystemExit("not recording: a checkout has uncommitted changes")
        d = RESULTS / a.system
        d.mkdir(parents=True, exist_ok=True)
        p = d / f"{started.replace(':', '')}-{run['host']['os'].lower()}.json"
        p.write_text(json.dumps(run, indent=2) + "\n")
        print(f"recorded {p.relative_to(ROOT)}")
    return 1 if any(not p["ok"] for p in run["probes"]) else 0
