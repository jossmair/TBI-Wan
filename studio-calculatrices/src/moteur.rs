use std::f64::consts::{E, PI};

const MAX_INPUT: usize = 8192;
const MAX_NESTING: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Token<'a> {
    Number(f64),
    Name(&'a str),
    Plus,
    Minus,
    Multiply,
    Divide,
    Power,
    Open,
    Close,
    Comma,
    End,
}

#[derive(Debug, PartialEq)]
pub enum Error {
    Syntax,
    Math,
}

struct Parser<'a> {
    input: &'a str,
    token: Token<'a>,
    angle_scale: f64,
    random_state: u32,
}

pub fn evaluate(input: &str, angle_mode: u32, seed: u32) -> Result<f64, Error> {
    if input.len() > MAX_INPUT || !input.is_ascii() {
        return Err(Error::Syntax);
    }
    let mut parser = Parser {
        input,
        token: Token::End,
        angle_scale: match angle_mode {
            1 => PI / 180.0,
            2 => PI / 200.0,
            _ => 1.0,
        },
        random_state: seed.max(1),
    };
    parser.advance()?;
    let value = parser.sum(0)?;
    if parser.token != Token::End {
        return Err(Error::Syntax);
    }
    if value.is_finite() {
        Ok(value)
    } else {
        Err(Error::Math)
    }
}

impl<'a> Parser<'a> {
    fn advance(&mut self) -> Result<(), Error> {
        self.input = self.input.trim_ascii_start();
        let Some(&first) = self.input.as_bytes().first() else {
            self.token = Token::End;
            return Ok(());
        };

        let (token, len) = match first {
            b'0'..=b'9' | b'.' => {
                let len = number_length(self.input.as_bytes());
                let value = self.input[..len].parse().map_err(|_| Error::Syntax)?;
                (Token::Number(value), len)
            }
            b'A'..=b'Z' | b'a'..=b'z' => {
                let len = self
                    .input
                    .bytes()
                    .take_while(u8::is_ascii_alphabetic)
                    .count();
                (Token::Name(&self.input[..len]), len)
            }
            b'*' if self.input.starts_with("**") => (Token::Power, 2),
            b'^' => (Token::Power, 1),
            b'+' => (Token::Plus, 1),
            b'-' => (Token::Minus, 1),
            b'*' => (Token::Multiply, 1),
            b'/' => (Token::Divide, 1),
            b'(' => (Token::Open, 1),
            b')' => (Token::Close, 1),
            b',' => (Token::Comma, 1),
            _ => return Err(Error::Syntax),
        };
        self.token = token;
        self.input = &self.input[len..];
        Ok(())
    }

    fn take(&mut self, token: Token<'_>) -> Result<bool, Error> {
        if self.token != token {
            return Ok(false);
        }
        self.advance()?;
        Ok(true)
    }

    fn sum(&mut self, depth: usize) -> Result<f64, Error> {
        let mut value = self.product(depth)?;
        loop {
            if self.take(Token::Plus)? {
                value += self.product(depth)?;
            } else if self.take(Token::Minus)? {
                value -= self.product(depth)?;
            } else {
                return Ok(value);
            }
        }
    }

    fn product(&mut self, depth: usize) -> Result<f64, Error> {
        let mut value = self.signed_power(depth)?;
        loop {
            if self.take(Token::Divide)? {
                value /= self.signed_power(depth)?;
            } else if self.take(Token::Multiply)?
                || matches!(self.token, Token::Open | Token::Name(_))
            {
                value *= self.signed_power(depth)?;
            } else {
                return Ok(value);
            }
        }
    }

    fn signed_power(&mut self, depth: usize) -> Result<f64, Error> {
        if depth >= MAX_NESTING {
            return Err(Error::Syntax);
        }
        if self.take(Token::Minus)? {
            return Ok(-self.signed_power(depth + 1)?);
        }
        if self.take(Token::Plus)? {
            return self.signed_power(depth + 1);
        }
        let base = self.atom(depth)?;
        if self.take(Token::Power)? {
            return Ok(base.powf(self.signed_power(depth + 1)?));
        }
        Ok(base)
    }

