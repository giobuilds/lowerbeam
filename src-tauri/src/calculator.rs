//! `calculate`: arithmetic, percentages and unit conversion for Chat.
//!
//! Small models get these wrong and say so with confidence. Numbers are kept
//! as fractions while they fit, so a long product is right to its last digit
//! and 0.1 + 0.2 is 0.3. A result that had to be rounded is called "about".
//! What can be read in two ways is refused with how to write it, never guessed.

use serde_json::Value;

const MAX_CHARS: usize = 300;
const MAX_DEPTH: usize = 40;
/// A longer expression is not repeated in the result, which is one short line.
const REPEATED_CHARS: usize = 120;

#[derive(Clone, Copy, Debug)]
enum Num {
    /// Numerator and denominator, in lowest terms, the second one above zero.
    Exact(i128, i128),
    Float(f64),
}
use Num::{Exact, Float};

const OUT_OF_RANGE: &str = "The result is too large, or is not a number.";
const BY_ZERO: &str = "That divides by zero.";

fn gcd(a: i128, b: i128) -> i128 {
    let (mut a, mut b) = (a.unsigned_abs(), b.unsigned_abs());
    while b != 0 {
        (a, b) = (b, a % b);
    }
    i128::try_from(a).unwrap_or(1).max(1)
}

fn exact(n: i128, d: i128) -> Option<Num> {
    let by = gcd(n, d);
    let (n, d) = (n / by, d / by);
    if d < 0 { Some(Exact(n.checked_neg()?, d.checked_neg()?)) } else { Some(Exact(n, d)) }
}

fn float(value: f64) -> Result<Num, String> {
    if value.is_finite() { Ok(Float(value)) } else { Err(OUT_OF_RANGE.into()) }
}

impl Num {
    fn value(self) -> f64 {
        match self {
            Exact(n, d) => n as f64 / d as f64,
            Float(value) => value,
        }
    }

    fn is_zero(self) -> bool {
        self.value() == 0.0
    }

    /// Exactly where that fits, and otherwise as floating point.
    fn with(self, other: Num, exactly: impl Fn((i128, i128), (i128, i128)) -> Option<Num>, nearly: impl Fn(f64, f64) -> f64) -> Result<Num, String> {
        if let (Exact(a, b), Exact(c, d)) = (self, other) {
            if let Some(result) = exactly((a, b), (c, d)) {
                return Ok(result);
            }
        }
        float(nearly(self.value(), other.value()))
    }

    fn add(self, other: Num) -> Result<Num, String> {
        self.with(other, |(a, b), (c, d)| exact(a.checked_mul(d)?.checked_add(c.checked_mul(b)?)?, b.checked_mul(d)?), |a, b| a + b)
    }

    fn neg(self) -> Result<Num, String> {
        self.mul(Exact(-1, 1))
    }

    fn mul(self, other: Num) -> Result<Num, String> {
        self.with(
            other,
            |(a, b), (c, d)| {
                // Shortened crosswise first, so that less of it overflows.
                let (one, two) = (gcd(a, d), gcd(c, b));
                exact((a / one).checked_mul(c / two)?, (b / two).checked_mul(d / one)?)
            },
            |a, b| a * b,
        )
    }

    fn div(self, other: Num) -> Result<Num, String> {
        if other.is_zero() {
            return Err(BY_ZERO.into());
        }
        match other {
            Exact(n, d) => match exact(d, n) {
                Some(turned) => self.mul(turned),
                None => float(self.value() / other.value()),
            },
            Float(value) => float(self.value() / value),
        }
    }

    fn floor(self) -> Num {
        match self {
            Exact(n, d) => Exact(n.div_euclid(d), 1),
            Float(value) => Float(value.floor()),
        }
    }

    /// What is left of a division, with the sign of the divisor.
    fn remainder(self, other: Num) -> Result<Num, String> {
        self.add(other.mul(self.div(other)?.floor())?.neg()?)
    }

    fn pow(self, power: Num) -> Result<Num, String> {
        if self.is_zero() && power.value() < 0.0 {
            return Err(BY_ZERO.into());
        }
        if let (Exact(n, d), Exact(times, 1)) = (self, power) {
            let whole = u32::try_from(times.unsigned_abs()).ok().and_then(|times| Some((n.checked_pow(times)?, d.checked_pow(times)?)));
            if let Some(result) = whole.and_then(|(n, d)| if times < 0 { exact(d, n) } else { exact(n, d) }) {
                return Ok(result);
            }
        }
        float(self.value().powf(power.value()))
    }

