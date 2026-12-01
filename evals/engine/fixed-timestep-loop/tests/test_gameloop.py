import random
import unittest

from gameloop import FixedStepLoop, interpolate

STEP = 1 / 60


class Counter:
    def __init__(self):
        self.calls = []

    def __call__(self, dt):
        self.calls.append(dt)


class TestLoop(unittest.TestCase):
    def test_two_steps_at_30fps(self):
        loop, c = FixedStepLoop(STEP), Counter()
        loop.advance(1 / 30 + 1e-9, c)
        self.assertEqual(len(c.calls), 2)
        self.assertTrue(all(dt == STEP for dt in c.calls))

    def test_accumulates_partial_frames(self):
        loop, c = FixedStepLoop(STEP), Counter()
        loop.advance(STEP * 0.6, c)
        self.assertEqual(len(c.calls), 0)
        loop.advance(STEP * 0.6, c)
        self.assertEqual(len(c.calls), 1)

    def test_alpha(self):
        loop = FixedStepLoop(STEP)
        alpha = loop.advance(STEP * 2.25, Counter())
        self.assertAlmostEqual(alpha, 0.25, places=6)
        self.assertEqual(loop.steps, 2)

    def test_alpha_range(self):
        rng = random.Random(7)
        loop = FixedStepLoop(STEP)
        for _ in range(500):
            a = loop.advance(rng.uniform(0, 0.05), Counter())
            self.assertGreaterEqual(a, 0.0)
            self.assertLess(a, 1.0)

    def test_clamps_long_frames(self):
        loop, c = FixedStepLoop(STEP, max_frame_time=0.25), Counter()
        loop.advance(5.0, c)
        self.assertIn(len(c.calls), (14, 15))

    def test_negative_frame_time(self):
        with self.assertRaises(ValueError):
            FixedStepLoop(STEP).advance(-0.01, Counter())

    def test_no_drift(self):
        rng = random.Random(42)
        loop = FixedStepLoop(STEP)
        total = 0.0
        for _ in range(20000):
            ft = rng.uniform(0.001, 0.04)
            total += ft
            loop.advance(ft, Counter())
        self.assertLessEqual(abs(loop.steps - total / STEP), 1)

    def test_steps_counter(self):
        loop, c = FixedStepLoop(STEP), Counter()
        for _ in range(10):
            loop.advance(STEP * 1.5, c)
        self.assertEqual(loop.steps, len(c.calls))

    def test_interpolate_number(self):
        self.assertAlmostEqual(interpolate(10.0, 20.0, 0.25), 12.5)

    def test_interpolate_tuple(self):
        got = interpolate((0.0, 10.0), (10.0, 20.0), 0.5)
        self.assertIsInstance(got, tuple)
        self.assertEqual(got, (5.0, 15.0))


if __name__ == "__main__":
    unittest.main()
