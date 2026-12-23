//! The few Python value rules the report needs to match byte for byte:
//! `str()`, `==`, `<`, truthiness and `sum()` of JSON scalars.

use serde_json::Value;
use std::cmp::Ordering;

/// A JSON scalar as Python sees it after `json.loads`.
#[derive(Clone, Debug)]
pub enum PyVal {
    None,
    Bool(bool),
    Int(i128),
    Float(f64),
    Str(String),
}

impl PyVal {
    /// A JSON value used as part of a dict key. Lists and objects are
    /// unhashable in Python, so they are an error, as there.
    pub fn from_json(v: &Value) -> Result<PyVal, String> {
        Ok(match v {
            Value::Null => PyVal::None,
            Value::Bool(b) => PyVal::Bool(*b),
            Value::Number(n) => number(n),
            Value::String(s) => PyVal::Str(s.clone()),
            Value::Array(_) => return Err("unhashable type: 'list'".into()),
            Value::Object(_) => return Err("unhashable type: 'dict'".into()),
        })
    }

    /// Python's `str()`.
    pub fn display(&self) -> String {
        match self {
            PyVal::None => "None".into(),
            PyVal::Bool(true) => "True".into(),
            PyVal::Bool(false) => "False".into(),
            PyVal::Int(i) => i.to_string(),
            PyVal::Float(f) => float_repr(*f),
            PyVal::Str(s) => s.clone(),
        }
    }

    fn as_number(&self) -> Option<Num> {
        match self {
            PyVal::Bool(b) => Some(Num::Int(*b as i128)),
            PyVal::Int(i) => Some(Num::Int(*i)),
            PyVal::Float(f) => Some(Num::Float(*f)),
            _ => None,
        }
    }

    /// Python's `==`: bools, ints and floats compare by value.
    pub fn py_eq(&self, other: &PyVal) -> bool {
        match (self, other) {
            (PyVal::None, PyVal::None) => true,
            (PyVal::Str(a), PyVal::Str(b)) => a == b,
            _ => match (self.as_number(), other.as_number()) {
                (Some(a), Some(b)) => num_cmp(a, b) == Some(Ordering::Equal),
                _ => false,
            },
        }
    }

    /// Python's ordering, or `None` where Python raises `TypeError`.
    pub fn py_cmp(&self, other: &PyVal) -> Option<Ordering> {
        match (self, other) {
            (PyVal::Str(a), PyVal::Str(b)) => Some(a.cmp(b)),
            _ => num_cmp(self.as_number()?, other.as_number()?),
        }
    }
}

/// Python truthiness of any JSON value.
pub fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => match number(n) {
            PyVal::Int(i) => i != 0,
            PyVal::Float(f) => f != 0.0,
            _ => unreachable!(),
        },
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

/// A JSON number as Python's `json` reads it: no `.`, `e` or `E` means an
/// int (so `-0` is 0, not -0.0), anything else a float (`1e400` is inf).
/// serde_json's arbitrary_precision keeps the text so this can tell.
fn number(n: &serde_json::Number) -> PyVal {
    let s = n.as_str();
    if !s.contains(['.', 'e', 'E']) {
        if let Ok(i) = s.parse::<i64>() {
            return PyVal::Int(i as i128);
        }
        if let Ok(u) = s.parse::<u64>() {
            return PyVal::Int(u as i128);
        }
    }
    PyVal::Float(s.parse::<f64>().unwrap_or(f64::NAN))
}

#[derive(Clone, Copy)]
enum Num {
    Int(i128),
    Float(f64),
}

/// Exact comparison of ints and floats, as Python does it.
fn num_cmp(a: Num, b: Num) -> Option<Ordering> {
    match (a, b) {
        (Num::Int(x), Num::Int(y)) => Some(x.cmp(&y)),
        (Num::Float(x), Num::Float(y)) => x.partial_cmp(&y),
        (Num::Int(x), Num::Float(y)) => int_float_cmp(x, y),
        (Num::Float(x), Num::Int(y)) => int_float_cmp(y, x).map(Ordering::reverse),
    }
}

fn int_float_cmp(i: i128, f: f64) -> Option<Ordering> {
    if f.is_nan() {
        return None;
    }
    // Every i128 that JSON can give us is far inside +-2^100.
    if f >= 2f64.powi(100) {
        return Some(Ordering::Less);
    }
    if f <= -(2f64.powi(100)) {
        return Some(Ordering::Greater);
    }
    let fl = f.floor();
    let fi = fl as i128;
    match i.cmp(&fi) {
        Ordering::Equal if f > fl => Some(Ordering::Less),
        o => Some(o),
    }
}

