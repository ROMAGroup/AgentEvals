# Weighted grid pathfinding

Grading: hidden integration tests (`tests/pathfind.rs`), score = fraction passed.
Metadata: [eval.toml](eval.toml). Prompt: [task.md](task.md).

Checks path validity, optimal cost against a plain Dijkstra, edge cases and a
time limit on a 200x200 grid. Does not check code quality.

Well-known problem, so strong models have seen many solutions. Useful as a
floor and a harness check, weak at telling top models apart.

v2: ported from Python to Rust.