    fn atom(&mut self, depth: usize) -> Result<f64, Error> {
        let value = match self.token {
            Token::Number(value) => {
                self.advance()?;
                value
            }
            Token::Open => {
                self.advance()?;
                let value = self.sum(depth + 1)?;
                if !self.take(Token::Close)? {
                    return Err(Error::Syntax);
                }
                value
            }
            Token::Name(name) => {
                self.advance()?;
                match name.to_ascii_lowercase().as_str() {
                    "pi" => PI,
                    "e" => E,
                    function => self.call(function, depth + 1)?,
                }
            }
            _ => return Err(Error::Syntax),
        };
        Ok(value)
    }

    fn call(&mut self, name: &str, depth: usize) -> Result<f64, Error> {
        if !self.take(Token::Open)? {
            return Err(Error::Syntax);
        }
        if name == "random" && self.take(Token::Close)? {
            return Ok(self.random());
        }
        let x = self.sum(depth)?;
        let second = if self.take(Token::Comma)? {
            Some(self.sum(depth)?)
        } else {
            None
        };
        if !self.take(Token::Close)? {
            return Err(Error::Syntax);
        }
        let angle = |n: f64| n * self.angle_scale;
        let inverse_angle = |n: f64| n / self.angle_scale;
        let near_zero = |n: f64| if n.abs() < 1e-12 { 0.0 } else { n };
        let value = match (name, second) {
            ("sin", None) => near_zero(angle(x).sin()),
            ("cos", None) => near_zero(angle(x).cos()),
            ("tan", None) => {
                let radians = angle(x);
                if radians.cos().abs() < 1e-12 {
                    return Err(Error::Math);
                }
                near_zero(radians.tan())
            }
            ("arcsin", None) => inverse_angle(x.asin()),
            ("arccos", None) => inverse_angle(x.acos()),
            ("arctan", None) => inverse_angle(x.atan()),
            ("log", None) => x.log10(),
            ("log", Some(y)) if x > 0.0 && x != 1.0 => y.log(x),
            ("ln", None) => x.ln(),
            ("sqrt", None) => x.sqrt(),
            ("pow", Some(y)) => x.powf(y),
            ("pgcd", Some(y)) => gcd(x, y),
            ("ppcm", Some(y)) => lcm(x, y),
            ("abs", None) => x.abs(),
            ("ent", None) => x.floor(),
            ("entec", None) => x.trunc(),
            ("arrond", y) => {
                let factor = 10_f64.powf(round(y.unwrap_or(0.0)));
                round(x * factor) / factor
            }
            ("fact", None) => factorial(x),
            ("npr", Some(y)) => counting_product(x, y, false),
            ("ncr", Some(y)) => counting_product(x, y, true),
            ("ranint", Some(y)) => {
                let min = x.min(y).ceil();
                let max = x.max(y).floor();
                if min > max || !x.is_finite() || !y.is_finite() {
                    return Err(Error::Math);
                }
                (self.random() * (max - min + 1.0)).floor() + min
            }
            ("pol", Some(y)) => x.hypot(y),
            ("rec", Some(y)) => x * angle(y).cos(),
            _ => return Err(Error::Syntax),
        };
        Ok(value)
    }

    fn random(&mut self) -> f64 {
        let mut value = self.random_state;
        value ^= value << 13;
        value ^= value >> 17;
        value ^= value << 5;
        self.random_state = value;
        f64::from(value) / 4_294_967_296.0
    }
}

fn number_length(bytes: &[u8]) -> usize {
    let digits = |part: &[u8]| part.iter().take_while(|byte| byte.is_ascii_digit()).count();
    let mut end = digits(bytes);
    if bytes.get(end) == Some(&b'.') {
        end += 1 + digits(&bytes[end + 1..]);
    }
    if matches!(bytes.get(end), Some(b'e' | b'E')) {
        let mut exponent = end + 1;
        if matches!(bytes.get(exponent), Some(b'+' | b'-')) {
            exponent += 1;
        }
        let count = digits(&bytes[exponent..]);
        if count > 0 {
            end = exponent + count;
        }
    }
    end
}

fn round(value: f64) -> f64 {
    let lower = value.floor();
    if value - lower >= 0.5 {
        lower + 1.0
    } else {
        lower
    }
}

fn gcd(a: f64, b: f64) -> f64 {
    let (mut a, mut b) = (round(a).abs(), round(b).abs());
    if !a.is_finite() || !b.is_finite() {
        return f64::NAN;
    }
    while b != 0.0 {
        (a, b) = (b, a % b);
    }
    if a == 0.0 { 1.0 } else { a }
}

