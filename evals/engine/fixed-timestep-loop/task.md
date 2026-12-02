Implement a fixed-timestep game loop core in `src/lib.rs` of this Rust crate.
No external crates. Keep the existing public names and signatures.

`FixedStepLoop::new(step_dt, max_frame_time)`.

`advance(&mut self, frame_time, update)`:
- Return `Err(NegativeFrameTime)` if `frame_time < 0`, without changing state.
- Clamp `frame_time` to at most `max_frame_time` (prevents the "spiral of
  death"), add it to an internal accumulator, then call `update(step_dt)` once
  for every whole `step_dt` in the accumulator, removing each one.
- Return `Ok(alpha)`: leftover accumulator divided by `step_dt`, in `[0, 1)`.

`steps(&self)`: total number of `update` calls so far.

`lerp(a, b, t)` and `lerp2(a, b, t)`: linear interpolation of a number and of
an `(x, y)` pair.

Over many frames the total number of steps must not drift: after frames
summing to T seconds (no clamping), `steps()` must be within 1 of `T / step_dt`.

`cargo test` must pass. You may add tests of your own, but they are not graded.
