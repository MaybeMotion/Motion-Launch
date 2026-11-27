//! Calculator: type a sum, see the answer, press Enter to copy it.
//!
//! A small hand-written parser (no crate), so it behaves the way people type:
//!   2+2   3x4   10/4 = 2.5   2^10   -2^2 = -4   5!   (1+2)(3+4)
//!   15% of 80   200 + 10%   sqrt(16)   sin(30deg)   max(3, 9, 4)   1,000*3
//! Constants: pi π e tau deg.  Functions: sqrt cbrt abs round floor ceil
//! sin cos tan asin acos atan ln log log2 exp min max.

use super::{AfterActivate, Glyph, IconSource, Provider, ResultItem, SearchContext};
use crate::shell;

pub struct CalculatorProvider;

impl Provider for CalculatorProvider {
    fn search(&mut self, cx: &mut SearchContext<'_>, out: &mut Vec<ResultItem>) {
        let Some(value) = evaluate_query(cx.query) else { return };
        let (display, copy) = format_number(value);
        out.push(ResultItem {
            id: "calc".into(),
            title: format!("= {display}"),
            subtitle: cx.query.trim().to_string(),
            kind: "Calculator",
            action_label: "Copy",
            icon: IconSource::Glyph(Glyph::Calculator),
            // Always on top: if it parsed as maths, that's what you meant.
            score: 1.0e6,
            data: copy,
            fallback: false,
            confirm: None,
            provider: 0,
        });
    }

    fn activate(&mut self, item: &ResultItem) -> AfterActivate {
        if shell::copy_text(&item.data) {
            AfterActivate::Confirm(format!("Copied {}", item.data))
        } else {
            AfterActivate::Confirm("Couldn't copy (clipboard busy)".into())
        }
    }
}

/// Evaluates the query if it looks like a calculation (not just a number or a word).
pub fn evaluate_query(query: &str) -> Option<f64> {
    let q = query.trim();
    if q.is_empty() || !q.chars().any(|c| c.is_ascii_digit() || c == 'π') {
        return None;
    }
    let tokens = tokenize(q).ok()?;
    // A lone number isn't a calculation.
    let interesting = tokens
        .iter()
        .any(|t| matches!(t, Tok::Op(_) | Tok::LParen | Tok::Ident(_) | Tok::Percent | Tok::Bang));
    if !interesting {
        return None;
    }
    let mut p = Parser { tokens, pos: 0 };
    let v = p.expr().ok()?;
    if p.pos != p.tokens.len() || !v.is_finite() {
        return None;
    }
    Some(v)
}

// ---------------------------------------------------------------- tokens

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Num(f64),
    Ident(String),
    Op(char), // + - * / ^
    Percent,
    Bang,
    LParen,
    RParen,
    Comma,
}

