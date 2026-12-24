//! A small calculator. Language models are bad at sums, computers are not. Whole numbers stay exact as long as they fit.

use std::f64::consts::{E, PI};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Number {
    Whole(i128),
    Real(f64),
}

use Number::{Real, Whole};

impl Number {
    fn real(self) -> f64 {
        match self {
            Whole(n) => n as f64,
            Real(x) => x,
        }
    }
    /// Exact where that is possible, otherwise as close as a computer gets.
    fn with(self, other: Self, exact: fn(i128, i128) -> Option<i128>, close: fn(f64, f64) -> f64) -> Self {
        if let (Whole(a), Whole(b)) = (self, other)
            && let Some(n) = exact(a, b)
        {
            return Whole(n);
        }
        Real(close(self.real(), other.real()))
    }
    fn power(self, by: Self) -> Self {
        self.with(by, |a, b| u32::try_from(b).ok().and_then(|b| a.checked_pow(b)), f64::powf)
    }
    fn round(self, how: fn(f64) -> f64) -> Self {
        match self {
            Real(x) => how(x).into(),
            whole => whole,
        }
    }
}

impl From<f64> for Number {
    fn from(x: f64) -> Self {
        // Above 2^53 not every whole number exists as a computer number.
        if x.fract() == 0.0 && x.abs() < 9_007_199_254_740_992.0 { Whole(x as i128) } else { Real(x) }
    }
}

pub fn calculate(text: &str) -> Result<Number, String> {
    let letters: Vec<char> = text
        .replace(['×', '·'], "*")
        .replace('÷', "/")
        .replace(['−', '–'], "-")
        .replace("**", "^")
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '_')
        .collect();
    if letters.is_empty() {
        return Err("There is nothing to calculate.".into());
    }
    if letters.len() > 5_000 {
        return Err("The calculation is too long.".into());
    }
    let mut p = Parser { letters: &letters, at: 0, depth: 0 };
    let value = p.sum()?;
    if p.at < letters.len() {
        return Err(format!("\"{}\" was not expected at place {}.", letters[p.at], p.at + 1));
    }
    if value.real().is_nan() {
        return Err("The result is not a number.".into());
    }
    if value.real().is_infinite() {
        return Err("The result is too large, or something was divided by zero.".into());
    }
    Ok(value)
}

