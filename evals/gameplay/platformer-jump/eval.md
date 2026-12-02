# Platformer jump with coyote time and jump buffering

Grading: hidden integration tests (`tests/jump.rs`), score = fraction passed.
Metadata: [eval.toml](eval.toml). Prompt: [task.md](task.md).

Checks the jump arc, landing, coyote time, jump buffering and variable jump
height against a numeric spec. Does not check code quality or whether the jump
feels good.

Why it exists: tests whether an agent follows a written feel spec exactly,
which is what cross-provider consistency needs. It does not test whether the
agent can design a good jump.

v2: ported from Python to Rust.