fn tokenize(s: &str) -> Result<Vec<Tok>, ()> {
    let chars: Vec<char> = s.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            ' ' | '\t' | '_' => i += 1,
            '0'..='9' | '.' => {
                let mut text = String::new();
                while i < chars.len() {
                    let d = chars[i];
                    if d.is_ascii_digit() || d == '.' || d == '_' {
                        if d != '_' {
                            text.push(d);
                        }
                        i += 1;
                    } else if d == ',' && is_thousands_comma(&chars, i) {
                        i += 1; // 1,000 -> 1000
                    } else if (d == 'e' || d == 'E')
                        && i + 1 < chars.len()
                        && (chars[i + 1].is_ascii_digit() || ((chars[i + 1] == '-' || chars[i + 1] == '+') && i + 2 < chars.len() && chars[i + 2].is_ascii_digit()))
                    {
                        // 1e6, 2.5e-3
                        text.push('e');
                        text.push(chars[i + 1]);
                        i += 2;
                    } else {
                        break;
                    }
                }
                out.push(Tok::Num(text.parse().map_err(|_| ())?));
            }
            '+' | '-' | '−' => {
                out.push(Tok::Op(if c == '+' { '+' } else { '-' }));
                i += 1;
            }
            '*' | '×' | '·' => {
                out.push(Tok::Op('*'));
                i += 1;
            }
            '/' | '÷' => {
                out.push(Tok::Op('/'));
                i += 1;
            }
            '^' => {
                out.push(Tok::Op('^'));
                i += 1;
            }
            '%' => {
                out.push(Tok::Percent);
                i += 1;
            }
            '!' => {
                out.push(Tok::Bang);
                i += 1;
            }
            '(' => {
                out.push(Tok::LParen);
                i += 1;
            }
            ')' => {
                out.push(Tok::RParen);
                i += 1;
            }
            ',' => {
                out.push(Tok::Comma);
                i += 1;
            }
            'π' => {
                out.push(Tok::Ident("pi".into()));
                i += 1;
            }
            // "3x4": an x straight after a number, followed by a number or bracket, means times.
            'x' | 'X'
                if matches!(out.last(), Some(Tok::Num(_)) | Some(Tok::RParen))
                    && chars.get(i + 1).is_some_and(|n| n.is_ascii_digit() || *n == '(' || *n == ' ' || *n == '.') =>
            {
                out.push(Tok::Op('*'));
                i += 1;
            }
            c if c.is_alphabetic() => {
                let mut word = String::new();
                while i < chars.len() && chars[i].is_alphanumeric() {
                    word.push(chars[i].to_ascii_lowercase());
                    i += 1;
                }
                // "3x4" / "3 x 4" means times.
                if word == "x" {
                    out.push(Tok::Op('*'));
                } else if word == "of" {
                    out.push(Tok::Op('*')); // 15% of 80
                } else if word == "mod" {
                    out.push(Tok::Op('m'));
                } else {
                    out.push(Tok::Ident(word));
                }
            }
            _ => return Err(()),
        }
    }
    Ok(out)
}

/// "1,000" (comma followed by exactly three digits) is a thousands separator.
fn is_thousands_comma(chars: &[char], i: usize) -> bool {
    let digits = chars[i + 1..].iter().take_while(|c| c.is_ascii_digit()).count();
    digits == 3
}

// ---------------------------------------------------------------- parser

struct Parser {
    tokens: Vec<Tok>,
    pos: usize,
}

