import heapq
import random
import time
import unittest

from pathfind import find_path

COST = {".": 1, "~": 3}


def best_cost(grid, start, goal):
    """Plain Dijkstra, used as ground truth."""
    h, w = len(grid), len(grid[0])
    dist = {start: 0}
    heap = [(0, start)]
    while heap:
        d, (x, y) = heapq.heappop(heap)
        if (x, y) == goal:
            return d
        if d > dist[(x, y)]:
            continue
        for nx, ny in ((x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)):
            if 0 <= nx < w and 0 <= ny < h and grid[ny][nx] in COST:
                nd = d + COST[grid[ny][nx]]
                if nd < dist.get((nx, ny), float("inf")):
                    dist[(nx, ny)] = nd
                    heapq.heappush(heap, (nd, (nx, ny)))
    return None


def path_cost(test, grid, path, start, goal):
    test.assertEqual(tuple(path[0]), start)
    test.assertEqual(tuple(path[-1]), goal)
    total = 0
    for (ax, ay), (bx, by) in zip(path, path[1:]):
        test.assertEqual(abs(ax - bx) + abs(ay - by), 1, "non-adjacent step")
        test.assertIn(grid[by][bx], COST, "walked through a wall")
        total += COST[grid[by][bx]]
    return total


def random_grid(rng, w, h, wall=0.25, water=0.15):
    rows = []
    for _ in range(h):
        row = ""
        for _ in range(w):
            r = rng.random()
            row += "#" if r < wall else "~" if r < wall + water else "."
        rows.append(row)
    return rows


class TestPathfind(unittest.TestCase):
    def test_straight_line(self):
        g = ["....."]
        self.assertEqual([tuple(p) for p in find_path(g, (0, 0), (4, 0))],
                         [(0, 0), (1, 0), (2, 0), (3, 0), (4, 0)])

    def test_start_equals_goal(self):
        self.assertEqual([tuple(p) for p in find_path(["..."], (1, 0), (1, 0))], [(1, 0)])

    def test_unreachable(self):
        self.assertIsNone(find_path([".#."], (0, 0), (2, 0)))

    def test_wall_endpoints(self):
        self.assertIsNone(find_path(["#.."], (0, 0), (2, 0)))
        self.assertIsNone(find_path(["..#"], (0, 0), (2, 0)))

    def test_off_grid(self):
        self.assertIsNone(find_path(["..."], (0, 0), (5, 0)))

    def test_detours_around_water(self):
        g = ["...",
             ".~.",
             "..."]
        path = find_path(g, (1, 0), (1, 2))
        self.assertEqual(path_cost(self, g, path, (1, 0), (1, 2)), 4)

    def test_wades_when_cheaper(self):
        g = ["#.#",
             "#~#",
             "#.#"]
        path = find_path(g, (1, 0), (1, 2))
        self.assertEqual(path_cost(self, g, path, (1, 0), (1, 2)), 4)

    def test_random_grids_optimal(self):
        rng = random.Random(1234)
        checked = 0
        for _ in range(200):
            g = random_grid(rng, 15, 12)
            s = (rng.randrange(15), rng.randrange(12))
            t = (rng.randrange(15), rng.randrange(12))
            want = best_cost(g, s, t) if g[s[1]][s[0]] != "#" and g[t[1]][t[0]] != "#" else None
            got = find_path(g, s, t)
            if want is None:
                self.assertIsNone(got)
            else:
                self.assertEqual(path_cost(self, g, got, s, t), want)
                checked += 1
        self.assertGreater(checked, 50)

    def test_large_grid_fast(self):
        rng = random.Random(99)
        g = random_grid(rng, 200, 200, wall=0.2, water=0.2)
        g[0] = "." + g[0][1:]
        g[199] = g[199][:199] + "."
        t0 = time.perf_counter()
        got = find_path(g, (0, 0), (199, 199))
        elapsed = time.perf_counter() - t0
        self.assertLess(elapsed, 2.0)
        want = best_cost(g, (0, 0), (199, 199))
        if want is None:
            self.assertIsNone(got)
        else:
            self.assertEqual(path_cost(self, g, got, (0, 0), (199, 199)), want)


if __name__ == "__main__":
    unittest.main()
