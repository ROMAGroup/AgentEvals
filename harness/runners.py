"""How each provider's CLI is invoked.

Runners use the CLI's own sign-in (your subscription plan), never an API key.
API-key environment variables are stripped before launch so a stray key can't
silently switch a run to pay-per-token billing.

Flags change between CLI versions. If a runner breaks, fix the command here and
note the CLI version in the PR.
"""
import os
import shutil

# Env vars that would make a CLI bill an API key instead of the signed-in plan.
API_KEY_VARS = [
    "ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN",
    "OPENAI_API_KEY", "CODEX_API_KEY",
    "GEMINI_API_KEY", "GOOGLE_API_KEY", "GOOGLE_GENAI_USE_VERTEXAI",
]

RUNNERS = {
    "claude": {
        "provider": "anthropic",
        "binary": "claude",
        "cmd": lambda prompt, model: ["claude", "-p", prompt,
                                      "--output-format", "json",
                                      "--dangerously-skip-permissions"]
                                     + (["--model", model] if model else []),
    },
    "codex": {
        "provider": "openai",
        "binary": "codex",
        "cmd": lambda prompt, model: ["codex", "exec", "--json", "--full-auto",
                                      "--skip-git-repo-check"]
                                     + (["-m", model] if model else []) + [prompt],
    },
    "gemini": {
        "provider": "google",
        "binary": "gemini",
        "cmd": lambda prompt, model: ["gemini", "-p", prompt, "--yolo",
                                      "--output-format", "json"]
                                     + (["-m", model] if model else []),
    },
    # Not agents. Used to check that a grader can pass and can fail.
    "reference": {"provider": "none", "binary": None, "cmd": None},
    "empty": {"provider": "none", "binary": None, "cmd": None},
}


def plan_env():
    """Current environment with API keys removed, so the CLI uses its plan login."""
    env = dict(os.environ)
    for var in API_KEY_VARS:
        env.pop(var, None)
    return env


def check_available(name):
    binary = RUNNERS[name]["binary"]
    if binary and shutil.which(binary) is None:
        raise SystemExit(f"{binary} not found on PATH. Install it and sign in "
                         f"with your plan first.")
