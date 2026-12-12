"""Frame check: objective readability problems in a game screenshot.

    python3 -m harness frame shot.ppm [--hud 40] [--json]

Checks what code can judge in a picture, so a UI change has evidence beyond
"looks fine to me":
- **Seams**: a hard line across the background, where one flat colour band
  meets another (a gradient drawn as two rectangles).
- **Status-bar contrast**: every colour drawn on the top `--hud` rows must
  stand out from the bar's own colour by WCAG's 3:1 for interface parts
  (text should reach 4.5:1; colours under it are listed as warnings).

Input: binary PPM (P6), which game engines without image libraries can
write. Not judged: layout taste, art, motion, feel. Those need a person.
"""
import json
from collections import Counter
from pathlib import Path

UI_MIN = 3.0     # WCAG 2.1, 1.4.11 non-text contrast
TEXT_MIN = 4.5   # WCAG 2.1, 1.4.3 text contrast (AA)
MIN_PIXELS = 12  # a colour covering fewer pixels is anti-aliasing noise


def read_ppm(path):
    """(width, height, [(r, g, b), ...]) from a binary P6 PPM, maxval 255."""
    data = Path(path).read_bytes()
    fields, i = [], 0
    while len(fields) < 4:
        while i < len(data) and data[i:i + 1].isspace():
            i += 1
        if data[i:i + 1] == b"#":
            while i < len(data) and data[i:i + 1] != b"\n":
                i += 1
            continue
        j = i
        while j < len(data) and not data[j:j + 1].isspace():
            j += 1
        fields.append(data[i:j])
        i = j
    if fields[0] != b"P6" or fields[3] != b"255":
        raise ValueError(f"{path}: only binary PPM (P6, maxval 255) is read")
    w, h = int(fields[1]), int(fields[2])
    raw = data[i + 1:i + 1 + w * h * 3]
    if len(raw) != w * h * 3:
        raise ValueError(f"{path}: truncated, expected {w}x{h} pixels")
    return w, h, [tuple(raw[k:k + 3]) for k in range(0, len(raw), 3)]


def luminance(c):
    def ch(v):
        v /= 255
        return v / 12.92 if v <= 0.04045 else ((v + 0.055) / 1.055) ** 2.4
    return 0.2126 * ch(c[0]) + 0.7152 * ch(c[1]) + 0.0722 * ch(c[2])


def contrast(a, b):
    la, lb = luminance(a), luminance(b)
    return (max(la, lb) + 0.05) / (min(la, lb) + 0.05)


def hexc(c):
    return "#%02x%02x%02x" % c


def seams(w, h, px, top=0, min_jump=8):
    """Rows where a background band meets another: each row is (90%+) one
    colour, the colour changes, and at least 90% of the pixels that had the
    upper colour have the lower one. A smooth gradient changes by a shade
    per row and is not flagged."""
    out = []
    for y in range(max(top, 0) + 1, h):
        up, down = px[(y - 1) * w:y * w], px[y * w:(y + 1) * w]
        (a, na), = Counter(up).most_common(1)
        (b, nb), = Counter(down).most_common(1)
        if a == b or na < 0.9 * w or nb < 0.9 * w:
            continue
        if max(abs(p - q) for p, q in zip(a, b)) < min_jump:
            continue
        carried = sum(1 for u, d in zip(up, down) if u == a and d == b)
        if carried >= 0.9 * na:
            out.append({"row": y, "above": hexc(a), "below": hexc(b)})
    return out


def bar_colors(w, h, px, hud):
    """(bar colour, [(colour, pixels, ratio)]) for the top `hud` rows. A row
    that is one colour across 98%+ of the width is a border or divider, not
    content on the bar, and is left out."""
    counts = Counter()
    for y in range(min(hud, h)):
        row = px[y * w:(y + 1) * w]
        top = Counter(row).most_common(1)[0]
        if top[1] >= 0.98 * w:
            continue
        counts.update(row)
    if not counts:
        return None, []
    bar = counts.most_common(1)[0][0]
    found = [(c, n, round(contrast(c, bar), 2)) for c, n in counts.items()
             if c != bar and n >= MIN_PIXELS]
    return bar, sorted(found, key=lambda t: t[2])


def check(path, hud=0):
    """A report: {"file", "size", "seams", "bar", "problems", "warnings"}."""
    w, h, px = read_ppm(path)
    report = {"file": str(path), "size": [w, h], "seams": seams(w, h, px, top=hud),
              "problems": [], "warnings": []}
    for s in report["seams"]:
        report["problems"].append(f"hard seam at row {s['row']}: {s['above']} meets {s['below']}")
    if hud > 0:
        bar, found = bar_colors(w, h, px, hud)
        report["bar"] = {"color": hexc(bar) if bar else None, "colors": [
            {"color": hexc(c), "pixels": n, "contrast": r} for c, n, r in found]}
        for c, n, r in found:
            if r < UI_MIN:
                report["problems"].append(
                    f"status bar: {hexc(c)} ({n} px) is {r}:1 on {hexc(bar)}, under {UI_MIN}:1")
            elif r < TEXT_MIN:
                report["warnings"].append(
                    f"status bar: {hexc(c)} ({n} px) is {r}:1; text needs {TEXT_MIN}:1")
    return report


def cmd_frame(a):
    reports = [check(p, a.hud) for p in a.files]
    if a.json:
        print(json.dumps(reports, indent=1))
    else:
        for r in reports:
            status = "FAIL" if r["problems"] else "ok"
            print(f"{status:4}  {r['file']}  {r['size'][0]}x{r['size'][1]}")
            for p in r["problems"]:
                print(f"      problem: {p}")
            for wn in r["warnings"]:
                print(f"      warning: {wn}")
    return 1 if any(r["problems"] for r in reports) else 0
