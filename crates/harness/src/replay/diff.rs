//! What changed between two versions of a file, for somebody who must not
//! miss any of it.
//!
//! Not `git diff`: that follows attributes and settings from outside the
//! two versions, and some of them leave changes out. Here every line that
//! isn't identical, byte for byte, is shown.

/// Unchanged lines shown around a change.
const AROUND: usize = 3;
/// Table size up to which common lines are looked for inside a change.
const CELLS: usize = 16 << 20;

/// The changed parts of a file, in the usual `-`/`+` form with odd bytes and
/// characters spelled out. Empty if nothing changed.
pub fn text(old: &[u8], new: &[u8]) -> String {
    let split = |b: &'_ [u8]| -> Vec<Vec<u8>> {
        b.split_inclusive(|c| *c == b'\n')
            .map(<[u8]>::to_vec)
            .collect()
    };
    let steps = steps(&split(old), &split(new));
    let near = |i: usize| {
        let to = steps.len().min(i + AROUND + 1);
        steps[i.saturating_sub(AROUND)..to]
            .iter()
            .any(|(mark, _)| *mark != ' ')
    };
    let (mut out, mut a, mut b, mut shown) = (String::new(), 1, 1, false);
    for (i, (mark, line)) in steps.iter().enumerate() {
        if near(i) {
            if !shown {
                out += &format!("@@ old line {a}, new line {b} @@\n");
            }
            let whole = line.ends_with(b"\n");
            let body = line.strip_suffix(b"\n").unwrap_or(line);
            out += &format!("{mark}{}\n", spelled_out(body));
            if !whole {
                out += "\\ no line end\n";
            }
        }
        shown = near(i);
        a += usize::from(*mark != '+');
        b += usize::from(*mark != '-');
    }
    out
}

/// Both versions as one list of lines: kept (' '), removed or added.
fn steps(old: &[Vec<u8>], new: &[Vec<u8>]) -> Vec<(char, Vec<u8>)> {
    let head = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let (a, b) = (&old[head..], &new[head..]);
    let ends = a.iter().rev().zip(b.iter().rev());
    let tail = ends.take_while(|(a, b)| a == b).count();
    let (a, b) = (&a[..a.len() - tail], &b[..b.len() - tail]);
    let mark = |m: char, lines: &[Vec<u8>]| -> Vec<(char, Vec<u8>)> {
        lines.iter().map(|l| (m, l.clone())).collect()
    };
    let mut out = mark(' ', &old[..head]);
    let (mut i, mut j) = (0, 0);
    let wide = b.len() + 1;
    if (a.len() + 1).saturating_mul(wide) <= CELLS {
        // common[i][j]: most lines a[i..] and b[j..] share, in order.
        let mut common = vec![0u32; (a.len() + 1) * wide];
        for i in (0..a.len()).rev() {
            for j in (0..b.len()).rev() {
                common[i * wide + j] = if a[i] == b[j] {
                    common[(i + 1) * wide + j + 1] + 1
                } else {
                    common[(i + 1) * wide + j].max(common[i * wide + j + 1])
                };
            }
        }
        while i < a.len() && j < b.len() {
            if a[i] == b[j] {
                out.push((' ', a[i].clone()));
                (i, j) = (i + 1, j + 1);
            } else if common[(i + 1) * wide + j] >= common[i * wide + j + 1] {
                out.push(('-', a[i].clone()));
                i += 1;
            } else {
                out.push(('+', b[j].clone()));
                j += 1;
            }
        }
    }
    out.extend(mark('-', &a[i..]));
    out.extend(mark('+', &b[j..]));
    out.extend(mark(' ', &old[old.len() - tail..]));
    out
}

/// Text with everything but plain characters as `\u{..}` and stray bytes as
/// `\x..`: a lone carriage return or a look-alike letter can make code look
/// like something else.
pub fn spelled_out(bytes: &[u8]) -> String {
    let mut out = String::new();
    for part in bytes.utf8_chunks() {
        for c in part.valid().chars() {
            if matches!(c, '\n' | '\t' | ' '..='~') {
                out.push(c);
            } else {
                out.extend(c.escape_unicode());
            }
        }
        for b in part.invalid() {
            out += &format!("\\x{b:02x}");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_are_shown_with_their_surroundings() {
        let old: String = (1..=20).map(|n| format!("line {n}\n")).collect();
        let new = old
            .replace("line 5\n", "line five\n")
            .replace("line 18\n", "");
        let want = "@@ old line 2, new line 2 @@\n line 2\n line 3\n line 4\n-line 5\n+line five\n \
                    line 6\n line 7\n line 8\n@@ old line 15, new line 15 @@\n line 15\n line 16\n \
                    line 17\n-line 18\n line 19\n line 20\n";
        assert_eq!(text(old.as_bytes(), new.as_bytes()), want);
        assert_eq!(text(b"a\n", b"a\n"), "");
        assert_eq!(
            text(b"", b"a"),
            "@@ old line 1, new line 1 @@\n+a\n\\ no line end\n"
        );
        assert_eq!(
            text(b"a", b"a\n"),
            "@@ old line 1, new line 1 @@\n-a\n\\ no line end\n+a\n"
        );
    }

    /// The removed and kept lines are the old file, the added and kept ones
    /// the new file: nothing can be missing from what is shown.
    #[test]
    fn no_line_is_ever_lost() {
        let mut seed = 7u64;
        let mut next = |n: u64| {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) % n
        };
        for _ in 0..500 {
            let mut lines = |n: u64| -> Vec<Vec<u8>> {
                (0..next(n)).map(|_| vec![b'a' + next(4) as u8]).collect()
            };
            let (old, new) = (lines(12), lines(12));
            let all = steps(&old, &new);
            let without = |m: char| -> Vec<Vec<u8>> {
                let kept = all.iter().filter(|(mark, _)| *mark != m);
                kept.map(|(_, l)| l.clone()).collect()
            };
            assert_eq!((without('+'), without('-')), (old, new));
        }
        // Too big to compare line by line: all of it is shown.
        let many = |c: u8| vec![vec![c]; 5000];
        assert_eq!(steps(&many(1), &many(2)).len(), 10_000);
    }

    #[test]
    fn odd_characters_and_bytes_are_spelled_out() {
        assert_eq!(spelled_out(b"a\tb"), "a\tb");
        assert_eq!(spelled_out(b"# x\rexit()"), "# x\\u{d}exit()");
        assert_eq!(
            spelled_out("\u{1d4ee}\u{202e}\0".as_bytes()),
            "\\u{1d4ee}\\u{202e}\\u{0}"
        );
        assert_eq!(spelled_out(b"\xe9 \xff"), "\\xe9 \\xff");
        assert_ne!(text(b"\xe9\n", b"\xe8\n"), "");
    }
}
