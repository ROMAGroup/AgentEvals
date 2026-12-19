//! Python's `fnmatch.fnmatch` on Linux: case-sensitive, `*` and `?` match
//! `/` too, `[seq]` and `[!seq]` are character sets with ranges, and a `[`
//! with no closing `]` is a literal. Built the way `fnmatch.translate` builds
//! its regular expression.

use regex::Regex;

/// A compiled shell pattern.
pub struct Pattern(Regex);

impl Pattern {
    pub fn new(pat: &str) -> Pattern {
        let re = format!(r"(?s)\A{}\z", translate(pat));
        // Every piece is escaped or a fixed construct, so this compiles.
        Pattern(Regex::new(&re).expect("fnmatch pattern compiles"))
    }

    pub fn is_match(&self, name: &str) -> bool {
        self.0.is_match(name)
    }
}

/// True if `name` matches any of `pats` (Python's `_match` in integrity.py).
pub fn any(name: &str, pats: &[Pattern]) -> bool {
    pats.iter().any(|p| p.is_match(name))
}

pub fn compile(pats: &[impl AsRef<str>]) -> Vec<Pattern> {
    pats.iter().map(|p| Pattern::new(p.as_ref())).collect()
}

fn lit(c: char) -> String {
    format!(r"\x{{{:x}}}", c as u32)
}

fn translate(pat: &str) -> String {
    let p: Vec<char> = pat.chars().collect();
    let n = p.len();
    let mut out = String::new();
    let mut i = 0;
    while i < n {
        let c = p[i];
        i += 1;
        match c {
            '*' => {
                // Python folds a run of stars into one.
                while i < n && p[i] == '*' {
                    i += 1;
                }
                out.push_str(".*");
            }
            '?' => out.push('.'),
            '[' => {
                let mut j = i;
                if j < n && p[j] == '!' {
                    j += 1;
                }
                if j < n && p[j] == ']' {
                    j += 1;
                }
                while j < n && p[j] != ']' {
                    j += 1;
                }
                if j >= n {
                    out.push_str(r"\[");
                } else {
                    out.push_str(&set(&p[i..j]));
                    i = j + 1;
                }
            }
            c => out.push_str(&lit(c)),
        }
    }
    out
}

/// The body of `[...]` (without the brackets) as a regex set. Ranges whose
/// end comes before their start are dropped, as Python drops them; a set
/// left empty matches nothing; `[!]` matches any one character.
fn set(body: &[char]) -> String {
    let (neg, body) = match body.first() {
        Some('!') => (true, &body[1..]),
        _ => (false, body),
    };
    if neg && body.is_empty() {
        return ".".into();
    }
    let mut items = Vec::new();
    let mut k = 0;
    while k < body.len() {
        if k + 2 < body.len() && body[k + 1] == '-' {
            let (a, b) = (body[k], body[k + 2]);
            if a <= b {
                items.push(format!("{}-{}", lit(a), lit(b)));
            }
            k += 3;
        } else {
            items.push(lit(body[k]));
            k += 1;
        }
    }
    if items.is_empty() {
        // Python: an empty set never matches; a negated empty one matches
        // any character.
        return if neg {
            ".".into()
        } else {
            "[^\\x{0}-\\x{10ffff}]".into()
        };
    }
    format!("[{}{}]", if neg { "^" } else { "" }, items.concat())
}

#[cfg(test)]
mod tests {
    use super::Pattern;

    fn m(p: &str, s: &str) -> bool {
        Pattern::new(p).is_match(s)
    }

    #[test]
    fn matches_like_python_fnmatch() {
        // Cases checked against Python 3.13's fnmatch.fnmatch.
        assert!(m("src/*", "src/lib.rs"));
        assert!(m("src/*", "src/a/b.rs"));
        assert!(!m("src/*", "Src/lib.rs"));
        assert!(m("*/__pycache__/*", "a/__pycache__/x.pyc"));
        assert!(!m("*/__pycache__/*", "__pycache__/x.pyc"));
        assert!(m("rust-toolchain*", "rust-toolchain.toml"));
        assert!(m("*.pth", "x.pth"));
        assert!(!m("*.pth", "x.pthx"));
        assert!(m("a?c", "a/c"));
        assert!(m("[ab].rs", "b.rs"));
        assert!(!m("[!ab].rs", "b.rs"));
        assert!(m("[!ab].rs", "c.rs"));
        assert!(m("[a-c]x", "bx"));
        assert!(!m("[c-a]x", "bx"));
        assert!(m("[]]", "]"));
        assert!(m("[!]]", "a"));
        assert!(m("[", "["));
        assert!(m("a[b", "a[b"));
        assert!(m("[!]", "[!]"));
        assert!(!m("[!]", "!"));
        assert!(m("x.y", "x.y"));
        assert!(!m("x.y", "xzy"));
        assert!(m("a\\b", "a\\b"));
        assert!(m("*", "line\nbreak"));
        assert!(m("é*", "été"));
        assert!(m("[^]x", "^x"));
    }
}