type R = Result<f64, ()>;

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.tokens.get(self.pos)
    }

    fn next(&mut self) -> Option<Tok> {
        let t = self.tokens.get(self.pos).cloned();
        self.pos += 1;
        t
    }

    // expr := term (('+' | '-') term)*
    fn expr(&mut self) -> R {
        let mut v = self.term()?;
        loop {
            match self.peek() {
                Some(Tok::Op('+')) => {
                    self.pos += 1;
                    // "200 + 10%" means 200 + 10% of 200.
                    let (rhs, was_percent) = self.term_percent()?;
                    v += if was_percent { v * rhs } else { rhs };
                }
                Some(Tok::Op('-')) => {
                    self.pos += 1;
                    let (rhs, was_percent) = self.term_percent()?;
                    v -= if was_percent { v * rhs } else { rhs };
                }
                _ => return Ok(v),
            }
        }
    }

    /// A term, and whether it was a bare percentage like "10%".
    fn term_percent(&mut self) -> Result<(f64, bool), ()> {
        let start = self.pos;
        let v = self.term()?;
        let span = &self.tokens[start..self.pos];
        let bare_percent = matches!(span, [Tok::Num(_), Tok::Percent]);
        Ok((v, bare_percent))
    }

    // term := unary (('*' | '/' | 'mod') unary | implicit-multiply unary)*
    fn term(&mut self) -> R {
        let mut v = self.unary()?;
        loop {
            match self.peek() {
                Some(Tok::Op('*')) => {
                    self.pos += 1;
                    v *= self.unary()?;
                }
                Some(Tok::Op('/')) => {
                    self.pos += 1;
                    let d = self.unary()?;
                    if d == 0.0 {
                        return Err(());
                    }
                    v /= d;
                }
                Some(Tok::Op('m')) => {
                    self.pos += 1;
                    let d = self.unary()?;
                    if d == 0.0 {
                        return Err(());
                    }
                    v = v.rem_euclid(d);
                }
                // (1+2)(3+4), 2pi, 3 sqrt(4), 30deg
                Some(Tok::LParen) | Some(Tok::Ident(_)) => {
                    v *= self.unary()?;
                }
                _ => return Ok(v),
            }
        }
    }

    // unary := ('-' | '+') unary | power      (so -2^2 = -4)
    fn unary(&mut self) -> R {
        match self.peek() {
            Some(Tok::Op('-')) => {
                self.pos += 1;
                Ok(-self.unary()?)
            }
            Some(Tok::Op('+')) => {
                self.pos += 1;
                self.unary()
            }
            _ => self.power(),
        }
    }

    // power := postfix ('^' unary)?     (right-associative: 2^3^2 = 512)
    fn power(&mut self) -> R {
        let base = self.postfix()?;
        if self.peek() == Some(&Tok::Op('^')) {
            self.pos += 1;
            let exp = self.unary()?;
            return Ok(base.powf(exp));
        }
        Ok(base)
    }

    // postfix := primary ('%' | '!')*
    fn postfix(&mut self) -> R {
        let mut v = self.primary()?;
        loop {
            match self.peek() {
                Some(Tok::Percent) => {
                    self.pos += 1;
                    v /= 100.0;
                }
                Some(Tok::Bang) => {
                    self.pos += 1;
                    v = factorial(v)?;
                }
                _ => return Ok(v),
            }
        }
    }

    fn primary(&mut self) -> R {
        match self.next().ok_or(())? {
            Tok::Num(n) => Ok(n),
            Tok::LParen => {
                let v = self.expr()?;
                // Forgive a missing closing bracket at the very end: "(1+2" -> 3.
                if self.peek() == Some(&Tok::RParen) {
                    self.pos += 1;
                } else if self.pos < self.tokens.len() {
                    return Err(());
                }
                Ok(v)
            }
            Tok::Ident(name) => {
                if self.peek() == Some(&Tok::LParen) {
                    self.pos += 1;
                    let mut args = Vec::new();
                    if self.peek() != Some(&Tok::RParen) {
                        loop {
                            args.push(self.expr()?);
                            match self.next() {
                                Some(Tok::Comma) => continue,
                                Some(Tok::RParen) => break,
                                None => break, // unclosed at the end, forgive
                                _ => return Err(()),
                            }
                        }
                    } else {
                        self.pos += 1;
                    }
                    call(&name, &args)
                } else {
                    constant(&name)
                }
            }
            _ => Err(()),
        }
    }
}

fn constant(name: &str) -> R {
    Ok(match name {
        "pi" => std::f64::consts::PI,
        "tau" => std::f64::consts::TAU,
        "e" => std::f64::consts::E,
        "deg" => std::f64::consts::PI / 180.0,
        _ => return Err(()),
    })
}

fn call(name: &str, args: &[f64]) -> R {
    let one = || if args.len() == 1 { Ok(args[0]) } else { Err(()) };
    let v = match name {
        "sqrt" => {
            let x = one()?;
            if x < 0.0 {
                return Err(());
            }
            x.sqrt()
        }
        "cbrt" => one()?.cbrt(),
        "abs" => one()?.abs(),
        "round" => one()?.round(),
        "floor" => one()?.floor(),
        "ceil" => one()?.ceil(),
        "sin" => one()?.sin(),
        "cos" => one()?.cos(),
        "tan" => one()?.tan(),
        "asin" => one()?.asin(),
        "acos" => one()?.acos(),
        "atan" => one()?.atan(),
        "ln" => one()?.ln(),
        "log" => one()?.log10(),
        "log2" => one()?.log2(),
        "exp" => one()?.exp(),
        "min" if !args.is_empty() => args.iter().cloned().fold(f64::INFINITY, f64::min),
        "max" if !args.is_empty() => args.iter().cloned().fold(f64::NEG_INFINITY, f64::max),
        _ => return Err(()),
    };
    if v.is_finite() {
        Ok(v)
    } else {
        Err(())
    }
}

fn factorial(v: f64) -> R {
    if v < 0.0 || v.fract() != 0.0 || v > 170.0 {
        return Err(());
    }
    Ok((1..=v as u64).fold(1.0, |acc, n| acc * n as f64))
}

// ---------------------------------------------------------------- formatting