struct Parser<'a> {
    letters: &'a [char],
    at: usize,
    depth: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<char> {
        self.letters.get(self.at).copied()
    }
    fn take(&mut self, c: char) -> bool {
        let hit = self.peek() == Some(c);
        self.at += hit as usize;
        hit
    }
    /// Whether a value starts after the letter here, which makes "%" a remainder and not a percent sign.
    fn value_follows(&self) -> bool {
        self.letters.get(self.at + 1).is_some_and(|c| c.is_ascii_digit() || *c == '(' || c.is_alphabetic())
    }
    fn sum(&mut self) -> Result<Number, String> {
        let mut left = self.product()?;
        loop {
            if self.take('+') {
                left = left.with(self.product()?, i128::checked_add, |a, b| a + b);
            } else if self.take('-') {
                left = left.with(self.product()?, i128::checked_sub, |a, b| a - b);
            } else {
                return Ok(left);
            }
        }
    }
    fn product(&mut self) -> Result<Number, String> {
        let mut left = self.sign()?;
        loop {
            if self.take('*') {
                left = left.with(self.sign()?, i128::checked_mul, |a, b| a * b);
            } else if self.take('/') {
                let right = self.sign()?;
                if right.real() == 0.0 {
                    return Err("Nothing can be divided by zero.".into());
                }
                left = left.with(right, |a, b| (a.checked_rem(b)? == 0).then(|| a / b), |a, b| a / b);
            } else if self.peek() == Some('%') && self.value_follows() {
                self.at += 1;
                left = left.with(self.sign()?, i128::checked_rem, |a, b| a % b);
            } else if self.peek().is_some_and(|c| c == '(' || c.is_alphabetic()) {
                // 2(3 + 4) and 2pi
                left = left.with(self.power()?, i128::checked_mul, |a, b| a * b);
            } else {
                return Ok(left);
            }
        }
    }
    fn sign(&mut self) -> Result<Number, String> {
        if self.take('-') {
            return Ok(Whole(0).with(self.deeper(Self::sign)?, i128::checked_sub, |a, b| a - b));
        }
        if self.take('+') {
            return self.deeper(Self::sign);
        }
        self.power()
    }
    fn deeper(&mut self, work: fn(&mut Self) -> Result<Number, String>) -> Result<Number, String> {
        self.depth += 1;
        if self.depth > 100 {
            return Err("The calculation has too many brackets.".into());
        }
        let out = work(self);
        self.depth -= 1;
        out
    }
    fn power(&mut self) -> Result<Number, String> {
        let base = self.value()?;
        // 2^3^2 is 2^9, and -2^2 is -4.
        if self.take('^') { Ok(base.power(self.deeper(Self::sign)?)) } else { Ok(base) }
    }
    fn value(&mut self) -> Result<Number, String> {
        let mut value = match self.peek() {
            Some('(') => {
                self.at += 1;
                let inner = self.deeper(Self::sum)?;
                if !self.take(')') {
                    return Err("A bracket is not closed.".into());
                }
                inner
            }
            Some(c) if c.is_ascii_digit() || c == '.' => self.number()?,
            Some(c) if c.is_alphabetic() => self.name()?,
            Some(c) => return Err(format!("\"{c}\" was not expected at place {}.", self.at + 1)),
            None => return Err("The calculation ends too early.".into()),
        };
        while self.peek() == Some('%') && !self.value_follows() {
            self.at += 1;
            value = Real(value.real() / 100.0);
        }
        while self.take('!') {
            let n = match value {
                Whole(n @ 0..=170) => n,
                _ => return Err("A factorial needs a whole number from 0 to 170.".into()),
            };
            value = (1..=n).fold(Whole(1), |all, i| all.with(Whole(i), i128::checked_mul, |a, b| a * b));
        }
        Ok(value)
    }
    fn number(&mut self) -> Result<Number, String> {
        let start = self.at;
        while self.peek().is_some_and(|c| c.is_ascii_digit() || c == '.' || c == ',') {
            // 1,000 is a thousand, but the comma in max(1, 2) is not part of a number.
            if self.peek() == Some(',') {
                let next: Vec<char> = self.letters[self.at + 1..].iter().copied().take(4).collect();
                let group = next.len() >= 3
                    && next[..3].iter().all(char::is_ascii_digit)
                    && !next.get(3).is_some_and(char::is_ascii_digit);
                if !group || self.in_call() {
                    break;
                }
            }
            self.at += 1;
        }
        if self.peek().is_some_and(|c| c == 'e' || c == 'E') {
            let sign = self.letters.get(self.at + 1).is_some_and(|c| *c == '-' || *c == '+') as usize;
            if self.letters.get(self.at + 1 + sign).is_some_and(char::is_ascii_digit) {
                self.at += 1 + sign;
                while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                    self.at += 1;
                }
            }
        }
        let text: String = self.letters[start..self.at].iter().filter(|c| **c != ',').collect();
        if let Ok(n) = text.parse() {
            return Ok(Whole(n));
        }
        text.parse::<f64>().map(Real).map_err(|_| format!("\"{text}\" is not a number."))
    }
    /// Whether the nearest open bracket belongs to a function.
    fn in_call(&self) -> bool {
        let mut open = 0;
        for i in (0..self.at).rev() {
            match self.letters[i] {
                ')' => open += 1,
                '(' if open == 0 => return i > 0 && self.letters[i - 1].is_alphanumeric(),
                '(' => open -= 1,
                _ => {}
            }
        }
        false
    }
    fn name(&mut self) -> Result<Number, String> {
        let start = self.at;
        while self.peek().is_some_and(|c| c.is_alphanumeric()) {
            self.at += 1;
        }
        let name = self.letters[start..self.at].iter().collect::<String>().to_lowercase();
        match name.as_str() {
            "pi" | "π" => return Ok(Real(PI)),
            "e" => return Ok(Real(E)),
            _ => {}
        }
        if !self.take('(') {
            return Err(format!("\"{name}\" is not known here."));
        }
        let mut values = vec![self.deeper(Self::sum)?];
        while self.take(',') || self.take(';') {
            values.push(self.deeper(Self::sum)?);
        }
        if !self.take(')') {
            return Err("A bracket is not closed.".into());
        }
        let count = values.len();
        let first = values[0];
        let x = first.real();
        let y = values.get(1).map_or(0.0, |v| v.real());
        let total = |v: Vec<Number>| v.into_iter().fold(Whole(0), |a, b| a.with(b, i128::checked_add, |a, b| a + b));
        let pick = |v: Vec<Number>, larger: bool| {
            v.into_iter().reduce(|a, b| if (b.real() > a.real()) == larger { b } else { a }).unwrap_or(Real(f64::NAN))
        };
        Ok(match (name.as_str(), count) {
            ("sqrt", 1) => x.sqrt().into(),
            ("cbrt", 1) => x.cbrt().into(),
            ("abs", 1) => match first {
                Whole(n) if n != i128::MIN => Whole(n.abs()),
                _ => Real(x.abs()),
            },
            ("floor", 1) => first.round(f64::floor),
            ("ceil", 1) => first.round(f64::ceil),
            ("round", 1) => first.round(f64::round),
            ("round", 2) => {
                let f = 10f64.powi(y.clamp(-15.0, 15.0) as i32);
                Real((x * f).round() / f)
            }
            ("ln", 1) => Real(x.ln()),
            ("log" | "log10", 1) => Real(x.log10()),
            ("log2", 1) => Real(x.log2()),
            ("log", 2) => Real(x.log(y)),
            ("exp", 1) => Real(x.exp()),
            ("sin", 1) => Real(x.sin()),
            ("cos", 1) => Real(x.cos()),
            ("tan", 1) => Real(x.tan()),
            ("asin", 1) => Real(x.asin()),
            ("acos", 1) => Real(x.acos()),
            ("atan", 1) => Real(x.atan()),
            ("pow", 2) => first.power(values[1]),
            ("mod", 2) => first.with(values[1], i128::checked_rem, |a, b| a % b),
            ("min", _) => pick(values, false),
            ("max", _) => pick(values, true),
            ("sum", _) => total(values),
            ("avg" | "mean", n) => Real(total(values).real() / n as f64),
            _ => return Err(format!("\"{name}\" is not known here, or has the wrong number of values.")),
        })
    }
}