/// Python's `repr(float)`: shortest digits that round-trip, fixed notation
/// for exponents -4..16, otherwise `d.ddde+XX`.
pub fn float_repr(x: f64) -> String {
    if x.is_nan() {
        return "nan".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "inf" } else { "-inf" }.into();
    }
    let sign = if x.is_sign_negative() { "-" } else { "" };
    let sci = format!("{:e}", x.abs());
    let (mant, exp) = sci.split_once('e').expect("{:e} has an exponent");
    let exp: i32 = exp.parse().expect("{:e} exponent is an integer");
    let digits: String = mant.chars().filter(|c| *c != '.').collect();
    let n = digits.len() as i32;
    let body = if (-4..16).contains(&exp) {
        if exp >= 0 {
            if n <= exp + 1 {
                format!("{digits}{}.0", "0".repeat((exp + 1 - n) as usize))
            } else {
                let (a, b) = digits.split_at((exp + 1) as usize);
                format!("{a}.{b}")
            }
        } else {
            format!("0.{}{digits}", "0".repeat((-exp - 1) as usize))
        }
    } else {
        let (a, b) = digits.split_at(1);
        let frac = if b.is_empty() {
            String::new()
        } else {
            format!(".{b}")
        };
        let esign = if exp < 0 { '-' } else { '+' };
        format!("{a}{frac}e{esign}{:02}", exp.abs())
    };
    format!("{sign}{body}")
}

/// Python's built-in `sum()` of JSON numbers, starting from int 0.
/// Returns `None` where Python raises `TypeError` (a non-number).
pub fn py_sum(items: &[&Value]) -> Option<PyNum> {
    let nums: Option<Vec<Num>> = items.iter().map(|v| scalar_num(v)).collect();
    Some(sum_nums(nums?.into_iter()))
}

/// `sum()` of floats.
pub fn py_sum_floats(xs: &[f64]) -> PyNum {
    sum_nums(xs.iter().map(|x| Num::Float(*x)))
}

/// CPython 3.12+ `sum()`: ints (and bools) add exactly; from the first
/// float on, floats use Neumaier compensated summation and ints add
/// without compensation.
fn sum_nums(mut it: impl Iterator<Item = Num>) -> PyNum {
    let mut acc_i: i128 = 0;
    let mut f = loop {
        match it.next() {
            None => return PyNum::Int(acc_i),
            Some(Num::Int(i)) => acc_i += i,
            Some(Num::Float(x)) => break acc_i as f64 + x,
        }
    };
    let mut c = 0.0f64;
    for n in it {
        match n {
            Num::Float(x) => {
                let t = f + x;
                if f.abs() >= x.abs() {
                    c += (f - t) + x;
                } else {
                    c += (x - t) + f;
                }
                f = t;
            }
            Num::Int(i) => f += i as f64,
        }
    }
    if c != 0.0 && c.is_finite() {
        f += c;
    }
    PyNum::Float(f)
}

/// A number as Python would hold it.
#[derive(Clone, Copy, Debug)]
pub enum PyNum {
    Int(i128),
    Float(f64),
}

impl PyNum {
    pub fn as_f64(self) -> f64 {
        match self {
            PyNum::Int(i) => i as f64,
            PyNum::Float(f) => f,
        }
    }
}

fn scalar_num(v: &Value) -> Option<Num> {
    match v {
        Value::Bool(b) => Some(Num::Int(*b as i128)),
        Value::Number(n) => match number(n) {
            PyVal::Int(i) => Some(Num::Int(i)),
            PyVal::Float(f) => Some(Num::Float(f)),
            _ => None,
        },
        _ => None,
    }
}

