# Platformer jump with coyote time and jump buffering

- id: gameplay/platformer-jump
- version: 1
- category: gameplay
- subject: agent
- grading: automated (hidden unittest suite, score = fraction passed)
- reference solution: reference/jump.py

## Task
See [task.md](task.md). This is the exact prompt.

## Starting state
`start/jump.py`: constants and an empty `Player` class.

## Done means
Jump arc, landing, coyote time, jump buffering and variable jump height all
behave as the spec in task.md says, within small tolerances.

## Grading
`tests/test_jump.py`, copied in after the agent finishes. Checks numbers only.
Does not check code quality or whether the jump feels good.

## Notes
A first "feel spec as numbers" eval. It tests that an agent follows a written
tuning spec exactly, which is what cross-provider consistency needs. It does not
test whether the agent can design a good jump.