/// (what to show, what to copy): "1,234.5" and "1234.5".
pub fn format_number(v: f64) -> (String, String) {
    let v = if v == 0.0 { 0.0 } else { v }; // no "-0"
    let abs = v.abs();
    if abs != 0.0 && !(1e-9..1e15).contains(&abs) {
        let s = format!("{v:.10e}");
        let (mantissa, exp) = s.split_once('e').unwrap_or((&s, "0"));
        let mantissa = mantissa.trim_end_matches('0').trim_end_matches('.');
        let text = format!("{mantissa}e{exp}");
        return (text.clone(), text);
    }
    // Round away float noise (0.1 + 0.2 = 0.3): 12 significant digits, at most 10 decimals.
    let int_digits = if abs >= 1.0 { abs.log10().floor() as i32 + 1 } else { 1 };
    let decimals = (12 - int_digits).clamp(0, 10) as usize;
    let mut copy = format!("{v:.decimals$}");
    if copy.contains('.') {
        copy = copy.trim_end_matches('0').trim_end_matches('.').to_string();
    }
    if copy == "-0" {
        copy = "0".into();
    }
    let (sign, rest) = copy.strip_prefix('-').map_or(("", copy.as_str()), |r| ("-", r));
    let (int, frac) = rest.split_once('.').map_or((rest, None), |(i, f)| (i, Some(f)));
    let mut grouped = String::new();
    for (n, ch) in int.chars().enumerate() {
        if n > 0 && (int.len() - n) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(ch);
    }
    let display = match frac {
        Some(f) => format!("{sign}{grouped}.{f}"),
        None => format!("{sign}{grouped}"),
    };
    (display, copy)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn calc(s: &str) -> Option<String> {
        evaluate_query(s).map(|v| format_number(v).1)
    }

    #[test]
    fn basics() {
        assert_eq!(calc("2+2").as_deref(), Some("4"));
        assert_eq!(calc("10/4").as_deref(), Some("2.5"));
        assert_eq!(calc("3x4").as_deref(), Some("12"));
        assert_eq!(calc("3 × 4").as_deref(), Some("12"));
        assert_eq!(calc("0.1+0.2").as_deref(), Some("0.3"));
        assert_eq!(calc("2^10").as_deref(), Some("1024"));
        assert_eq!(calc("-2^2").as_deref(), Some("-4"));
        assert_eq!(calc("2^3^2").as_deref(), Some("512"));
        assert_eq!(calc("(1+2)(3+4)").as_deref(), Some("21"));
        assert_eq!(calc("5!").as_deref(), Some("120"));
        assert_eq!(calc("17 mod 5").as_deref(), Some("2"));
        assert_eq!(calc("1,000*3").as_deref(), Some("3000"));
        assert_eq!(calc("(1+2").as_deref(), Some("3"));
    }

    #[test]
    fn percentages() {
        assert_eq!(calc("15% of 80").as_deref(), Some("12"));
        assert_eq!(calc("200 + 10%").as_deref(), Some("220"));
        assert_eq!(calc("200 - 25%").as_deref(), Some("150"));
        assert_eq!(calc("50*10%").as_deref(), Some("5"));
    }

    #[test]
    fn functions_and_constants() {
        assert_eq!(calc("sqrt(16)").as_deref(), Some("4"));
        assert_eq!(calc("2pi").as_deref(), Some("6.2831853072"));
        assert_eq!(calc("sin(30deg)").as_deref(), Some("0.5"));
        assert_eq!(calc("max(3, 9, 4)").as_deref(), Some("9"));
        assert_eq!(calc("log(1000)").as_deref(), Some("3"));
    }

    #[test]
    fn not_maths() {
        assert_eq!(calc("2026"), None); // just a number
        assert_eq!(calc("2 3"), None);
        assert_eq!(calc("chrome"), None);
        assert_eq!(calc("7zip"), None);
        assert_eq!(calc("e"), None);
        assert_eq!(calc("1/0"), None);
        assert_eq!(calc("2+"), None);
        assert_eq!(calc("sqrt(-1)"), None);
    }

    #[test]
    fn formatting() {
        assert_eq!(format_number(1234567.891).0, "1,234,567.891");
        assert_eq!(format_number(-1234.5).0, "-1,234.5");
        assert_eq!(format_number(1e20).0, "1e20");
        assert_eq!(format_number(-0.0).0, "0");
    }
}