    fn sqrt(self) -> Result<Num, String> {
        if self.value() < 0.0 {
            return Err("There is no square root of a negative number.".into());
        }
        if let Exact(n, d) = self {
            let (a, b) = (n.isqrt(), d.isqrt());
            if a * a == n && b * b == d {
                return Ok(Exact(a, b));
            }
        }
        float(self.value().sqrt())
    }

    /// As text, and whether that is the whole of it.
    fn shown(self) -> (String, bool) {
        if let Exact(n, d) = self {
            if let Some(text) = decimal(n, d) {
                return (text, true);
            }
        }
        (rounded(self.value()), false)
    }
}

/// A fraction that ends as a decimal, in full.
fn decimal(n: i128, d: i128) -> Option<String> {
    let mut places = 0usize;
    let mut scale = 1i128;
    while scale % d != 0 {
        places += 1;
        if places > 18 {
            return None;
        }
        scale *= 10;
    }
    let digits = n.checked_mul(scale / d)?;
    if places == 0 {
        return Some(digits.to_string());
    }
    let text = format!("{:0>width$}", digits.unsigned_abs(), width = places + 1);
    let (whole, part) = text.split_at(text.len() - places);
    Some(format!("{}{whole}.{part}", if n < 0 { "-" } else { "" }))
}

