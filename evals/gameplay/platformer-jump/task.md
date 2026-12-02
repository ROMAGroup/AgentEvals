Implement the vertical jump logic for a 2D platformer in `src/lib.rs` of this
Rust crate. No external crates. Keep the existing public names and signatures.

Keep the constants as given. Implement:

- `Player::new()`: `y = 0`, `vy = 0`, grounded, coyote timer at `COYOTE_TIME`,
  buffer timer at 0.
- `Player::airborne(y)`: at height `y`, `vy = 0`, not grounded, both timers 0.
- `Player::update(&mut self, dt, jump_pressed, jump_held, ground_y)`:
  - `dt`: seconds since the last update.
  - `jump_pressed`: true only on the frame the jump button went down.
  - `jump_held`: true while the jump button is held.
  - `ground_y`: `Some(height)` of the ground under the player, or `None` if
    there is no ground (the player walked off a ledge).

Each update runs these steps in order:
1. If `jump_pressed`, set the buffer timer to `JUMP_BUFFER`.
2. The player can jump if grounded, or if the coyote timer is above 0.
3. If the buffer timer is above 0 and the player can jump: set `vy` to
   `JUMP_VELOCITY`, grounded to false, and both timers to 0.
4. Variable height: if `jump_held` is false and `vy > JUMP_CUT_VELOCITY`, set
   `vy` to `JUMP_CUT_VELOCITY`.
5. Semi-implicit Euler: `vy += GRAVITY * dt`, then `y += vy * dt`.
6. If `ground_y` is `Some(g)` and `y <= g`: set `y = g`, `vy = 0`, grounded
   true, coyote timer to `COYOTE_TIME`. Otherwise grounded is false.
7. Decrease the buffer timer by `dt`, never below 0. If not grounded, decrease
   the coyote timer by `dt`, never below 0.

`cargo test` must pass. You may add tests of your own, but they are not graded.
