Implement a fixed-timestep game loop core in `gameloop.py`. Pure Python 3,
standard library only. Do not rename anything that already exists.

`FixedStepLoop(step_dt, max_frame_time=0.25)`:
- `advance(frame_time, update)`: clamp `frame_time` to at most
  `max_frame_time` (prevents the "spiral of death"), add it to an internal
  accumulator, then call `update(step_dt)` once for every whole `step_dt` in
  the accumulator, removing each one. Return the render interpolation alpha:
  leftover accumulator divided by `step_dt`, in `[0, 1)`.
- `steps`: total number of `update` calls so far.
- Negative `frame_time` raises `ValueError`.

`interpolate(prev, curr, alpha)`: linear interpolation between two numbers, or
element-wise between two equal-length tuples (return a tuple).

Over many frames the total number of steps must not drift: after frames
summing to T seconds (no clamping), `steps` must be within 1 of `T / step_dt`.

You may add tests of your own, but they will not be graded.