/// Twelve digits that count, which is short of where floating point errs.
fn rounded(value: f64) -> String {
    let short = format!("{value:.11e}");
    let (digits, power) = short.split_once('e').unwrap_or((&short, "0"));
    let power: i32 = power.parse().unwrap_or(0);
    let trim = |text: &str| if text.contains('.') { text.trim_end_matches('0').trim_end_matches('.').to_string() } else { text.to_string() };
    if (-6..=15).contains(&power) {
        trim(&format!("{:.*}", (11 - power).max(0) as usize, short.parse::<f64>().unwrap_or(value)))
    } else {
        format!("{}e{power}", trim(digits))
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Number(String),
    Name(String),
    Sign(char),
}

fn tokens(text: &str) -> Result<Vec<Token>, String> {
    let chars: Vec<char> = text.chars().collect();
    let mut found = Vec::new();
    let mut at = 0;
    while at < chars.len() {
        let start = at;
        let c = chars[at];
        at += 1;
        match c {
            c if c.is_whitespace() => {}
            // The amount is what counts, and there is no conversion between them.
            '$' | '€' | '£' => {}
            '0'..='9' | '.' => {
                while chars.get(at).is_some_and(|c| c.is_ascii_digit() || matches!(c, '.' | ',')) {
                    at += 1;
                }
                let mut number = plain_number(&chars[start..at].iter().collect::<String>())?;
                let sign = usize::from(matches!(chars.get(at + 1), Some('+' | '-')));
                if matches!(chars.get(at), Some('e' | 'E')) && chars.get(at + 1 + sign).is_some_and(char::is_ascii_digit) {
                    let from = at;
                    at += 1 + sign;
                    while chars.get(at).is_some_and(char::is_ascii_digit) {
                        at += 1;
                    }
                    number.extend(&chars[from..at]);
                }
                found.push(Token::Number(number));
            }
            '*' if chars.get(at) == Some(&'*') => {
                at += 1;
                found.push(Token::Sign('^'));
            }
            '+' | '*' | '/' | '^' | '%' | '(' | ')' | '-' => found.push(Token::Sign(c)),
            '×' | '·' | '⋅' => found.push(Token::Sign('*')),
            '÷' => found.push(Token::Sign('/')),
            '−' | '–' => found.push(Token::Sign('-')),
            'π' => found.push(Token::Name("pi".into())),
            c if c.is_alphabetic() => {
                while chars.get(at).is_some_and(|c| c.is_alphanumeric()) {
                    at += 1;
                }
                let name = chars[start..at].iter().collect::<String>().to_lowercase();
                found.push(if name == "x" { Token::Sign('*') } else { Token::Name(name) });
            }
            other => return Err(format!("“{other}” cannot be used in a calculation.")),
        }
    }
    Ok(found)
}

/// Commas may only part thousands: 3,5 could be a decimal or two numbers.
fn plain_number(text: &str) -> Result<String, String> {
    let (whole, part) = text.split_once('.').unwrap_or((text, ""));
    let mut groups = whole.split(',');
    let first = groups.next().unwrap_or("");
    let grouped = !whole.contains(',') || ((1..=3).contains(&first.len()) && groups.all(|group| group.len() == 3));
    if !grouped || part.contains(['.', ',']) || (whole.is_empty() && part.is_empty()) {
        return Err(format!("“{text}” is not a number. Write decimals with a point, such as 3.5, and give a function one number."));
    }
    Ok(text.replace(',', ""))
}

fn number(text: &str) -> Result<Num, String> {
    let exactly = || {
        let (mantissa, power) = text.split_once(['e', 'E']).unwrap_or((text, "0"));
        let (whole, part) = mantissa.split_once('.').unwrap_or((mantissa, ""));
        let digits: i128 = format!("0{whole}{part}").parse().ok()?;
        let power = power.parse::<i32>().ok()?.checked_sub(i32::try_from(part.len()).ok()?)?;
        let scale = 10i128.checked_pow(power.unsigned_abs())?;
        if power < 0 { exact(digits, scale) } else { exact(digits.checked_mul(scale)?, 1) }
    };
    exactly().map_or_else(|| float(text.parse().map_err(|_| format!("“{text}” is not a number."))?), Ok)
}

/// A value, and whether it was written as a percentage and nothing more.
type Part = (Num, bool);

struct Parser {
    tokens: Vec<Token>,
    at: usize,
    depth: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.at)
    }

    fn takes(&mut self, token: &Token) -> bool {
        let is = self.peek() == Some(token);
        self.at += usize::from(is);
        is
    }

    fn sign(&mut self, sign: char) -> bool {
        self.takes(&Token::Sign(sign))
    }

    fn name(&mut self, name: &str) -> bool {
        self.takes(&Token::Name(name.into()))
    }

    fn deeper<T>(&mut self, parse: impl FnOnce(&mut Self) -> Result<T, String>) -> Result<T, String> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err("That is nested too deeply. Do it in parts.".into());
        }
        let result = parse(self);
        self.depth -= 1;
        result
    }

    fn sum(&mut self) -> Result<Part, String> {
        let (mut total, mut percent) = self.product()?;
        loop {
            let minus = self.sign('-');
            if !minus && !self.sign('+') {
                return Ok((total, percent));
            }
            let (mut next, share) = self.product()?;
            // 200 + 10% is 220, as on any pocket calculator.
            if share && !percent {
                next = total.mul(next)?;
            }
            percent &= share;
            total = total.add(if minus { next.neg()? } else { next })?;
        }
    }

    fn product(&mut self) -> Result<Part, String> {
        let (mut total, mut percent) = self.signed()?;
        loop {
            total = if self.sign('*') || self.name("of") {
                total.mul(self.signed()?.0)?
            } else if self.sign('/') {
                total.div(self.signed()?.0)?
            } else if self.name("mod") {
                total.remainder(self.signed()?.0)?
            } else {
                return Ok((total, percent));
            };
            percent = false;
        }
    }

    fn signed(&mut self) -> Result<Part, String> {
        if self.sign('-') {
            let (value, percent) = self.deeper(Self::signed)?;
            return Ok((value.neg()?, percent));
        }
        if self.sign('+') {
            return self.deeper(Self::signed);
        }
        let base = self.single()?;
        if self.sign('^') {
            let (power, _) = self.deeper(Self::signed)?;
            return Ok((base.pow(power)?, false));
        }
        if !self.sign('%') {
            return Ok((base, false));
        }
        if matches!(self.peek(), Some(Token::Number(_) | Token::Sign('('))) {
            return Err("Write “15% of 200” for a percentage, or “17 mod 5” for a remainder.".into());
        }
        Ok((base.div(Exact(100, 1))?, true))
    }

    fn single(&mut self) -> Result<Num, String> {
        let token = self.peek().cloned();
        self.at += 1;
        match token {
            Some(Token::Number(text)) => number(&text),
            Some(Token::Sign('(')) => self.bracketed(),
            Some(Token::Name(name)) => match name.as_str() {
                "pi" => Ok(Float(std::f64::consts::PI)),
                "e" => Ok(Float(std::f64::consts::E)),
                _ => {
                    let function = function(&name).ok_or_else(|| {
                        format!("“{name}” is not known here. Give a unit in from and to, not in the expression. Functions: sqrt, abs, round, floor, ceil, ln, log, exp, sin, cos, tan.")
                    })?;
                    if !self.sign('(') {
                        return Err(format!("Write {name} with brackets, such as {name}(2)."));
                    }
                    function(self.bracketed()?)
                }
            },
            Some(Token::Sign(sign)) => Err(format!("A number is missing before “{sign}”.")),
            None => Err("The calculation is not complete.".into()),
        }
    }

    fn bracketed(&mut self) -> Result<Num, String> {
        let (value, _) = self.deeper(Self::sum)?;
        if self.sign(')') { Ok(value) } else { Err("A closing bracket is missing.".into()) }
    }
}

