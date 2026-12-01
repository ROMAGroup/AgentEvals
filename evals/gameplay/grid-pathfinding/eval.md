# Weighted grid pathfinding

- id: gameplay/grid-pathfinding
- version: 1
- category: gameplay
- subject: agent
- grading: automated (hidden unittest suite, score = fraction passed)
- reference solution: reference/pathfind.py

## Task
See [task.md](task.md). This is the exact prompt.

## Starting state
`start/pathfind.py`: an empty `find_path` stub.

## Done means
Returns a valid, minimum-cost path, or None when none exists, and handles a
200x200 grid in under 2 seconds.

## Grading
`tests/test_pathfind.py`. Checks validity, optimal cost against a brute-force
Dijkstra, edge cases and a time limit. Does not check code quality.

## Notes
Well-known problem, so models have seen many solutions. Useful as a floor and a
harness sanity check, weak at telling strong models apart.
