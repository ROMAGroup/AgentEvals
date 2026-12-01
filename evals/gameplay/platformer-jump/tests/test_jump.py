import unittest

import jump
from jump import Player

DT = 1 / 60


def simulate(frames, presses=(), held=lambda f: False, ground=lambda f: 0.0, p=None):
    p = p or Player()
    ys = []
    for f in range(frames):
        p.update(DT, f in presses, held(f), ground(f))
        ys.append(p.y)
    return p, ys


class TestJump(unittest.TestCase):
    def test_constants_unchanged(self):
        self.assertEqual((jump.GRAVITY, jump.JUMP_VELOCITY, jump.JUMP_CUT_VELOCITY,
                          jump.COYOTE_TIME, jump.JUMP_BUFFER), (-30.0, 12.0, 6.0, 0.1, 0.1))

    def test_initial_state(self):
        p = Player()
        self.assertEqual((p.y, p.vy, p.grounded), (0.0, 0.0, True))

    def test_standing_still_stays_on_ground(self):
        p, ys = simulate(120)
        self.assertTrue(p.grounded)
        self.assertTrue(all(y == 0.0 for y in ys))

    def test_full_jump_apex(self):
        _, ys = simulate(120, presses={0}, held=lambda f: True)
        self.assertAlmostEqual(max(ys), 2.3, delta=0.1)

    def test_full_jump_lands_on_time(self):
        p, ys = simulate(120, presses={0}, held=lambda f: True)
        land = next(i for i in range(1, len(ys)) if ys[i] == 0.0)
        self.assertTrue(45 <= land <= 47, land)
        self.assertTrue(p.grounded)

    def test_tap_jump_is_lower(self):
        _, full = simulate(120, presses={0}, held=lambda f: True)
        _, tap = simulate(120, presses={0}, held=lambda f: f < 3)
        self.assertLess(max(tap), max(full) * 0.6)
        self.assertGreater(max(tap), 0.5)

    def test_no_double_jump(self):
        _, ys = simulate(120, presses={0, 20}, held=lambda f: True)
        _, single = simulate(120, presses={0}, held=lambda f: True)
        self.assertEqual(ys, single)

    def test_coyote_jump_allowed(self):
        p, _ = simulate(5, ground=lambda f: None if f >= 1 else 0.0)
        p.update(DT, True, True, None)
        self.assertGreater(p.vy, 10)

    def test_coyote_expires(self):
        p, _ = simulate(10, ground=lambda f: None if f >= 1 else 0.0)
        p.update(DT, True, True, None)
        self.assertLess(p.vy, 0)

    def test_jump_buffer_on_landing(self):
        # Fall from height; press jump 4 frames before landing.
        p = Player()
        p.y, p.grounded, p.coyote = 1.0, False, 0.0
        frames = []
        for f in range(60):
            p.update(DT, False, True, 0.0)
            frames.append(p.y)
            if p.grounded:
                break
        land_frame = len(frames)
        p2 = Player()
        p2.y, p2.grounded, p2.coyote = 1.0, False, 0.0
        jumped = False
        for f in range(land_frame + 3):
            p2.update(DT, f == land_frame - 4, True, 0.0)
            if p2.vy > 10:
                jumped = True
        self.assertTrue(jumped)

    def test_buffer_expires(self):
        p = Player()
        p.y, p.grounded, p.coyote = 3.0, False, 0.0
        f = 0
        while True:
            p.update(DT, f == 5, True, 0.0)
            f += 1
            if p.grounded:
                break
        for _ in range(5):
            p.update(DT, False, True, 0.0)
        self.assertTrue(p.grounded)
        self.assertEqual(p.y, 0.0)

    def test_lands_on_raised_ground(self):
        p, _ = simulate(120, presses={0}, held=lambda f: True,
                        ground=lambda f: 1.0 if f > 30 else 0.0)
        self.assertEqual(p.y, 1.0)
        self.assertTrue(p.grounded)


if __name__ == "__main__":
    unittest.main()