fn lcm(a: f64, b: f64) -> f64 {
    let (a, b) = (round(a).abs(), round(b).abs());
    if a == 0.0 || b == 0.0 {
        0.0
    } else {
        round(a / gcd(a, b) * b)
    }
}

fn factorial(value: f64) -> f64 {
    match bounded_integer(value, 0, 170) {
        Some(n) => (2..=n).fold(1.0, |result, factor| result * f64::from(factor)),
        None => f64::NAN,
    }
}

fn counting_product(n: f64, k: f64, combinations: bool) -> f64 {
    if k.fract() != 0.0
        || n.fract() != 0.0
        || !(0.0..=170.0).contains(&n)
        || !(0.0..=n).contains(&k)
    {
        return f64::NAN;
    }
    let k = if combinations { k.min(n - k) } else { k };
    (0..k as u32).fold(1.0, |product, index| {
        let i = f64::from(index);
        product * (n - i) / if combinations { i + 1.0 } else { 1.0 }
    })
}

fn bounded_integer(value: f64, min: u32, max: u32) -> Option<u32> {
    (value.fract() == 0.0 && value >= f64::from(min) && value <= f64::from(max))
        .then_some(value as u32)
}

fn fraction(value: f64) -> Option<[f64; 2]> {
    if !value.is_finite() {
        return None;
    }
    if value.fract() == 0.0 {
        return Some([value, 1.0]);
    }
    let (mut h1, mut h2, mut k1, mut k2) = (1.0, 0.0, 0.0, 1.0);
    let mut part = value.abs();
    for _ in 0..24 {
        let integer = part.floor();
        let numerator = integer * h1 + h2;
        let denominator = integer * k1 + k2;
        if denominator > 25_000.0 {
            break;
        }
        (h1, h2, k1, k2) = (numerator, h1, denominator, k1);
        if (value.abs() - numerator / denominator).abs() < 1e-11 {
            let divisor = gcd(numerator, denominator);
            return Some([
                round(numerator / divisor) * value.signum(),
                round(denominator / divisor),
            ]);
        }
        let remainder = part - integer;
        if remainder < 1e-12 {
            break;
        }
        part = remainder.recip();
    }
    None
}

fn radical(value: f64) -> Option<[f64; 2]> {
    let mut inside = bounded_integer(value, 0, 10_000_000)?;
    if inside == 0 {
        return Some([0.0, 1.0]);
    }
    let (mut outside, mut divisor) = (1, 2);
    while divisor * divisor <= inside {
        let square = divisor * divisor;
        while inside.is_multiple_of(square) {
            outside *= divisor;
            inside /= square;
        }
        divisor += 1;
    }
    Some([f64::from(outside), f64::from(inside)])
}

fn prime_factors(value: f64) -> Vec<f64> {
    let value = value.abs();
    if value.fract() != 0.0 || !(2.0..=1e12).contains(&value) {
        return Vec::new();
    }
    let mut number = value as u64;
    let mut factors = Vec::new();
    let mut divisor = 2;
    while divisor * divisor <= number {
        let mut exponent = 0;
        while number.is_multiple_of(divisor) {
            exponent += 1;
            number /= divisor;
        }
        if exponent > 0 {
            factors.extend([divisor as f64, f64::from(exponent)]);
        }
        divisor += if divisor == 2 { 1 } else { 2 };
    }
    if number > 1 {
        factors.extend([number as f64, 1.0]);
    }
    factors
}

fn divisors(value: f64) -> Vec<f64> {
    let Some(number) = bounded_integer(value.abs(), 1, 1_000_000) else {
        return Vec::new();
    };
    let (mut small, mut large) = (Vec::new(), Vec::new());
    for divisor in 1..=number.isqrt() {
        if number.is_multiple_of(divisor) {
            small.push(f64::from(divisor));
            let quotient = number / divisor;
            if quotient != divisor {
                large.push(f64::from(quotient));
            }
        }
    }
    small.extend(large.into_iter().rev());
    small
}

fn euclidean(a: f64, b: f64) -> Option<[f64; 2]> {
    if a.fract() != 0.0 || b.fract() != 0.0 || b == 0.0 {
        return None;
    }
    let remainder = a.rem_euclid(b);
    Some([round((a - remainder) / b), remainder])
}

