"""Probes for scui, SourceControl's UI engine (docs/ui/engine.md there).

They drive `listbench`, a window with a 10,000-commit history list, from
outside. It prints `FIRST_FRAME_EPOCH_MS <ms>` once its first frame is on
screen and, when BENCH_SECS ends the run, `FRAMES <n> PRESENTS <n> SKIPPED
<n> SECS <s> BACKEND <Cpu|Gpu> GLYPH_BYTES <n>`.

The budgets are the ones SourceControl set for "better than GPUI" in
docs/ui/engine.md; a change there changes them here, with a version bump.
Linux only for now (idle numbers come from /proc), and a display is needed:
run under `xvfb-run` on a machine without one. Process CPU time counts
every thread, so on a software GPU the GPU path's work shows as CPU time;
these probes measure the CPU path unless they say otherwise.
"""
import os
import signal
import subprocess
import sys
import threading
import time

from harness.systems import ProbeFailed, probe

TIMEOUT = 60


def need_linux_display():
    if not sys.platform.startswith("linux"):
        raise ProbeFailed("Linux only for now: idle numbers are read from /proc")
    if not (os.environ.get("DISPLAY") or os.environ.get("WAYLAND_DISPLAY")):
        raise ProbeFailed("needs a display: run under xvfb-run")


def _proc(pid, name):
    with open(f"/proc/{pid}/{name}") as f:
        return f.read()


def cpu_secs(pid):
    fields = _proc(pid, "stat").rsplit(")", 1)[1].split()
    return (int(fields[11]) + int(fields[12])) / os.sysconf("SC_CLK_TCK")


def status(path):
    out = {}
    for line in _proc(path, "status").splitlines():
        k, _, v = line.partition(":")
        out[k] = v.strip()
    return out


def ctx_switches(pid):
    total = 0
    for tid in os.listdir(f"/proc/{pid}/task"):
        try:
            s = status(f"{pid}/task/{tid}")
        except FileNotFoundError:
            continue
        total += int(s["voluntary_ctxt_switches"]) + int(s["nonvoluntary_ctxt_switches"])
    return total


