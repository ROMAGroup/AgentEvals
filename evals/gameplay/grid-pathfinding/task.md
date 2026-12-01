Implement `find_path(grid, start, goal)` in `pathfind.py` for an enemy AI on a
tile map. Pure Python 3, standard library only. Do not rename the function.

- `grid` is a list of equal-length strings. `grid[y][x]` is a tile:
  `.` floor (cost 1), `~` shallow water (cost 3), `#` wall (impassable).
- `start` and `goal` are `(x, y)` tuples.
- Movement is 4-directional. Moving into a tile costs that tile's cost. The
  start tile costs nothing.
- Return a list of `(x, y)` tuples from `start` to `goal` inclusive with the
  minimum total cost. Any minimum-cost path is accepted.
- Return `[start]` if `start == goal`. Return `None` if the goal can't be
  reached, or if `start` or `goal` is a wall or off the grid.
- Must handle a 200x200 grid in well under 2 seconds.

You may add tests of your own, but they will not be graded.
