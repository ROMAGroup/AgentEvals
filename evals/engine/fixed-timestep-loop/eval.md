# Fixed-timestep game loop

Grading: hidden integration tests (`tests/gameloop.rs`), score = fraction passed.
Metadata: [eval.toml](eval.toml). Prompt: [task.md](task.md).

Checks update counts per frame, frame-time clamping, render interpolation
alpha and drift over long runs. Does not check code quality.

A core engine building block. Easy for strong models; mostly checks the harness
and spec-following.

v2: ported from Python to Rust.