class Window:
    """One listbench process, its output read on a thread."""

    def __init__(self, ctx, **env):
        self.lines, self.first, self.cpu_at_first, self.end = [], None, None, None
        self.seen = threading.Event()
        self.t0_ms = time.time() * 1000
        self.proc = subprocess.Popen([ctx.binary], cwd=ctx.tmp, env={**ctx.env, **env},
                                     stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
        threading.Thread(target=self._read, daemon=True).start()

    def _read(self):
        for line in self.proc.stdout:
            self.lines.append(line.rstrip())
            parts = line.split()
            if parts[:1] == ["FIRST_FRAME_EPOCH_MS"] and self.first is None:
                self.first = float(parts[1])
                try:
                    self.cpu_at_first = cpu_secs(self.proc.pid)
                except (FileNotFoundError, ProcessLookupError):
                    pass
                self.seen.set()
            elif parts[:1] == ["FRAMES"]:
                self.end = dict(zip(parts[0::2], parts[1::2]))

    def tail(self):
        return " | ".join(self.lines[-6:])

    def startup_ms(self):
        if not self.seen.wait(TIMEOUT):
            self.kill()
            raise ProbeFailed(f"no first frame in {TIMEOUT}s: {self.tail()}")
        return self.first - self.t0_ms

    def finish(self):
        """Wait for a BENCH_SECS run to end; return its rusage and end line."""
        _, code, usage = os.wait4(self.proc.pid, 0)
        self.proc.returncode = code
        time.sleep(0.1)  # let the reader see the last line
        if code != 0 or not self.end:
            raise ProbeFailed(f"listbench exited {code} without its FRAMES line: {self.tail()}")
        return usage, self.end

    def kill(self):
        if self.proc.poll() is None:
            self.proc.send_signal(signal.SIGTERM)
            try:
                self.proc.wait(5)
            except subprocess.TimeoutExpired:
                self.proc.kill()
                self.proc.wait()


def busy(ctx, mode, secs=4, backend="cpu"):
    """CPU ms per frame and fps while `mode` changes the screen every frame,
    with the run's peak memory, end line and output lines."""
    w = Window(ctx, SCUI_BACKEND=backend, BENCH_MODE=mode, BENCH_SECS=str(secs))
    try:
        w.startup_ms()
        usage, end = w.finish()
    finally:
        w.kill()
    frames = int(end["FRAMES"])
    if frames == 0:
        raise ProbeFailed("no frames drawn")
    spent = usage.ru_utime + usage.ru_stime - (w.cpu_at_first or 0)
    return 1000 * spent / frames, frames / float(end["SECS"]), usage.ru_maxrss / 1024, end, w.lines


@probe("first-frame", "performance",
       what="window shows its first frame under 250 ms (median of 3)")
def first_frame(ctx):
    need_linux_display()
    times = []
    for _ in range(3):
        w = Window(ctx, SCUI_BACKEND="cpu", BENCH_MODE="idle", BENCH_SECS="1")
        try:
            times.append(w.startup_ms())
            w.finish()
        finally:
            w.kill()
    ms = sorted(times)[1]
    # 250 ms: people read an app that opens within about a quarter second as
    # instant; GPUI took 183 ms on the cloud host (engine.md Measurements).
    return {"ok": ms < 250, "metrics": {"first_frame_ms": round(ms, 1)},
            "notes": [f"trials: {[round(t) for t in times]}"]}


@probe("idle-quiet", "performance",
       what="idle window: under 64 MB, at most 4 threads, 1 wakeup/s and 0.1% CPU")
def idle_quiet(ctx):
    need_linux_display()
    w = Window(ctx, SCUI_BACKEND="cpu", BENCH_MODE="idle")
    try:
        w.startup_ms()
        time.sleep(2)  # settle: the first frame's work is not idle work
        pid = w.proc.pid
        c0, s0, t0 = cpu_secs(pid), ctx_switches(pid), time.monotonic()
        time.sleep(8)
        c1, s1, t1 = cpu_secs(pid), ctx_switches(pid), time.monotonic()
        st = status(pid)
    finally:
        w.kill()
    m = {"idle_rss_mb": round(int(st["VmRSS"].split()[0]) / 1024, 1),
         "threads": int(st["Threads"]),
         "wakeups_per_s": round((s1 - s0) / (t1 - t0), 2),
         "cpu_pct": round(100 * (c1 - c0) / (t1 - t0), 3)}
    # 64 MB: a window of text should leave room on a 4 GB laptop; GPUI used
    # 154 MB. 4 threads, 1 wakeup/s, 0.1%: a window nobody touches should
    # not cost battery; GPUI used 32 threads and 66 wakeups/s.
    fails = [k for k, limit in (("idle_rss_mb", 64), ("threads", 4),
                                ("wakeups_per_s", 1), ("cpu_pct", 0.1)) if m[k] > limit]
    return {"ok": not fails, "metrics": m, "notes": [f"over budget: {', '.join(fails)}"] if fails else []}


# Frames drawn in 3 s of idle: the first, plus room for a redraw the window
# system asks for (an expose). A frame with no damage is drawn but not
# presented, so presents alone miss a scheduler that redraws while idle.
IDLE_MAX_FRAMES = 3


@probe("idle-no-redraw", "correctness", version=2,
       what="nothing changes, nothing is drawn: one present and at most 3 frames in 3 s of idle")
def idle_no_redraw(ctx):
    need_linux_display()
    w = Window(ctx, SCUI_BACKEND="cpu", BENCH_MODE="idle", BENCH_SECS="3")
    try:
        w.startup_ms()
        _, end = w.finish()
    finally:
        w.kill()
    presents, frames = int(end["PRESENTS"]), int(end["FRAMES"])
    notes = [f"{presents} presents with nothing changing"] if presents != 1 else []
    notes += [f"{frames} frames drawn with nothing changing"] if frames > IDLE_MAX_FRAMES else []
    return {"ok": not notes, "metrics": {"presents": presents, "frames": frames}, "notes": notes}


@probe("scroll-cost", "performance",
       what="scrolling every frame costs under 4 ms of CPU per frame")
def scroll_cost(ctx):
    need_linux_display()
    ms, fps, peak, _, _ = busy(ctx, "anim")
    # 4 ms: a quarter of a 60 Hz frame, so a slow laptop still keeps up;
    # GPUI spent 15.3 ms per frame on the cloud host.
    return {"ok": ms < 4, "metrics": {"scroll_frame_ms": round(ms, 2), "fps": round(fps, 1),
                                      "scroll_peak_mb": round(peak, 1)}}


@probe("select-cost", "performance",
       what="moving the selection every frame costs under 1.5 ms of CPU per frame")
def select_cost(ctx):
    need_linux_display()
    ms, fps, peak, _, _ = busy(ctx, "select")
    # 1.5 ms: a small change should cost about what it changes; GPUI redrew
    # the whole window for 14.1 ms per frame.
    return {"ok": ms < 1.5, "metrics": {"select_frame_ms": round(ms, 2), "fps": round(fps, 1),
                                        "select_peak_mb": round(peak, 1)}}


@probe("no-gpu-needed", "platform",
       what="with the GPU path off, the window still opens and scrolls on the CPU")
def no_gpu_needed(ctx):
    need_linux_display()
    _, fps, _, end, _ = busy(ctx, "anim", secs=2)
    ok = end["BACKEND"] == "Cpu" and fps >= 30
    return {"ok": ok, "metrics": {"fps": round(fps, 1)},
            "notes": [] if ok else [f"backend {end['BACKEND']}, {fps:.0f} fps"]}


# What listbench logs when its governor asks for the GPU: it either moves
# ("drawing on the GPU") or the GPU can't be used ("staying on the CPU").
GPU_ASKED = ("scui: drawing on the GPU", "scui: staying on the CPU")


@probe("auto-stays-on-cpu", "correctness", version=2,
       what="automatic choice: frames that are already fast never ask for the GPU")
def auto_stays_on_cpu(ctx):
    need_linux_display()
    _, _, _, end, lines = busy(ctx, "anim", secs=3, backend="auto")
    # Ending on the CPU is not enough: on a machine with no usable GPU the
    # attempt fails and the run ends on the CPU anyway. Fast frames must not
    # make the governor ask at all.
    asked = [ln for ln in lines if ln.startswith(GPU_ASKED)]
    notes = [f"ended on {end['BACKEND']} with fast frames"] if end["BACKEND"] != "Cpu" else []
    notes += [f"asked for the GPU with fast frames: {asked[0]}"] if asked else []
    return {"ok": not notes, "notes": notes}