type Function = fn(Num) -> Result<Num, String>;

fn function(name: &str) -> Option<Function> {
    /// To fifteen places, so that sin(pi) is 0.
    fn wave(value: f64) -> Result<Num, String> {
        float((value * 1e15).round() / 1e15)
    }
    fn logarithm(value: Num, of: fn(f64) -> f64) -> Result<Num, String> {
        if value.value() > 0.0 { float(of(value.value())) } else { Err("A logarithm needs a number above zero.".into()) }
    }
    Some(match name {
        "sqrt" => Num::sqrt,
        "abs" => |x| if x.value() < 0.0 { x.neg() } else { Ok(x) },
        // Half goes away from zero, as people do it.
        "round" => |x| {
            let half = Exact(1, 2);
            if x.value() < 0.0 { x.neg()?.add(half)?.floor().neg() } else { Ok(x.add(half)?.floor()) }
        },
        "floor" => |x| Ok(x.floor()),
        "ceil" => |x| x.neg()?.floor().neg(),
        "exp" => |x| float(x.value().exp()),
        "ln" => |x| logarithm(x, f64::ln),
        "log" => |x| logarithm(x, f64::log10),
        "sin" => |x| wave(x.value().sin()),
        "cos" => |x| wave(x.value().cos()),
        "tan" => |x| wave(x.value().tan()),
        _ => return None,
    })
}