/// 0.1 + 0.2 is shown as 0.3: fifteen digits are what a computer number really holds.
pub fn show(value: Number) -> String {
    let value = match value {
        Whole(n) => return n.to_string(),
        Real(x) => x,
    };
    if value == 0.0 {
        return "0".into();
    }
    let size = value.abs().log10().floor() as i32;
    if !(-7..15).contains(&size) {
        let text = format!("{value:.14e}");
        let (digits, power) = text.split_once('e').unwrap_or((&text, "0"));
        let digits = if digits.contains('.') { digits.trim_end_matches('0').trim_end_matches('.') } else { digits };
        return format!("{digits}e{power}");
    }
    let places = (14 - size).clamp(0, 20) as usize;
    let text = format!("{value:.places$}");
    if text.contains('.') { text.trim_end_matches('0').trim_end_matches('.').to_string() } else { text }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sums_are_right() {
        for (text, expected) in [
            ("12 * (3 + 4) / 2", "42"),
            ("0.1 + 0.2", "0.3"),
            ("-2^2", "-4"),
            ("2^3^2", "512"),
            ("2^-1", "0.5"),
            ("10 % 3", "1"),
            ("20% * 50", "10"),
            ("50 * 20%", "10"),
            ("1,000 + 1", "1001"),
            ("max(1,200, 3)", "200"),
            ("min(4, 2, 3)", "2"),
            ("round(2.346, 2)", "2.35"),
            ("sqrt(16) + abs(-3)", "7"),
            ("2(3+4)", "14"),
            ("2pi", "6.28318530717959"),
            ("5!", "120"),
            ("30!", "265252859812191058636308480000000"),
            ("1e3 + 1", "1001"),
            ("1e-9", "1e-9"),
            ("3 × 4 ÷ 2 − 1", "5"),
            ("123456789 * 987654321", "121932631112635269"),
            ("2**100", "1267650600228229401496703205376"),
            ("2^64 - 1", "18446744073709551615"),
            ("7 / 2", "3.5"),
            ("--3", "3"),
            ("avg(1,2,3)", "2"),
            ("log2(8) + log10(100)", "5"),
            ("1e300*1e5", "1e305"),
            ("1/3", "0.333333333333333"),
            ("100000000000000000000000000000000000000 * 10", "1e39"),
        ] {
            assert_eq!(calculate(text).map(show).unwrap_or_else(|e| e), expected, "{text}");
        }
    }

    #[test]
    fn nonsense_is_an_error_and_not_a_guess() {
        for bad in [
            "",
            "1 +",
            "(1",
            "1)",
            "2 * x",
            "1/0",
            "sqrt(-1)",
            "foo(2)",
            "1..2",
            "system('x')",
            "9^9^9^9",
            "=1",
            "5 mod 0",
            "mod(5, 0)",
            "171!",
            "2.5!",
            "pow(2)",
        ] {
            assert!(calculate(bad).is_err(), "{bad}");
        }
        assert!(calculate(&"(".repeat(4_000)).is_err());
        assert!(calculate(&"-".repeat(4_000)).is_err());
    }
}