#[cfg(target_arch = "wasm32")]
mod wasm {
    use super::*;
    use std::cell::RefCell;

    thread_local! {
        static INPUT: RefCell<[u8; MAX_INPUT]> = const { RefCell::new([0; MAX_INPUT]) };
        static RESULT: RefCell<Vec<f64>> = const { RefCell::new(Vec::new()) };
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn input_ptr() -> *mut u8 {
        INPUT.with(|input| input.as_ptr().cast())
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn input_capacity() -> usize {
        MAX_INPUT
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn evaluate_expression(len: usize, angle_mode: u32, seed: u32) -> u32 {
        let value = INPUT.with_borrow(|input| {
            let bytes = input.get(..len).ok_or(Error::Syntax)?;
            let expression = std::str::from_utf8(bytes).map_err(|_| Error::Syntax)?;
            evaluate(expression, angle_mode, seed)
        });
        match value {
            Ok(value) => {
                RESULT.with_borrow_mut(|result| {
                    result.clear();
                    result.push(value);
                });
                0
            }
            Err(Error::Syntax) => 1,
            Err(Error::Math) => 2,
        }
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn calculate_arithmetic(operation: u32, a: f64, b: f64) -> usize {
        let result = match operation {
            0 => fraction(a).map_or_else(Vec::new, Vec::from),
            1 => radical(a).map_or_else(Vec::new, Vec::from),
            2 => prime_factors(a),
            3 => divisors(a),
            4 => euclidean(a, b).map_or_else(Vec::new, Vec::from),
            _ => Vec::new(),
        };
        let len = result.len();
        RESULT.set(result);
        len
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn result_at(index: usize) -> f64 {
        RESULT.with_borrow(|result| result.get(index).copied().unwrap_or(f64::NAN))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evaluates_calculator_and_spreadsheet_expressions() {
        assert_eq!(evaluate("-2^2 + 2(3+4) + 2^3^2", 1, 1), Ok(522.0));
        assert_eq!(evaluate("(1/2)/(3/4+1/5)", 1, 1), Ok(10.0 / 19.0));
        assert_eq!(
            evaluate("pgcd(84,126) + ppcm(6,8) + fact(3)", 1, 1),
            Ok(72.0)
        );
        assert_eq!(evaluate("2e-6 * 5e5 + sqrt(81)", 1, 1), Ok(10.0));
        assert!((evaluate("cos(60)", 1, 1).unwrap() - 0.5).abs() < 1e-12);
        assert!((evaluate("sin(pi/2)", 0, 1).unwrap() - 1.0).abs() < 1e-12);
        assert_eq!(evaluate("sin(100)", 2, 1), Ok(1.0));
        assert_eq!(evaluate("npr(5,2) + ncr(5,2)", 1, 1), Ok(30.0));
        assert_eq!(evaluate("ranint(5,5)", 1, 1), Ok(5.0));
    }

    #[test]
    fn rejects_invalid_or_excessively_nested_input() {
        for expression in ["1+", "2 3", "sqrt()", "1,2", "1;2", "globalThis.alert(1)"] {
            assert_eq!(
                evaluate(expression, 1, 1),
                Err(Error::Syntax),
                "{expression}"
            );
        }
        assert_eq!(evaluate("1/0", 1, 1), Err(Error::Math));
        assert_eq!(evaluate("tan(90)", 1, 1), Err(Error::Math));
        assert_eq!(
            evaluate(&format!("{}1{}", "(".repeat(128), ")".repeat(128)), 1, 1),
            Err(Error::Syntax)
        );
    }

    #[test]
    fn computes_exact_display_and_arithmetic_results() {
        assert_eq!(fraction(84.0 / 126.0), Some([2.0, 3.0]));
        assert_eq!(fraction(-10.0 / 19.0), Some([-10.0, 19.0]));
        assert_eq!(radical(72.0), Some([6.0, 2.0]));
        assert_eq!(prime_factors(252.0), vec![2.0, 2.0, 3.0, 2.0, 7.0, 1.0]);
        assert_eq!(
            divisors(36.0),
            vec![1.0, 2.0, 3.0, 4.0, 6.0, 9.0, 12.0, 18.0, 36.0]
        );
        assert_eq!(euclidean(143.0, 12.0), Some([11.0, 11.0]));
        assert_eq!(euclidean(-143.0, 12.0), Some([-12.0, 1.0]));
    }
}
