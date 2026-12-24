# AgentEvals

Benchmarks for how well AI agents make video games, part of
[ROMA](https://github.com/ROMAGroup/About).

It is meant to answer three questions:
1. How good is a given agent, multi-agent workflow or skill at game-making
   tasks?
2. How do models from different providers compare on the same tasks?
3. When several providers work on the same game, what keeps the output
   consistent in quality and feel?

**Status:** working first version. A harness drives Claude Code, Codex CLI and
Gemini CLI on your existing subscription plans (no API keys). Three Rust evals
are graded by hidden tests, with cheating detection and regression checks. No
real agent results recorded yet.
Read [docs/design.md](docs/design.md) for how it works and its weak spots.

## Quick start
Needs Python 3.11+, Rust through rustup, and whichever CLIs you want to test,
installed and signed in to your plan. CI grades with the Rust version in
`rust-toolchain.toml`; to grade with the same one, make it your default:
`rustup default <version>`.

```sh
python3 -m harness check          # harness tests + grader selftest
python3 -m harness run gameplay/platformer-jump --runner claude --model <exact-model-id> --trials 5 --run-by <you>
python3 -m harness report         # results table
```

**Run agents only inside a VM, container or separate user account.** They run
with permission prompts off and can touch anything your account can.

## Layout
- `harness/`: run loop, graders, cheating detection, results tools, runners.
- `evals/`: one folder per eval. Start from `evals/_template/`.
- `replays/`: ROMA's own fixed bugs as graded agent tests
  ([docs/replays.md](docs/replays.md)).
- `results/`: one JSON record per run, append-only.
- `docs/design.md`: how the system works and why.
- `AGENTS.md`: instructions for AI agents working in this repo. `CLAUDE.md`
  and `GEMINI.md` import it.

## License
BSD 2-Clause. See [LICENSE](LICENSE).
