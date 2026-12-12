"""Frame check on synthetic screenshots: it must flag a seam and low
contrast, and must not flag a gradient, terrain or a divider line."""
import tempfile
import unittest
from pathlib import Path

from harness import frames

W, H = 64, 40
BAR, SKY, SKY2, DIRT = (10, 10, 20), (18, 20, 38), (26, 24, 52), (132, 88, 52)


def ppm(rows, comment=False):
    d = Path(tempfile.mkdtemp()) / "f.ppm"
    head = f"P6\n{'# made in a test' + chr(10) if comment else ''}{W} {H}\n255\n".encode()
    d.write_bytes(head + bytes(v for row in rows for px in row for v in px))
    return d


def frame(sky=lambda y: SKY, hud=8, bar_items=(), terrain_from=None, divider=None):
    rows = []
    for y in range(H):
        if y < hud:
            row = [BAR] * W
            if divider and y == hud - 1:
                row = [divider] * W
            for (color, x0, x1, y0, y1) in bar_items:
                if y0 <= y < y1:
                    row[x0:x1] = [color] * (x1 - x0)
        else:
            row = [sky(y)] * W
            if terrain_from is not None and y >= terrain_from:
                row[8:56] = [DIRT] * 48  # 75% of the width
        rows.append(row)
    return rows


class TestSeams(unittest.TestCase):
    def test_two_flat_bands_are_a_seam(self):
        r = frames.check(ppm(frame(sky=lambda y: SKY if y < 24 else SKY2)), hud=8)
        self.assertEqual([s["row"] for s in r["seams"]], [24])
        self.assertTrue(r["problems"])

    def test_a_gradient_is_not(self):
        grad = lambda y: (18 + (y - 8) // 4, 20, 38 + (y - 8) // 3)
        self.assertEqual(frames.check(ppm(frame(sky=grad)), hud=8)["seams"], [])

    def test_terrain_and_the_bar_edge_are_not(self):
        r = frames.check(ppm(frame(terrain_from=30)), hud=8)
        self.assertEqual(r["seams"], [], "terrain covers part of a row; the bar is above --hud")


class TestBarContrast(unittest.TestCase):
    def test_low_contrast_item_is_a_problem_and_mid_is_a_warning(self):
        rows = frame(bar_items=[((40, 40, 60), 2, 10, 2, 6),      # ~1.8:1
                                ((100, 100, 128), 20, 30, 2, 6),   # ~3.5:1
                                ((236, 236, 240), 40, 50, 2, 6)])  # text, ~17:1
        r = frames.check(ppm(rows), hud=8)
        self.assertEqual(len(r["problems"]), 1, r)
        self.assertIn("#28283c", r["problems"][0])
        self.assertEqual(len(r["warnings"]), 1)
        self.assertEqual(r["bar"]["color"], "#0a0a14")

    def test_a_divider_line_is_not_bar_content(self):
        r = frames.check(ppm(frame(divider=(44, 44, 70))), hud=8)
        self.assertEqual(r["problems"], [])

    def test_tiny_specks_are_ignored(self):
        r = frames.check(ppm(frame(bar_items=[((30, 30, 40), 2, 4, 2, 4)])), hud=8)
        self.assertEqual(r["problems"], [], "4 px is anti-aliasing noise")

    def test_known_contrast_values(self):
        self.assertAlmostEqual(frames.contrast((0, 0, 0), (255, 255, 255)), 21.0, places=2)
        self.assertAlmostEqual(frames.contrast((118, 118, 118), (255, 255, 255)), 4.54, places=2)


class TestReadPpm(unittest.TestCase):
    def test_comments_are_skipped(self):
        w, h, px = frames.read_ppm(ppm(frame(), comment=True))
        self.assertEqual((w, h, len(px)), (W, H, W * H))

    def test_other_formats_are_refused(self):
        p = Path(tempfile.mkdtemp()) / "x.ppm"
        p.write_bytes(b"P3\n1 1\n255\n0 0 0\n")
        with self.assertRaises(ValueError):
            frames.read_ppm(p)
        p.write_bytes(b"P6\n4 4\n255\n\x00\x00")
        with self.assertRaises(ValueError):
            frames.read_ppm(p)


if __name__ == "__main__":
    unittest.main()
