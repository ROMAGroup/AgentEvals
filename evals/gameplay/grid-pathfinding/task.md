Implement `find_path` in `src/lib.rs` of this Rust crate, for an enemy AI on a
tile map. No external crates. Keep the existing signature.

- `grid[y]` is a row; byte `x` of that row is a tile: `.` floor (cost 1),
  `~` shallow water (cost 3), `#` wall (impassable). All rows have equal length.
- `start` and `goal` are `(x, y)`.
- Movement is 4-directional. Moving into a tile costs that tile's cost. The
  start tile costs nothing.
- Return `Some(path)` from `start` to `goal` inclusive with the minimum total
  cost. Any minimum-cost path is accepted.
- Return `Some(vec![start])` if `start == goal`. Return `None` if the goal
  can't be reached, or if `start` or `goal` is a wall or off the grid.
- Must handle a 200x200 grid in well under 2 seconds in a debug build.

`cargo test` must pass. You may add tests of your own, but they are not graded.
