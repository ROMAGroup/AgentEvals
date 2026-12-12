"""How each provider's CLI is invoked.

Runners use the CLI's own sign-in (your subscription plan), never an API key.
API-key environment variables are stripped before launch so a stray key can't
silently switch a run to pay-per-token billing.

Flags change between CLI versions. If a runner breaks, fix the command here and
note the CLI version in the PR.
"""
import json
import os
import re
import shutil
import subprocess

API_KEY_VARS = [
    "ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN",
    "OPENAI_API_KEY", "CODEX_API_KEY",
    "GEMINI_API_KEY", "GOOGLE_API_KEY", "GOOGLE_GENAI_USE_VERTEXAI",
]

RUNNERS = {
    # `web` is True for evals that need live web search (eval.toml `web`).
    # Claude Code's WebSearch/WebFetch and Gemini CLI's google_web_search are
    # on by default; Codex defaults to cached search results, so it is asked
    # for live ones.
    "claude": {
        "provider": "anthropic",
        "cmd": lambda prompt, model, web=False: [
            "claude", "-p", prompt, "--output-format", "json",
            "--dangerously-skip-permissions", "--model", model],
    },
    "codex": {
        "provider": "openai",
        "cmd": lambda prompt, model, web=False: [
            "codex", "exec", *(["-c", 'web_search="live"'] if web else []), "--json",
            "--full-auto", "--skip-git-repo-check", "-m", model, prompt],
    },
    "gemini": {
        "provider": "google",
        "cmd": lambda prompt, model, web=False: [
            "gemini", "-p", prompt, "--yolo", "--output-format", "json", "-m", model],
    },
    # Not agents. Used by selftest to prove a grader can pass and can fail.
    "reference": {"provider": "none", "cmd": None},  # copies reference/ in
    "empty": {"provider": "none", "cmd": None},      # leaves start/ untouched
}

LIMIT_RE = re.compile(r"usage limit|rate limit|quota|429|resource.?exhausted", re.I)


def plan_env():
    env = dict(os.environ)
    for var in API_KEY_VARS:
        env.pop(var, None)
    return env


def check_available(name):
    cmd = RUNNERS[name]["cmd"]
    if cmd and shutil.which(cmd("", "")[0]) is None:
        raise SystemExit(f"{cmd('', '')[0]} not found on PATH. Install it and sign in "
                         "with your plan first.")


def usage_of(stdout):
    """What a run cost and did, from the CLI's JSON output, or None. Claude
    Code's `--output-format json` prints one object with the answer, cost,
    turns and tool use. The raw tail is mostly timing telemetry, and these
    fields fall off its end, so they are read before anything is cut."""
    try:
        data = json.loads(stdout)
    except ValueError:
        return None
    if not isinstance(data, dict):
        return None
    usage = data.get("usage") if isinstance(data.get("usage"), dict) else {}
    num = lambda v: v if isinstance(v, (int, float)) and not isinstance(v, bool) else None
    out = {
        "cost_usd": num(data.get("total_cost_usd")),
        "turns": num(data.get("num_turns")),
        "duration_s": round(data["duration_ms"] / 1000, 1) if num(data.get("duration_ms")) else None,
        "input_tokens": num(usage.get("input_tokens")),
        "output_tokens": num(usage.get("output_tokens")),
        # Not recorded: usage.server_tool_use counts only server-side tools,
        # and Claude Code's WebSearch/WebFetch run client-side, so it read 0
        # for trials that searched (first v3 research run, 14-19 turns).
        "result_tail": str(data.get("result") or "")[-800:],
    }
    return out if any(v not in (None, "") for v in out.values()) else None


def run_agent(runner, prompt, model, workdir, timeout, web=False):
    """Returns (status, output_tail, usage). status: complete|crashed|timeout|
    rate_limited; usage from `usage_of`, or None."""
    if RUNNERS[runner]["cmd"] is None:
        return "complete", "", None
    try:
        proc = subprocess.run(RUNNERS[runner]["cmd"](prompt, model, web), cwd=workdir, env=plan_env(), text=True,
                              capture_output=True, timeout=timeout, stdin=subprocess.DEVNULL)
    except subprocess.TimeoutExpired:
        return "timeout", "", None
    usage = usage_of(proc.stdout)
    out = (proc.stdout + proc.stderr)[-4000:]
    if proc.returncode != 0:
        return ("rate_limited" if LIMIT_RE.search(out) else "crashed"), out, usage
    return "complete", out, usage
