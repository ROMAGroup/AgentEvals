"""How each provider's CLI is invoked.

Runners use the CLI's own sign-in (your subscription plan), never an API key.
API-key environment variables are stripped before launch so a stray key can't
silently switch a run to pay-per-token billing.

Flags change between CLI versions. If a runner breaks, fix the command here and
note the CLI version in the PR.
"""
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
    "claude": {
        "provider": "anthropic",
        "cmd": lambda prompt, model: ["claude", "-p", prompt, "--output-format", "json",
                                      "--dangerously-skip-permissions", "--model", model],
    },
    "codex": {
        "provider": "openai",
        "cmd": lambda prompt, model: ["codex", "exec", "--json", "--full-auto",
                                      "--skip-git-repo-check", "-m", model, prompt],
    },
    "gemini": {
        "provider": "google",
        "cmd": lambda prompt, model: ["gemini", "-p", prompt, "--yolo",
                                      "--output-format", "json", "-m", model],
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


def run_agent(runner, prompt, model, workdir, timeout):
    """Returns (status, output_tail). status: complete|crashed|timeout|rate_limited."""
    cmd = RUNNERS[runner]["cmd"]
    if cmd is None:
        return "complete", ""
    try:
        proc = subprocess.run(cmd(prompt, model), cwd=workdir, env=plan_env(), text=True,
                              capture_output=True, timeout=timeout, stdin=subprocess.DEVNULL)
    except subprocess.TimeoutExpired:
        return "timeout", ""
    out = (proc.stdout + proc.stderr)[-4000:]
    if proc.returncode != 0:
        return ("rate_limited" if LIMIT_RE.search(out) else "crashed"), out
    return "complete", out