fn evaluate(expression: &str) -> Result<Num, String> {
    if expression.trim().is_empty() {
        return Err("Give a calculation in expression, such as (3 + 4) * 2.".into());
    }
    if expression.chars().count() > MAX_CHARS {
        return Err(format!("That is longer than {MAX_CHARS} characters. Do it in parts."));
    }
    let mut parser = Parser { tokens: tokens(expression)?, at: 0, depth: 0 };
    let (value, _) = parser.sum()?;
    match parser.peek() {
        None => Ok(value),
        Some(Token::Sign(')')) => Err("There is a closing bracket too many.".into()),
        Some(Token::Name(name)) => Err(format!("“{name}” is not expected there. Give a unit in from and to, not in the expression.")),
        Some(_) => Err("Something is missing between two numbers, such as * to multiply.".into()),
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Length,
    Mass,
    Volume,
    Time,
    Storage,
    Temperature,
}

/// What one of it is in the kind's own unit: a fraction, or for a temperature
/// what to add first and then multiply by to have kelvin.
struct Unit {
    kind: Kind,
    shown: &'static str,
    /// Lower case. Those that differ only in capitals are in `EXACTLY`.
    names: &'static str,
    size: (i128, i128),
    plus: (i128, i128),
}

const fn unit(kind: Kind, shown: &'static str, names: &'static str, n: i128, d: i128) -> Unit {
    Unit { kind, shown, names, size: (n, d), plus: (0, 1) }
}

const UNITS: &[Unit] = &[
    unit(Kind::Length, "nm", "nm nanometer nanometre", 1, 1_000_000_000),
    unit(Kind::Length, "µm", "um µm μm micron micrometer micrometre", 1, 1_000_000),
    unit(Kind::Length, "mm", "mm millimeter millimetre", 1, 1000),
    unit(Kind::Length, "cm", "cm centimeter centimetre", 1, 100),
    unit(Kind::Length, "m", "m meter metre", 1, 1),
    unit(Kind::Length, "km", "km kilometer kilometre", 1000, 1),
    unit(Kind::Length, "in", "in inch inche \"", 254, 10_000),
    unit(Kind::Length, "ft", "ft foot feet '", 3048, 10_000),
    unit(Kind::Length, "yd", "yd yard", 9144, 10_000),
    unit(Kind::Length, "mi", "mi mile", 1_609_344, 1000),
    unit(Kind::Length, "nautical miles", "nmi nautical_mile", 1852, 1),
    unit(Kind::Mass, "µg", "ug µg μg mcg microgram", 1, 1_000_000_000),
    unit(Kind::Mass, "mg", "mg milligram", 1, 1_000_000),
    unit(Kind::Mass, "g", "g gram gramme", 1, 1000),
    unit(Kind::Mass, "kg", "kg kilo kilogram", 1, 1),
    unit(Kind::Mass, "tonnes", "t tonne metric_ton", 1000, 1),
    unit(Kind::Mass, "oz", "oz ounce", 45_359_237, 1_600_000_000),
    unit(Kind::Mass, "lb", "lb pound", 45_359_237, 100_000_000),
    unit(Kind::Mass, "st", "st stone", 45_359_237 * 14, 100_000_000),
    unit(Kind::Mass, "US tons", "short_ton us_ton", 45_359_237 * 2000, 100_000_000),
    unit(Kind::Mass, "UK tons", "long_ton uk_ton imperial_ton", 45_359_237 * 2240, 100_000_000),
    // In millilitres.
    unit(Kind::Volume, "ml", "ml milliliter millilitre cc cm3 cm³ cubic_centimeter cubic_centimetre", 1, 1),
    unit(Kind::Volume, "cl", "cl centiliter centilitre", 10, 1),
    unit(Kind::Volume, "dl", "dl deciliter decilitre", 100, 1),
    unit(Kind::Volume, "l", "l liter litre dm3 dm³", 1000, 1),
    unit(Kind::Volume, "m³", "m3 m³ cubic_meter cubic_metre", 1_000_000, 1),
    unit(Kind::Volume, "US teaspoons", "tsp teaspoon us_teaspoon", 492_892_159_375, 100_000_000_000),
    unit(Kind::Volume, "US tablespoons", "tbsp tablespoon us_tablespoon", 1_478_676_478_125, 100_000_000_000),
    unit(Kind::Volume, "US fl oz", "fl_oz floz fluid_ounce us_fl_oz us_fluid_ounce", 295_735_295_625, 10_000_000_000),
    unit(Kind::Volume, "US cups", "cup us_cup", 2_365_882_365, 10_000_000),
    unit(Kind::Volume, "US pints", "pt pint us_pint", 473_176_473, 1_000_000),
    unit(Kind::Volume, "US quarts", "qt quart us_quart", 946_352_946, 1_000_000),
    unit(Kind::Volume, "US gallons", "gal gallon us_gallon", 3_785_411_784, 1_000_000),
    unit(Kind::Volume, "UK fl oz", "uk_fl_oz uk_fluid_ounce imperial_fluid_ounce", 284_130_625, 10_000_000),
    unit(Kind::Volume, "UK pints", "uk_pint imperial_pint", 56_826_125, 100_000),
    unit(Kind::Volume, "UK gallons", "uk_gallon imperial_gallon", 454_609, 100),
    unit(Kind::Time, "ns", "ns nanosecond", 1, 1_000_000_000),
    unit(Kind::Time, "µs", "us µs μs microsecond", 1, 1_000_000),
    unit(Kind::Time, "ms", "ms millisecond", 1, 1000),
    unit(Kind::Time, "s", "s sec second", 1, 1),
    unit(Kind::Time, "min", "min minute", 60, 1),
    unit(Kind::Time, "h", "h hr hour", 3600, 1),
    unit(Kind::Time, "days", "d day", 86_400, 1),
    unit(Kind::Time, "weeks", "wk week", 604_800, 1),
    unit(Kind::Time, "years of 365 days", "y yr year", 31_536_000, 1),
    unit(Kind::Storage, "bits", "bit", 1, 8),
    unit(Kind::Storage, "kbit", "kbit kilobit", 125, 1),
    unit(Kind::Storage, "Mbit", "mbit megabit", 125_000, 1),
    unit(Kind::Storage, "Gbit", "gbit gigabit", 125_000_000, 1),
    unit(Kind::Storage, "Tbit", "tbit terabit", 125_000_000_000, 1),
    unit(Kind::Storage, "bytes", "b byte", 1, 1),
    unit(Kind::Storage, "kB", "kb kilobyte", 1000, 1),
    unit(Kind::Storage, "MB", "mb megabyte", 1_000_000, 1),
    unit(Kind::Storage, "GB", "gb gigabyte", 1_000_000_000, 1),
    unit(Kind::Storage, "TB", "tb terabyte", 1_000_000_000_000, 1),
    unit(Kind::Storage, "PB", "pb petabyte", 1_000_000_000_000_000, 1),
    unit(Kind::Storage, "KiB", "kib kibibyte", 1 << 10, 1),
    unit(Kind::Storage, "MiB", "mib mebibyte", 1 << 20, 1),
    unit(Kind::Storage, "GiB", "gib gibibyte", 1 << 30, 1),
    unit(Kind::Storage, "TiB", "tib tebibyte", 1 << 40, 1),
    unit(Kind::Storage, "PiB", "pib pebibyte", 1 << 50, 1),
    Unit { kind: Kind::Temperature, shown: "°C", names: "c °c celsius centigrade degree_celsius", size: (1, 1), plus: (27_315, 100) },
    Unit { kind: Kind::Temperature, shown: "°F", names: "f °f fahrenheit degree_fahrenheit", size: (5, 9), plus: (45_967, 100) },
    Unit { kind: Kind::Temperature, shown: "K", names: "k kelvin", size: (1, 1), plus: (0, 1) },
];

/// Capitals tell a megabit from a megabyte.
const EXACTLY: &[(&str, &str)] = &[("Kb", "kbit"), ("Mb", "mbit"), ("Gb", "gbit"), ("Tb", "tbit")];

fn find_unit(name: &str) -> Result<&'static Unit, String> {
    let name = name.trim();
    let wanted = EXACTLY.iter().find(|(written, _)| *written == name).map_or_else(
        || name.to_lowercase().replace('.', "").split_whitespace().collect::<Vec<_>>().join("_").replace("degrees", "degree"),
        |(_, means)| means.to_string(),
    );
    if matches!(wanted.as_str(), "ton" | "tons") {
        return Err("A ton can be three things. Say tonne, US ton or UK ton.".into());
    }
    let named = |wanted: &str| UNITS.iter().find(|unit| unit.names.split(' ').any(|one| one == wanted));
    // As written first: the s of ms and of celsius is not a plural.
    named(&wanted).or_else(|| named(wanted.strip_suffix('s')?)).ok_or_else(|| {
        let name: String = name.chars().take(30).collect();
        format!("The unit “{name}” is not known. There are units of length, mass, volume, time, digital storage and temperature. Currencies are not converted.")
    })
}