/// A number's value as f64 (as Python's `int - float` converts it), or
/// `None` for a non-number.
pub fn as_f64(v: &Value) -> Option<f64> {
    scalar_num(v).map(|n| match n {
        Num::Int(i) => i as f64,
        Num::Float(f) => f,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn float_repr_matches_python() {
        let cases = [
            (1.0, "1.0"),
            (0.1, "0.1"),
            (1e16, "1e+16"),
            (1.5e-5, "1.5e-05"),
            (0.0001, "0.0001"),
            (123456.789, "123456.789"),
            (-2.5, "-2.5"),
            (1e15, "1000000000000000.0"),
            (0.0, "0.0"),
            (-0.0, "-0.0"),
        ];
        for (x, want) in cases {
            assert_eq!(float_repr(x), want, "{x}");
        }
    }

    #[test]
    fn numbers_compare_across_int_and_float() {
        assert!(PyVal::Int(1).py_eq(&PyVal::Float(1.0)));
        assert!(PyVal::Bool(true).py_eq(&PyVal::Int(1)));
        assert!(!PyVal::Str("1".into()).py_eq(&PyVal::Int(1)));
        assert_eq!(
            PyVal::Int(1).py_cmp(&PyVal::Float(1.5)),
            Some(Ordering::Less)
        );
        assert_eq!(
            PyVal::Int(2).py_cmp(&PyVal::Float(1.5)),
            Some(Ordering::Greater)
        );
        assert_eq!(
            PyVal::Int(-2).py_cmp(&PyVal::Float(-1.5)),
            Some(Ordering::Less)
        );
        assert_eq!(PyVal::None.py_cmp(&PyVal::Str("a".into())), None);
        assert_eq!(PyVal::Str("a".into()).py_cmp(&PyVal::Int(1)), None);
    }

    #[test]
    fn sum_is_compensated_like_python() {
        // Python 3.12+: sum([0.1] * 10) == 1.0; naive addition gives 0.9999999999999999.
        let tenth = serde_json::json!(0.1);
        let items: Vec<&Value> = std::iter::repeat_n(&tenth, 10).collect();
        assert_eq!(py_sum(&items).unwrap().as_f64(), 1.0);
        let ints = [serde_json::json!(1), serde_json::json!(true)];
        let refs: Vec<&Value> = ints.iter().collect();
        assert!(matches!(py_sum(&refs), Some(PyNum::Int(2))));
        let bad = [serde_json::json!("x")];
        let refs: Vec<&Value> = bad.iter().collect();
        assert!(py_sum(&refs).is_none());
    }
}

/// Python's `repr()` of a `str`: single quotes unless the text has a `'`
/// and no `"`; backslash, the quote, `\n`, `\r` and `\t` escaped, and every
/// character `str.isprintable()` rejects (categories C and Z, but the space)
/// as `\xhh`, `\uhhhh` or `\Uhhhhhhhh`. Unicode versions can differ for
/// characters one side leaves unassigned.
pub fn str_repr(s: &str) -> String {
    static UNPRINTABLE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let unprintable =
        UNPRINTABLE.get_or_init(|| regex::Regex::new(r"[\p{C}\p{Z}&&[^ ]]").expect("compiles"));
    let q = if s.contains('\'') && !s.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::with_capacity(s.len() + 2);
    out.push(q);
    let mut buf = [0u8; 4];
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == q => {
                out.push('\\');
                out.push(c);
            }
            c if unprintable.is_match(c.encode_utf8(&mut buf)) => {
                out.push_str(&hex(c));
            }
            c => out.push(c),
        }
    }
    out.push(q);
    out
}

/// Text from outside as plain ASCII on one line, as `one_line` of the Python
/// harness: characters other than space to `~` as `ascii()` writes them.
pub fn one_line(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            ' '..='~' => out.push(c),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push_str(&hex(c)),
        }
    }
    out
}

fn hex(c: char) -> String {
    match c as u32 {
        n @ 0..=0xff => format!("\\x{n:02x}"),
        n @ 0x100..=0xffff => format!("\\u{n:04x}"),
        n => format!("\\U{n:08x}"),
    }
}

/// Python's `repr()` of a list of `str`.
pub fn list_repr<S: AsRef<str>>(xs: &[S]) -> String {
    let items: Vec<String> = xs.iter().map(|s| str_repr(s.as_ref())).collect();
    format!("[{}]", items.join(", "))
}

#[cfg(test)]
mod repr_tests {
    use super::{list_repr, one_line, str_repr};

    #[test]
    fn one_line_matches_python() {
        // Checked against harness/__main__.py's one_line in Python 3.13.
        assert_eq!(one_line("a~ \\'\"b"), "a~ \\'\"b");
        assert_eq!(
            one_line("\n\r\t\u{1b}\u{7f}é\u{2028}\u{1f600}"),
            r"\n\r\t\x1b\x7f\xe9\u2028\U0001f600"
        );
    }

    #[test]
    fn repr_matches_python() {
        // Checked against Python 3.13's repr().
        assert_eq!(str_repr("abc"), "'abc'");
        assert_eq!(str_repr("it's"), "\"it's\"");
        assert_eq!(str_repr("it's \"x\""), "'it\\'s \"x\"'");
        assert_eq!(str_repr("a\\b\n\t\r"), "'a\\\\b\\n\\t\\r'");
        assert_eq!(
            str_repr("\u{1}\u{7f}\u{85}\u{a0}\u{ad}é"),
            "'\\x01\\x7f\\x85\\xa0\\xadé'"
        );
        assert_eq!(str_repr("\u{200b}\u{feff}"), "'\\u200b\\ufeff'");
        assert_eq!(
            str_repr("a\u{3000}b\u{2066}c\u{e000}d\u{e0001}e\u{1f600}"),
            "'a\\u3000b\\u2066c\\ue000d\\U000e0001e\u{1f600}'"
        );
        assert_eq!(list_repr::<&str>(&[]), "[]");
        assert_eq!(list_repr(&["fail: x", "warn: y"]), "['fail: x', 'warn: y']");
    }
}
