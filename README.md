# AgentEvals

Benchmarks for how well AI agents make video games, part of
[ROMA](https://github.com/ROMAGroup/About).

It is meant to answer three questions:
1. How good is a given agent, multi-agent workflow or skill at game-making
   tasks?
2. How do models from different providers compare on the same tasks?
3. When several providers work on the same game, what keeps the output
   consistent in quality and feel?

**Status:** skeleton. No harness, evals or results yet.
Read [docs/design.md](docs/design.md) for the plan and its known weak spots.

## Layout
- `evals/`: one folder per eval. Start from `evals/_template/`.
- `results/`: one JSON record per run, append-only.
- `docs/design.md`: how the system works and why.
- `AGENTS.md`: instructions for AI agents working in this repo. `CLAUDE.md`
  and `GEMINI.md` import it.

## License
BSD 2-Clause. See [LICENSE](LICENSE).