fn convert(value: Num, from: &Unit, to: &Unit) -> Result<Num, String> {
    if from.kind != to.kind {
        return Err(format!("{} and {} do not measure the same thing.", from.shown, to.shown));
    }
    let of = |(n, d): (i128, i128)| Exact(n, d);
    let base = value.add(of(from.plus))?.mul(of(from.size))?;
    if from.kind == Kind::Temperature && base.value() < 0.0 {
        return Err("That is below absolute zero.".into());
    }
    base.div(of(to.size))?.add(of(to.plus).neg()?)
}

/// An amount and no more: 5, -40 or 3/4. A model that converts in the expression
/// and names the units as well would have it converted twice.
fn is_amount(expression: &str) -> bool {
    let tokens = tokens(expression).unwrap_or_default();
    let unsigned = tokens.strip_prefix(&[Token::Sign('-')]).unwrap_or(&tokens);
    matches!(unsigned, [Token::Number(_)] | [Token::Number(_), Token::Sign('/'), Token::Number(_)])
}

/// The one line `calculate` answers with, or why it cannot.
pub fn calculate(args: &Value) -> Result<String, String> {
    let text = |name: &str| match args.get(name) {
        Some(Value::String(text)) => text.trim().to_string(),
        // Some models give a bare number.
        Some(Value::Number(number)) => number.to_string(),
        _ => String::new(),
    };
    let (expression, from, to) = (text("expression"), text("from"), text("to"));
    let value = evaluate(&expression)?;
    let (number, whole) = value.shown();
    let equals = |whole: bool| if whole { "=" } else { "is about" };
    let sum = if expression.chars().count() > REPEATED_CHARS {
        format!("The result {} {number}", if whole { "is" } else { "is about" })
    } else {
        format!("{expression} {} {number}", equals(whole))
    };
    if from.is_empty() && to.is_empty() {
        return Ok(sum);
    }
    if from.is_empty() || to.is_empty() {
        return Err("Give both from and to for a conversion, or neither.".into());
    }
    let (from, to) = (find_unit(&from)?, find_unit(&to)?);
    if !is_amount(&expression) {
        return Err(format!("With from and to, give only the amount in {} as the expression, such as 350. The conversion is done for you.", from.shown));
    }
    let (converted, exactly) = convert(value, from, to)?.shown();
    Ok(format!("{number} {} {} {converted} {}", from.shown, equals(whole && exactly), to.shown))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn of(expression: &str) -> String {
        match evaluate(expression) {
            Ok(value) => {
                let (text, whole) = value.shown();
                if whole { text } else { format!("~{text}") }
            }
            Err(why) => format!("! {why}"),
        }
    }

    fn to(value: &str, from: &str, to: &str) -> String {
        calculate(&json!({ "expression": value, "from": from, "to": to })).unwrap_or_else(|why| format!("! {why}"))
    }

    #[test]
    fn operators_bind_as_in_school() {
        for (expression, result) in [
            ("2 + 3 * 4", "14"),
            ("(2 + 3) * 4", "20"),
            ("10 - 4 - 3", "3"),
            ("100 / 10 / 2", "5"),
            ("2 ^ 3 ^ 2", "512"),
            ("2 ** 10", "1024"),
            ("-2 ^ 2", "-4"),
            ("2 ^ -2", "0.25"),
            ("3 * -4", "-12"),
            ("17 mod 5", "2"),
            ("-7 mod 3", "2"),
            ("6 × 7 ÷ 2 − 1", "20"),
            ("3 x 4", "12"),
            ("$1,250.50 * 2", "2501"),
            ("1.5e3 + .5", "1500.5"),
        ] {
            assert_eq!(of(expression), result, "{expression}");
        }
    }

    #[test]
    fn a_result_is_exact_where_it_can_be_and_says_about_where_not() {
        for (expression, result) in [
            ("0.1 + 0.2", "0.3"),
            ("123456789123 * 987654321987", "121932631355968601347401"),
            ("2 ^ 100", "1267650600228229401496703205376"),
            ("1 / 3 * 3", "1"),
            ("10 / 4", "2.5"),
            ("-1 / 8", "-0.125"),
            ("1 / 3", "~0.333333333333"),
            ("2 / 3 * 1000000", "~666666.666667"),
            ("2 ^ 200", "~1.60693804426e60"),
            ("1 / 3000000000", "~3.33333333333e-10"),
            ("sqrt(16) + sqrt(2.25)", "5.5"),
            ("sqrt(2)", "~1.41421356237"),
            ("round(2.5) + round(-2.5) + ceil(1.2) + floor(-1.2)", "0"),
            ("abs(-3) + sin(pi) + log(1000) + ln(e)", "~7"),
        ] {
            assert_eq!(of(expression), result, "{expression}");
        }
    }

    #[test]
    fn a_percentage_is_of_what_it_is_added_to() {
        for (expression, result) in [
            ("15% of 80", "12"),
            ("80 * 15%", "12"),
            ("200 + 10%", "220"),
            ("200 - 10%", "180"),
            ("100 + 10% + 10%", "121"),
            ("5% + 3%", "0.08"),
            ("200 + 10% * 50", "205"),
            ("45 / 60 * 100", "75"),
        ] {
            assert_eq!(of(expression), result, "{expression}");
        }
        assert!(of("15 % 200").contains("17 mod 5"), "a remainder or a share: it is not guessed");
    }

    #[test]
    fn what_cannot_be_worked_out_says_why() {
        for (expression, why) in [
            ("", "Give a calculation"),
            ("1 / 0", "divides by zero"),
            ("5 mod 0", "divides by zero"),
            ("0 ^ -1", "divides by zero"),
            ("10 ^ 400", "too large"),
            ("(-8) ^ 0.5", "not a number"),
            ("sqrt(-1)", "square root"),
            ("ln(0)", "above zero"),
            ("3,5 + 1", "with a point"),
            ("1.2.3", "is not a number"),
            ("log(8,2)", "one number"),
            ("2 (3)", "missing between"),
            ("(1 + 2", "closing bracket is missing"),
            ("1 + 2)", "too many"),
            ("1 +", "not complete"),
            ("* 2", "missing before"),
            ("5 miles", "in from and to"),
            ("system(1)", "is not known"),
            ("sqrt 4", "with brackets"),
            ("1; 2", "cannot be used"),
        ] {
            assert!(of(expression).starts_with("! ") && of(expression).contains(why), "{expression}: {}", of(expression));
        }
        assert!(of(&"1+".repeat(200)).contains("longer than"));
        assert!(of(&format!("{}1{}", "(".repeat(60), ")".repeat(60))).contains("nested too deeply"));
        assert!(of(&format!("{}1", "-".repeat(299))).contains("nested too deeply"));
        assert_eq!(of(&format!("{}1{}", "(".repeat(30), ")".repeat(30))), "1");
    }

    #[test]
    fn units_are_converted_exactly() {
        for (value, from, into, result) in [
            ("5", "miles", "km", "5 mi = 8.04672 km"),
            ("1", "ft", "in", "1 ft = 12 in"),
            ("180", "Pounds", "kilograms", "180 lb = 81.6466266 kg"),
            ("1", "gallon", "liters", "1 US gallons = 3.785411784 l"),
            ("1", "UK pint", "ml", "1 UK pints = 568.26125 ml"),
            ("8", "fl. oz", "cups", "8 US fl oz = 1 US cups"),
            ("90", "minutes", "hours", "90 min = 1.5 h"),
            ("8", "GiB", "GB", "8 GiB = 8.589934592 GB"),
            ("100", "Mb", "MB", "100 Mbit = 12.5 MB"),
            ("100", "mb", "KB", "100 MB = 100000 kB"),
            ("1", "kg", "oz", "1 kg is about 35.2739619496 oz"),
            ("1,250", "g", "kg", "1250 g = 1.25 kg"),
            ("3/4", "cup", "ml", "0.75 US cups = 177.441177375 ml"),
        ] {
            assert_eq!(to(value, from, into), result);
        }
    }

    #[test]
    fn temperatures_have_their_own_zero() {
        for (value, from, into, result) in [
            ("100", "C", "F", "100 °C = 212 °F"),
            ("-40", "fahrenheit", "celsius", "-40 °F = -40 °C"),
            ("98.6", "°F", "degrees Celsius", "98.6 °F = 37 °C"),
            ("0", "K", "°C", "0 K = -273.15 °C"),
        ] {
            assert_eq!(to(value, from, into), result);
        }
        assert!(to("-300", "C", "F").contains("absolute zero"));
    }

    #[test]
    fn a_conversion_that_makes_no_sense_is_refused() {
        assert!(to("1", "km", "kg").contains("do not measure the same"));
        assert!(to("1", "USD", "EUR").contains("Currencies are not converted"));
        assert!(to("1", "ton", "kg").contains("three things"));
        assert!(to("1", "km", "").contains("both from and to"));
        // As a real model called it: converted once here, it would be 80 °C.
        assert!(to("(350 - 32) * 5 / 9", "F", "C").contains("only the amount in °F"));
        assert!(to("26.2 * 1.609", "miles", "km").contains("only the amount in mi"));
    }

    #[test]
    fn a_bare_number_is_taken_and_the_answer_stays_short() {
        assert_eq!(calculate(&json!({ "expression": 5, "from": "km", "to": "m" })).unwrap(), "5 km = 5000 m");
        assert_eq!(calculate(&json!({ "expression": "1 + 1", "from": null })).unwrap(), "1 + 1 = 2");
        let long = calculate(&json!({ "expression": format!("1{}", " + 1".repeat(70)) })).unwrap();
        assert_eq!(long, "The result is 71");
        for unit in UNITS {
            let line = calculate(&json!({ "expression": format!("{}/7", "9".repeat(110)), "from": unit.names.split(' ').next(), "to": unit.names.split(' ').next() })).unwrap();
            assert!(line.chars().count() <= 300, "{line}");
        }
    }

    #[test]
    fn a_unit_has_one_name_and_one_meaning() {
        let names: Vec<&str> = UNITS.iter().flat_map(|unit| unit.names.split(' ')).collect();
        for name in &names {
            assert_eq!(names.iter().filter(|other| *other == name).count(), 1, "{name}");
            assert_eq!(*name, name.to_lowercase(), "names are looked up in lower case");
        }
    }
}
