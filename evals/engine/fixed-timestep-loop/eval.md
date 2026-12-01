# Fixed-timestep game loop

- id: engine/fixed-timestep-loop
- version: 1
- category: engine
- subject: agent
- grading: automated (hidden unittest suite, score = fraction passed)
- reference solution: reference/gameloop.py

## Task
See [task.md](task.md). This is the exact prompt.

## Starting state
`start/gameloop.py`: empty class and function stubs.

## Done means
Correct number of fixed updates per frame, frame-time clamping, render
interpolation alpha and no drift over long runs.

## Grading
`tests/test_gameloop.py`. Does not check code quality.

## Notes
A core custom-engine building block. Easy for strong models; mostly checks that
the harness and spec-following work.
