//! Expressions on signal values, for virtual signals: `a & b`, `cnt > 5`, `sum - a`,
//! `cnt[3:0]`, `{a, b}`. Values are bit strings (MSB first; `0 1 x z`), like the dump's.
//! Arithmetic and comparisons work up to 128 bits and give `x` when an operand has an
//! x or z; bitwise operators work bit by bit (`0 & x` is `0`). No GUI code here.

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Op {
    And,
    Or,
    Xor,
    Add,
    Sub,
    Mul,
    Shl,
    Shr,
    Eq,
    Ne,
    Lt,
    Gt,
    Le,
    Ge,
    LAnd,
    LOr,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Expr {
    Num { value: u128, width: usize },
    Sig(String),     // as written: /t/cnt, t.cnt or cnt
    Not(Box<Expr>),  // ~
    LNot(Box<Expr>), // !
    Neg(Box<Expr>),  // unary -
    Bin(Op, Box<Expr>, Box<Expr>),
    Bit(Box<Expr>, usize),
    Part(Box<Expr>, usize, usize), // hi, lo
    Concat(Vec<Expr>),
}

#[derive(Clone, PartialEq, Debug)]
enum Tok {
    Num(u128, usize),
    Id(String),
    Sym(&'static str),
}

const SYMS: [&str; 24] = [
    "<<", ">>", "==", "!=", "<=", ">=", "&&", "||", "<", ">", "&", "|", "^", "~", "!", "+", "-",
    "*", "(", ")", "[", "]", "{", "}",
];

fn lex(s: &str) -> Result<Vec<Tok>, String> {
    let c: Vec<char> = s.chars().collect();
    let (mut i, mut out) = (0, vec![]);
    while i < c.len() {
        let ch = c[i];
        if ch.is_whitespace() {
            i += 1;
        } else if ch == ',' {
            out.push(Tok::Sym(","));
            i += 1;
        } else if ch == ':' {
            out.push(Tok::Sym(":"));
            i += 1;
        } else if ch.is_ascii_digit() {
            let start = i;
            while i < c.len() && (c[i].is_ascii_alphanumeric() || c[i] == '\'' || c[i] == '_') {
                i += 1;
            }
            let t: String = c[start..i].iter().collect();
            out.push(number(&t)?);
        } else if ch.is_alphabetic() || matches!(ch, '_' | '/' | '$' | '\\') {
            let start = i;
            while i < c.len()
                && (c[i].is_alphanumeric() || matches!(c[i], '_' | '/' | '$' | '\\' | '.'))
            {
                i += 1;
            }
            out.push(Tok::Id(c[start..i].iter().collect()));
        } else {
            let rest: String = c[i..].iter().take(2).collect();
            let sym = SYMS
                .iter()
                .find(|s| rest.starts_with(**s))
                .ok_or(format!("unexpected '{ch}' in the expression"))?;
            out.push(Tok::Sym(sym));
            i += sym.len();
        }
    }
    Ok(out)
}

/// `12`, `0x1f`, `0b101`, `8'hff`, `4'b1010`, `12'd34`.
fn number(t: &str) -> Result<Tok, String> {
    let t = t.replace('_', "").to_lowercase();
    let bad = || format!("bad number '{t}'");
    if let Some((w, rest)) = t.split_once('\'') {
        let width: usize = if w.is_empty() {
            32
        } else {
            w.parse().map_err(|_| bad())?
        };
        let (base, digits) = rest.split_at(1);
        let radix = match base {
            "h" => 16,
            "b" => 2,
            "d" => 10,
            "o" => 8,
            _ => return Err(bad()),
        };
        let v = u128::from_str_radix(digits, radix).map_err(|_| bad())?;
        if width == 0 || width > 128 {
            return Err(bad());
        }
        return Ok(Tok::Num(v, width));
    }
    let v = if let Some(h) = t.strip_prefix("0x") {
        u128::from_str_radix(h, 16)
    } else if let Some(b) = t.strip_prefix("0b") {
        u128::from_str_radix(b, 2)
    } else {
        t.parse()
    }
    .map_err(|_| bad())?;
    Ok(Tok::Num(v, (128 - v.leading_zeros() as usize).max(1)))
}

struct P {
    t: Vec<Tok>,
    i: usize,
}

impl P {
    fn peek(&self) -> Option<&Tok> {
        self.t.get(self.i)
    }
    fn eat(&mut self, s: &str) -> bool {
        if matches!(self.peek(), Some(Tok::Sym(x)) if *x == s) {
            self.i += 1;
            true
        } else {
            false
        }
    }
    fn expect(&mut self, s: &str) -> Result<(), String> {
        if self.eat(s) {
            Ok(())
        } else {
            Err(format!("expected '{s}'"))
        }
    }

    fn bin(&mut self, min: u8) -> Result<Expr, String> {
        let mut l = self.unary()?;
        loop {
            let Some(Tok::Sym(s)) = self.peek().cloned() else {
                break;
            };
            let Some((op, prec)) = [
                ("||", Op::LOr, 1),
                ("&&", Op::LAnd, 2),
                ("|", Op::Or, 3),
                ("^", Op::Xor, 4),
                ("&", Op::And, 5),
                ("==", Op::Eq, 6),
                ("!=", Op::Ne, 6),
                ("<", Op::Lt, 7),
                (">", Op::Gt, 7),
                ("<=", Op::Le, 7),
                (">=", Op::Ge, 7),
                ("<<", Op::Shl, 8),
                (">>", Op::Shr, 8),
                ("+", Op::Add, 9),
                ("-", Op::Sub, 9),
                ("*", Op::Mul, 10),
            ]
            .iter()
            .find(|(t, _, _)| *t == s)
            .map(|(_, o, p)| (*o, *p)) else {
                break;
            };
            if prec < min {
                break;
            }
            self.i += 1;
            let r = self.bin(prec + 1)?;
            l = Expr::Bin(op, Box::new(l), Box::new(r));
        }
        Ok(l)
    }

    fn unary(&mut self) -> Result<Expr, String> {
        if self.eat("~") {
            return Ok(Expr::Not(Box::new(self.unary()?)));
        }
        if self.eat("!") {
            return Ok(Expr::LNot(Box::new(self.unary()?)));
        }
        if self.eat("-") {
            return Ok(Expr::Neg(Box::new(self.unary()?)));
        }
        let mut e = self.atom()?;
        while self.eat("[") {
            let hi = self.index()?;
            e = if self.eat(":") {
                let lo = self.index()?;
                if lo > hi {
                    return Err(format!("[{hi}:{lo}]: the high bit comes first"));
                }
                Expr::Part(Box::new(e), hi, lo)
            } else {
                Expr::Bit(Box::new(e), hi)
            };
            self.expect("]")?;
        }
        Ok(e)
    }

    fn index(&mut self) -> Result<usize, String> {
        match self.peek() {
            Some(Tok::Num(v, _)) => {
                let v = *v as usize;
                self.i += 1;
                Ok(v)
            }
            _ => Err("a bit index must be a number".into()),
        }
    }

    fn atom(&mut self) -> Result<Expr, String> {
        match self.peek().cloned() {
            Some(Tok::Num(value, width)) => {
                self.i += 1;
                Ok(Expr::Num { value, width })
            }
            Some(Tok::Id(s)) => {
                self.i += 1;
                Ok(Expr::Sig(s))
            }
            Some(Tok::Sym("(")) => {
                self.i += 1;
                let e = self.bin(1)?;
                self.expect(")")?;
                Ok(e)
            }
            Some(Tok::Sym("{")) => {
                self.i += 1;
                let mut parts = vec![self.bin(1)?];
                while self.eat(",") {
                    parts.push(self.bin(1)?);
                }
                self.expect("}")?;
                Ok(Expr::Concat(parts))
            }
            _ => Err("the expression ends too early, or has an operator in the wrong place".into()),
        }
    }
}

pub fn parse(s: &str) -> Result<Expr, String> {
    let t = lex(s)?;
    if t.is_empty() {
        return Err("empty expression".into());
    }
    let mut p = P { t, i: 0 };
    let e = p.bin(1)?;
    if p.i != p.t.len() {
        return Err(format!(
            "unexpected input after the expression (token {})",
            p.i + 1
        ));
    }
    Ok(e)
}

/// The signal names an expression uses, once each, in order.
pub fn signals(e: &Expr) -> Vec<String> {
    fn walk(e: &Expr, out: &mut Vec<String>) {
        match e {
            Expr::Sig(s) if !out.contains(s) => out.push(s.clone()),
            Expr::Not(a) | Expr::LNot(a) | Expr::Neg(a) | Expr::Bit(a, _) | Expr::Part(a, _, _) => {
                walk(a, out)
            }
            Expr::Bin(_, a, b) => {
                walk(a, out);
                walk(b, out);
            }
            Expr::Concat(v) => v.iter().for_each(|x| walk(x, out)),
            _ => {}
        }
    }
    let mut v = vec![];
    walk(e, &mut v);
    v
}

/// The width of the result, given the width of each signal.
pub fn width(e: &Expr, w: &dyn Fn(&str) -> Option<usize>) -> Result<usize, String> {
    Ok(match e {
        Expr::Num { width, .. } => *width,
        Expr::Sig(s) => w(s).ok_or(format!("unknown signal '{s}'"))?,
        Expr::Not(a) | Expr::Neg(a) => width(a, w)?,
        Expr::LNot(_) | Expr::Bit(..) => 1,
        Expr::Bin(op, a, b) => {
            let (wa, wb) = (width(a, w)?, width(b, w)?);
            match op {
                Op::And | Op::Or | Op::Xor | Op::Add | Op::Sub => wa.max(wb),
                Op::Mul => (wa + wb).min(128),
                Op::Shl | Op::Shr => wa,
                _ => 1,
            }
        }
        Expr::Part(_, hi, lo) => hi - lo + 1,
        Expr::Concat(v) => v
            .iter()
            .map(|x| width(x, w))
            .sum::<Result<usize, String>>()?,
    })
}

fn num(bits: &[u8]) -> Option<u128> {
    if bits.len() > 128 || bits.iter().any(|b| !matches!(b, b'0' | b'1')) {
        return None;
    }
    Some(bits.iter().fold(0u128, |a, b| a * 2 + (b - b'0') as u128))
}

fn to_bits(v: u128, width: usize) -> Vec<u8> {
    let width = width.min(128);
    let v = if width == 128 {
        v
    } else {
        v & ((1u128 << width) - 1)
    };
    format!("{v:0width$b}").into_bytes()
}

fn unknown(width: usize) -> Vec<u8> {
    vec![b'x'; width]
}

fn pad(bits: &[u8], width: usize) -> Vec<u8> {
    let mut v = vec![b'0'; width.saturating_sub(bits.len())];
    v.extend_from_slice(bits);
    v
}

/// Truth of a value: Some(true) if any bit is 1, Some(false) if all are 0, else unknown.
fn truth(bits: &[u8]) -> Option<bool> {
    if bits.contains(&b'1') {
        Some(true)
    } else if bits.iter().all(|b| *b == b'0') {
        Some(false)
    } else {
        None
    }
}

fn bit1(b: Option<bool>) -> Vec<u8> {
    vec![match b {
        Some(true) => b'1',
        Some(false) => b'0',
        None => b'x',
    }]
}

pub fn eval(e: &Expr, env: &dyn Fn(&str) -> Option<Vec<u8>>) -> Result<Vec<u8>, String> {
    Ok(match e {
        Expr::Num { value, width } => to_bits(*value, *width),
        Expr::Sig(s) => env(s).ok_or(format!("unknown signal '{s}'"))?,
        Expr::Not(a) => eval(a, env)?
            .iter()
            .map(|b| match b {
                b'0' => b'1',
                b'1' => b'0',
                _ => b'x',
            })
            .collect(),
        Expr::LNot(a) => bit1(truth(&eval(a, env)?).map(|t| !t)),
        Expr::Neg(a) => {
            let v = eval(a, env)?;
            match num(&v) {
                Some(n) => to_bits(0u128.wrapping_sub(n), v.len()),
                None => unknown(v.len()),
            }
        }
        Expr::Bit(a, i) => {
            let v = eval(a, env)?;
            vec![if *i < v.len() {
                v[v.len() - 1 - i]
            } else {
                b'x'
            }]
        }
        Expr::Part(a, hi, lo) => {
            let v = eval(a, env)?;
            (*lo..=*hi)
                .rev()
                .map(|i| {
                    if i < v.len() {
                        v[v.len() - 1 - i]
                    } else {
                        b'x'
                    }
                })
                .collect()
        }
        Expr::Concat(parts) => {
            let mut out = vec![];
            for p in parts {
                out.extend(eval(p, env)?);
            }
            out
        }
        Expr::Bin(op, a, b) => {
            let (x, y) = (eval(a, env)?, eval(b, env)?);
            let w = x.len().max(y.len());
            match op {
                Op::And | Op::Or | Op::Xor => {
                    let (x, y) = (pad(&x, w), pad(&y, w));
                    x.iter()
                        .zip(&y)
                        .map(|(p, q)| match (op, p, q) {
                            (Op::And, b'0', _) | (Op::And, _, b'0') => b'0',
                            (Op::And, b'1', b'1') => b'1',
                            (Op::Or, b'1', _) | (Op::Or, _, b'1') => b'1',
                            (Op::Or, b'0', b'0') => b'0',
                            (Op::Xor, p, q)
                                if matches!(p, b'0' | b'1') && matches!(q, b'0' | b'1') =>
                            {
                                if p == q { b'0' } else { b'1' }
                            }
                            _ => b'x',
                        })
                        .collect()
                }
                Op::LAnd => bit1(match (truth(&x), truth(&y)) {
                    (Some(false), _) | (_, Some(false)) => Some(false),
                    (Some(true), Some(true)) => Some(true),
                    _ => None,
                }),
                Op::LOr => bit1(match (truth(&x), truth(&y)) {
                    (Some(true), _) | (_, Some(true)) => Some(true),
                    (Some(false), Some(false)) => Some(false),
                    _ => None,
                }),
                _ => {
                    let rw = match op {
                        Op::Mul => (x.len() + y.len()).min(128),
                        Op::Shl | Op::Shr => x.len(),
                        Op::Add | Op::Sub => w,
                        _ => 1,
                    };
                    let (Some(p), Some(q)) = (num(&x), num(&y)) else {
                        return Ok(unknown(rw));
                    };
                    match op {
                        Op::Add => to_bits(p.wrapping_add(q), rw),
                        Op::Sub => to_bits(p.wrapping_sub(q), rw),
                        Op::Mul => to_bits(p.wrapping_mul(q), rw),
                        Op::Shl => to_bits(if q >= 128 { 0 } else { p << q }, rw),
                        Op::Shr => to_bits(if q >= 128 { 0 } else { p >> q }, rw),
                        Op::Eq => bit1(Some(p == q)),
                        Op::Ne => bit1(Some(p != q)),
                        Op::Lt => bit1(Some(p < q)),
                        Op::Gt => bit1(Some(p > q)),
                        Op::Le => bit1(Some(p <= q)),
                        Op::Ge => bit1(Some(p >= q)),
                        _ => unreachable!(),
                    }
                }
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(s: &str, vals: &[(&str, &str)]) -> String {
        let e = parse(s).unwrap();
        let env = |n: &str| {
            vals.iter()
                .find(|(k, _)| *k == n)
                .map(|(_, v)| v.as_bytes().to_vec())
        };
        String::from_utf8(eval(&e, &env).unwrap()).unwrap()
    }

    #[test]
    fn arithmetic_and_comparison() {
        let v = [("a", "00001010"), ("b", "00000011")];
        assert_eq!(run("a + b", &v), "00001101");
        assert_eq!(run("a - b", &v), "00000111");
        assert_eq!(run("b - a", &v), "11111001"); // wraps at the wider width
        assert_eq!(run("a * b", &v), "0000000000011110");
        assert_eq!(run("a > 5", &v), "1");
        assert_eq!(run("a == 10", &v), "1");
        assert_eq!(run("a != b && b < 4", &v), "1");
        assert_eq!(run("a << 1", &v), "00010100");
        assert_eq!(run("a >> 2", &v), "00000010");
        assert_eq!(run("-b", &v), "11111101");
        assert_eq!(
            run("1 + 2 * 3", &v),
            "0111",
            "* binds tighter: 7, at the product's width"
        );
        assert_eq!(run("(1 + 2) * 3", &v), "1001", "9");
    }

    #[test]
    fn bitwise_and_selects() {
        let v = [("a", "1100"), ("b", "1010"), ("u", "1x00")];
        assert_eq!(run("a & b", &v), "1000");
        assert_eq!(run("a | b", &v), "1110");
        assert_eq!(run("a ^ b", &v), "0110");
        assert_eq!(run("~a", &v), "0011");
        assert_eq!(run("a[3]", &v), "1");
        assert_eq!(run("a[2:1]", &v), "10");
        assert_eq!(run("{a, b[0]}", &v), "11000");
        assert_eq!(run("!a", &v), "0");
        assert_eq!(run("8'hf0 & 8'h3c", &v), "00110000");
        assert_eq!(run("4'b1010 | 0x1", &v), "1011");
        assert_eq!(run("a[9]", &v), "x", "out of range is x");
    }

    #[test]
    fn unknowns_propagate_carefully() {
        let v = [("u", "1x00"), ("z", "0000"), ("q", "0x00")];
        assert_eq!(run("u & z", &v), "0000", "0 & x is 0");
        assert_eq!(run("u | z", &v), "1x00");
        assert_eq!(run("u + 1", &v), "xxxx");
        assert_eq!(run("u == 3", &v), "x");
        assert_eq!(run("u && 0", &v), "0");
        assert_eq!(run("u || 1", &v), "1");
        assert_eq!(run("u || 0", &v), "1", "a 1 among the bits makes it true");
        assert_eq!(run("q || 0", &v), "x");
        assert_eq!(run("q && 1", &v), "x");
    }

    #[test]
    fn widths_and_signal_lists() {
        let w = |n: &str| match n {
            "a" => Some(8),
            "b" => Some(4),
            _ => None,
        };
        let width_of = |s: &str| width(&parse(s).unwrap(), &w);
        assert_eq!(width_of("a + b"), Ok(8));
        assert_eq!(width_of("a * b"), Ok(12));
        assert_eq!(width_of("a > b"), Ok(1));
        assert_eq!(width_of("a[5:2]"), Ok(4));
        assert_eq!(width_of("{a, b, 1'b1}"), Ok(13));
        assert!(width_of("nosuch + 1").is_err());
        assert_eq!(
            signals(&parse("/t/a + b * (a & c.d)").unwrap()),
            ["/t/a", "b", "a", "c.d"]
        );
    }

    #[test]
    fn bad_expressions_are_errors() {
        for s in [
            "", "a +", "(a", "a b", "a[3:5]", "a[x]", "3'q1", "a @ b", "{a,", ")",
        ] {
            assert!(parse(s).is_err(), "'{s}' should not parse");
        }
    }
}
