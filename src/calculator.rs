use std::collections::HashMap;
use std::hash::{BuildHasher, Hasher};

type Result<T> = std::result::Result<T, &'static str>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Symbol { Pi, Root(u64) }

#[derive(Clone, Copy)]
struct Number {
    value: f64,
    exact: Option<(i64, i64)>,
    symbol: Option<(Symbol, i64, i64)>,
}

fn gcd(mut a: u128, mut b: u128) -> u128 {
    while b != 0 { (a, b) = (b, a % b); }
    a
}

impl Number {
    const ZERO: Self = Self { value: 0.0, exact: Some((0, 1)), symbol: None };
    fn rational(n: i128, d: i128) -> Self {
        let value = n as f64 / d as f64;
        if [n,d].contains(&i128::MIN) { return Self::approximate(value); }
        let divisor = gcd(n.unsigned_abs(), d.unsigned_abs()).max(1) as i128;
        let sign = if d < 0 { -1 } else { 1 };
        let exact = i64::try_from(n / divisor * sign).ok().zip(i64::try_from(d / divisor * sign).ok());
        Self { value, exact, symbol: None }
    }
    fn approximate(value: f64) -> Self { Self { value, exact: None, symbol: None } }
    fn symbolic(coefficient: Self, symbol: Symbol, value: f64) -> Self {
        match coefficient.exact {
            Some((0, _)) => Self::ZERO,
            Some((n, d)) => Self { value, exact: None, symbol: Some((symbol, n, d)) },
            None => Self::approximate(value),
        }
    }

    fn square_root(self) -> Self {
        let value = self.value.sqrt();
        let Some((n,d)) = self.exact else { return Self::approximate(value); };
        let product = i128::from(n) * i128::from(d);
        if product < 0 || product > 1_000_000_000_000 { return Self::approximate(value); }
        if product == 0 { return Self::ZERO; }
        let mut radicand = product as u64;
        let mut coefficient = 1_u64;
        let mut divisor = 2;
        while divisor * divisor <= radicand {
            let square = divisor * divisor;
            while radicand % square == 0 {
                radicand /= square;
                coefficient *= divisor;
            }
            divisor += if divisor == 2 { 1 } else { 2 };
        }
        let factor = Self::rational(coefficient.into(),d.into());
        if radicand == 1 { factor } else { Self::symbolic(factor, Symbol::Root(radicand), value) }
    }

    fn symbolic_operation(self, op: char, rhs: Self, value: f64) -> Result<Option<Self>> {
        let coefficient = |n,d| Self::rational(i128::from(n), i128::from(d));
        let result = match (self.symbol, rhs.symbol, self.exact, rhs.exact, op) {
            (Some((symbol,a,b)), None, _, Some(_), '*' | '/') =>
                Self::symbolic(coefficient(a,b).operation(op,rhs)?,symbol,value),
            (None, Some((symbol,a,b)), Some(_), _, '*') =>
                Self::symbolic(self.operation('*',coefficient(a,b))?,symbol,value),
            (None, Some((symbol,a,b)), Some((0,_)), _, '-') =>
                Self::symbolic(Self::ZERO.operation('-',coefficient(a,b))?,symbol,value),
            (Some((symbol,a,b)), None, _, Some((0,_)), '+' | '-') =>
                Self::symbolic(coefficient(a,b),symbol,value),
            (None, Some((symbol,a,b)), Some((0,_)), _, '+') =>
                Self::symbolic(coefficient(a,b),symbol,value),
            (Some((symbol,a,b)), Some((other,c,d)), _, _, '+' | '-') if symbol == other =>
                Self::symbolic(coefficient(a,b).operation(op,coefficient(c,d))?,symbol,value),
            (Some((symbol,a,b)), Some((other,c,d)), _, _, '/') if symbol == other =>
                coefficient(a,b).operation('/',coefficient(c,d))?,
            (Some((Symbol::Root(n),a,b)), Some((Symbol::Root(m),c,d)), _, _, '*') if n == m =>
                coefficient(a,b).operation('*',coefficient(c,d))?.operation('*',Self::rational(n.into(),1))?,
            (Some((Symbol::Root(n),a,b)), None, _, Some((2,1)), '^') =>
                coefficient(a,b).operation('^',rhs)?.operation('*',Self::rational(n.into(),1))?,
            _ => return Ok(None),
        };
        Ok(Some(result))
    }

    fn integer(self) -> Result<i64> {
        self.exact.filter(|&(_, d)| d == 1).map(|(n, _)| n)
            .or_else(|| (self.value.fract() == 0.0 && self.value.abs() < 9e15).then_some(self.value as i64))
            .ok_or("Un entier est attendu.")
    }
    fn operation(self, op: char, rhs: Self) -> Result<Self> {
        if op == '/' && rhs.value == 0.0 { return Err("Division par zéro."); }
        if let (Some((a,b)), Some((c,d))) = (self.exact, rhs.exact) {
            let (a,b,c,d) = (i128::from(a), i128::from(b), i128::from(c), i128::from(d));
            let exact = match op {
                '+' => (a*d).checked_add(c*b).map(|n| (n,b*d)),
                '-' => (a*d).checked_sub(c*b).map(|n| (n,b*d)),
                '*' => Some((a*c,b*d)),
                '/' => Some((a*d,b*c)),
                '^' if d == 1 && c.abs() <= 63 => {
                    let power = c.unsigned_abs() as u32;
                    let pair = a.checked_pow(power).zip(b.checked_pow(power));
                    if c < 0 { pair.map(|(n,d)| (d,n)) } else { pair }
                }
                _ => None,
            };
            if let Some((n,d)) = exact.filter(|&(_,d)| d != 0) { return Ok(Self::rational(n,d)); }
        }
        let (a,b) = (self.value,rhs.value);
        let value = match op { '+' => a+b, '-' => a-b, '*' => a*b, '/' => a/b, '^' => a.powf(b), _ => unreachable!() };
        if !value.is_finite() { return Err("Calcul hors du domaine ou trop grand."); }
        Ok(self.symbolic_operation(op, rhs, value)?.unwrap_or_else(||Self::approximate(value)))
    }
    fn format(self, mode: i32) -> String {
        if mode == 0 && let Some((n,d)) = self.exact {
            return if d == 1 { n.to_string() } else { format!("{n}/{d}") };
        }
        if mode == 0 && let Some((symbol,n,d)) = self.symbol {
            let term = match symbol { Symbol::Pi => "π".to_owned(), Symbol::Root(r) => format!("√{r}") };
            let prefix = match n { 1 => "".into(), -1 => "−".into(), _ => n.to_string() };
            return if d == 1 { format!("{prefix}{term}") } else { format!("{prefix}{term}/{d}") };
        }
        if mode == 2 { return format!("{:.9e}", self.value).replace('.', ","); }
        if mode == 3 {
            let seconds = (self.value.abs() * 3600.0).round();
            let sign = if self.value < 0.0 { "−" } else { "" };
            return format!("{sign}{}° {}′ {}″", (seconds / 3600.0).floor(), (seconds / 60.0).floor() % 60.0, seconds % 60.0);
        }
        decimal(self.value)
    }
}

fn decimal(value: f64) -> String {
    if value != 0.0 && !(1e-8..1e12).contains(&value.abs()) { return format!("{value:.9e}").replace('.', ","); }
    format!("{value:.10}").trim_end_matches('0').trim_end_matches('.').replace('.', ",")
}

#[derive(Default)]
pub struct Calculator {
    memory: HashMap<String, Number>,
    last: Option<Number>,
    history: Vec<String>,
}

struct Parser<'a> {
    source: &'a str,
    variables: &'a HashMap<String, Number>,
    angle: f64,
}

impl Parser<'_> {
    fn peek(&mut self) -> Option<char> {
        self.source = self.source.trim_start();
        self.source.chars().next()
    }
    fn take(&mut self, ch: char) -> bool {
        if self.peek() == Some(ch) { self.source = &self.source[ch.len_utf8()..]; true } else { false }
    }
    fn expression(&mut self, min: u8, depth: u8) -> Result<Number> {
        if depth > 64 { return Err("Expression trop imbriquée."); }
        let mut left = if self.take('-') || self.take('−') {
            Number::ZERO.operation('-', self.expression(4, depth+1)?)?
        } else if self.take('+') { self.expression(4, depth+1)? } else { self.atom(depth+1)? };
        loop {
            let next = self.peek();
            if min <= 6 {
                if self.take('%') { left = left.operation('/', Number::rational(100,1))?; continue; }
                if self.take('!') { left = factorial(left)?; continue; }
                if self.take('²') { left = left.operation('^', Number::rational(2,1))?; continue; }
            }
            let (operator, precedence, explicit) = match next {
                Some('+' | '-' | '−') => (if next == Some('+') { '+' } else { '-' }, 1, true),
                Some('*' | '×' | '/' | '÷') => (if matches!(next, Some('/' | '÷')) { '/' } else { '*' }, 3, true),
                Some('^') => ('^', 5, true),
                Some(ch) if ch == '(' || ch == '√' || ch.is_alphabetic() => ('*', 3, false),
                _ => break,
            };
            if precedence < min { break; }
            if explicit { self.take(next.unwrap()); }
            let rhs = self.expression(precedence + u8::from(operator != '^'), depth+1)?;
            left = left.operation(operator, rhs)?;
        }
        Ok(left)
    }
    fn atom(&mut self, depth: u8) -> Result<Number> {
        if depth > 64 { return Err("Expression trop imbriquée."); }
        if self.take('(') {
            let out = self.expression(0,depth)?;
            return if self.take(')') { Ok(out) } else { Err("Parenthèse fermante manquante.") };
        }
        if self.take('√') { return scientific("sqrt", &[self.atom(depth+1)?], self.angle); }
        if self.peek().is_some_and(|c| c.is_ascii_digit() || c == '.' || c == ',') {
            let len = self.source.bytes().take_while(|c| c.is_ascii_digit() || *c == b'.' || *c == b',').count();
            let end = if self.source[len..].starts_with(['e', 'E']) {
                let tail = &self.source[len+1..];
                let sign = usize::from(tail.starts_with(['+', '-']));
                let digits = tail[sign..].bytes().take_while(u8::is_ascii_digit).count();
                if digits > 0 { len + 1 + sign + digits } else { len }
            } else { len };
            let literal = self.source[..end].replace(',', ".");
            self.source = &self.source[end..];
            let value: f64 = literal.parse().map_err(|_| "Nombre invalide.")?;
            if !value.is_finite() { return Err("Nombre trop grand."); }
            if let Ok(n) = literal.parse::<i64>() { return Ok(Number::rational(n.into(),1)); }
            if let Some((a,b)) = literal.split_once('.') && b.len() <= 15
                && let Ok(n) = format!("{a}{b}").parse::<i64>() { return Ok(Number::rational(n.into(),10_i128.pow(b.len() as u32))); }
            return Ok(Number::approximate(value));
        }
        let end = self.source.char_indices().take_while(|&(_,c)| c.is_alphanumeric() || c == '_')
            .last().map_or(0, |(i,c)| i+c.len_utf8());
        if end == 0 { return Err("Expression incomplète ou caractère inconnu."); }
        let name = self.source[..end].to_lowercase();
        self.source = &self.source[end..];
        if self.take('(') {
            let mut args = Vec::new();
            if !self.take(')') {
                loop {
                    args.push(self.expression(0,depth)?);
                    if self.take(')') { break; }
                    if !self.take(';') { return Err("Séparez les arguments par un point-virgule."); }
                    if args.len() >= 225 { return Err("Trop d’arguments."); }
                }
            }
            return scientific(&name, &args, self.angle);
        }
        match name.as_str() {
            "π" | "pi" => Ok(Number::symbolic(Number::rational(1,1), Symbol::Pi, std::f64::consts::PI)),
            "rép" | "rep" | "ans" | "prerep" => Ok(self.variables.get(&name).copied().unwrap_or(Number::ZERO)),
            "e" => Ok(self.variables.get("e").copied().unwrap_or(Number::approximate(std::f64::consts::E))),
            "a" | "b" | "c" | "d" | "f" | "x" | "y" | "z" =>
                Ok(self.variables.get(&name).copied().unwrap_or(Number::ZERO)),
            _ => self.variables.get(&name).copied().ok_or("Variable ou fonction inconnue."),

        }
    }
}

fn factorial(n: Number) -> Result<Number> {
    let n = n.integer()?;
    if !(0..=170).contains(&n) { return Err("La factorielle attend un entier de 0 à 170."); }
    if n <= 20 { Ok(Number::rational((1..=n).map(i128::from).product(), 1)) }
    else { Ok(Number::approximate((1..=n).map(|k| k as f64).product())) }
}

fn random() -> f64 {
    let mut hash = std::collections::hash_map::RandomState::new().build_hasher();
    hash.write_u8(0);
    (hash.finish() >> 11) as f64 / (1_u64 << 53) as f64
}

fn scientific(name: &str, args: &[Number], angle: f64) -> Result<Number> {
    let approximate = |value: f64| if value.is_finite() { Ok(Number::approximate(value)) } else { Err("Calcul hors du domaine.") };
    match (name,args) {
        ("rand" | "alea", []) => approximate(random()),
        ("sqrt" | "racine", [n]) if n.value >= 0.0 => Ok(n.square_root()),
        ("pgcd" | "ppcm" | "reste", [a,b]) => {
            let (a,b) = (i128::from(a.integer()?),i128::from(b.integer()?));
            let divisor = gcd(a.unsigned_abs(),b.unsigned_abs()) as i128;
            let value = match name {
                "pgcd" => divisor,
                "ppcm" if divisor != 0 => (a / divisor * b).abs(),
                "ppcm" => 0,
                _ if b != 0 => a.rem_euclid(b),
                _ => return Err("Division par zéro."),
            };
            Ok(Number::rational(value,1))
        }
        ("comb" | "perm", [n,k]) => {
            let (n,k) = (n.integer()?,k.integer()?);
            if !(0..=170).contains(&n) || !(0..=n).contains(&k) { return Err("Il faut 0 ≤ k ≤ n ≤ 170."); }
            let k = if name == "comb" { k.min(n-k) } else { k };
            let value = (1..=k).fold(1.0, |acc,i| acc * ((n-i+1) as f64 / if name == "comb" { i as f64 } else { 1.0 }));
            approximate(value.round())
        }
        ("entalea", [a,b]) => {
            let (a,b) = (a.integer()? as f64,b.integer()? as f64);
            if b < a { return Err("Les bornes sont inversées."); }
            approximate(a + (random()*(b-a+1.0)).floor())
        }
        ("log", [base,n]) => approximate(n.value.log(base.value)),
        ("racine", [n,k]) if k.value != 0.0 => {
            approximate(if n.value < 0.0 && k.value.fract() == 0.0 && k.value.rem_euclid(2.0) == 1.0 {
                -(-n.value).powf(1.0/k.value)
            } else { n.value.powf(1.0/k.value) })
        }
        ("arrondi", [n,d]) if (-15.0..=15.0).contains(&d.value) => {
            let scale = 10_f64.powf(d.value.trunc());
            approximate((n.value * scale).round()/scale)
        }
        ("dms", [d,m,s]) => approximate(d.value + (if d.value.is_sign_negative() {-1.0} else {1.0}) * (m.value/60.0 + s.value/3600.0)),
        ("polr", [x,y]) => approximate(x.value.hypot(y.value)),
        ("pola", [x,y]) => approximate(y.value.atan2(x.value)/angle),
        ("recx", [r,t]) => approximate(r.value*(t.value*angle).cos()),
        ("recy", [r,t]) => approximate(r.value*(t.value*angle).sin()),
        ("min" | "max" | "somme" | "moyenne", args) if !args.is_empty() => {
            let values = args.iter().map(|n| n.value);
            approximate(match name {
                "min" => values.fold(f64::INFINITY,f64::min),
                "max" => values.fold(f64::NEG_INFINITY,f64::max),
                "moyenne" => values.sum::<f64>() / args.len() as f64,
                _ => values.sum(),
            })
        }
        (name, [n]) => {
            let x = n.value;
            let value = match name {
                "sqrt" | "racine" => x.sqrt(), "cbrt" => x.cbrt(),
                "abs" => x.abs(), "ent" => x.floor(), "tronc" => x.trunc(), "arrondi" => x.round(),
                "ln" => x.ln(), "log" => x.log10(), "exp" => x.exp(),
                "sin" => (x*angle).sin(), "cos" => (x*angle).cos(),
                "tan" if (x*angle).cos().abs() > 1e-14 => (x*angle).tan(),
                "asin" => x.asin()/angle, "acos" => x.acos()/angle, "atan" => x.atan()/angle,
                "sinh" => x.sinh(), "cosh" => x.cosh(), "tanh" => x.tanh(),
                "deg" => x.to_radians()/angle, "rad" => x/angle, "grad" => (x*std::f64::consts::PI/200.0)/angle,
                _ => return Err("Fonction inconnue, domaine incorrect ou nombre d’arguments invalide."),
            };
            approximate(value)
        }
        _ => Err("Fonction inconnue ou nombre d’arguments invalide."),
    }
}

fn evaluate(source: &str, variables: &HashMap<String,Number>, angle: f64) -> Result<Number> {
    if source.len() > 4096 { return Err("Expression trop longue."); }
    let mut parser = Parser { source, variables, angle };
    let value = parser.expression(0,0)?;
    if parser.peek().is_some() { return Err("Expression invalide."); }
    Ok(value)
}

impl Calculator {
    pub fn run(&mut self, mode: i32, input: &str, auxiliary: &str, angle_mode: i32, display: i32) -> (String, Option<tiny_skia::Pixmap>) {
        if input.len() > 16000 || auxiliary.len() > 4096 { return ("Saisie trop longue.".into(), None); }
        let angle = match angle_mode {
            1 => 1.0, 2 => std::f64::consts::PI/200.0, _ => std::f64::consts::PI/180.0,
        };
        let input=input.trim();
        let result=match mode {
            7=>algorithm(input,&self.memory),
            8=>math_box(input,&|expr|evaluate(expr,&self.memory,angle)),
            _=>self.execute(mode,input,auxiliary.trim(),angle,display).map(|text|(text,Plot::default())),
        };
        match result { Ok((text,plot))=>(text,plot.image()), Err(error)=>(error.into(),None) }
    }

    fn execute(&mut self, mode: i32, input: &str, extra: &str, angle: f64, display: i32) -> Result<String> {
        let eval = |source| evaluate(source, &self.memory, angle);
        match mode {
            0 => {
                let (expression, variable) = input.split_once('→').map_or((input,None), |(expr,name)| (expr,Some(name.trim().to_lowercase())));
                if variable.as_deref().is_some_and(|v| !matches!(v,"a"|"b"|"c"|"d"|"e"|"f"|"x"|"y"|"z")) {
                    return Err("Variables disponibles : A, B, C, D, E, F, x, y, z.");
                }
                let value = eval(expression)?;
                self.last = Some(value);
                if let Some(previous) = self.memory.get("rep").copied() { self.memory.insert("prerep".into(), previous); }
                self.memory.insert("rep".into(),value);
                self.memory.insert("ans".into(),value);
                self.memory.insert("rép".into(),value);
                if let Some(variable) = variable { self.memory.insert(variable,value); }
                let result = if display == 4 { factors(value)? } else { value.format(display) };
                self.history.push(format!("{input} = {result}"));
                if self.history.len() > 24 { self.history.remove(0); }
                Ok(result)
            }
            1 => {
                let paired = extra == "xy" || extra == "xy;effectifs";
                let weighted = extra == "effectifs" || extra == "xy;effectifs";
                let columns = 1 + usize::from(paired) + usize::from(weighted);
                let mut x = Vec::new();
                let mut y = Vec::new();
                for line in input.lines().filter(|l| !l.trim().is_empty()) {
                    let values = line.split(';').map(eval).collect::<Result<Vec<_>>>()?;
                    if values.len() != columns { return Err("Vérifiez le nombre de colonnes des données."); }
                    let count = if weighted { values.last().unwrap().integer()? } else { 1 };
                    if count < 0 || count as usize > 5000 - x.len() { return Err("Effectif maximum : 5 000."); }
                    x.extend(std::iter::repeat_n(values[0].value,count as usize));
                    if paired { y.extend(std::iter::repeat_n(values[1].value,count as usize)); }
                }
                statistics(&x, &y)
            }
            2 => {
                let bounds = extra.split(';').map(eval).collect::<Result<Vec<_>>>()?;
                let [start,end,step] = bounds.as_slice() else { return Err("Saisissez début ; fin ; pas."); };
                let (start,end,step)=(start.value,end.value,step.value);
                let steps = ((end - start)/step + 1e-10).floor();
                if step == 0.0 || !(0.0..=199.0).contains(&steps) { return Err("Intervalle invalide ou plus de 200 lignes."); }
                let functions = input.lines().filter(|line| !line.trim().is_empty()).collect::<Vec<_>>();
                if !(1..=2).contains(&functions.len()) { return Err("Saisissez une ou deux fonctions, une par ligne."); }
                let mut vars = self.memory.clone();
                let mut rows = vec![if functions.len() == 1 { "x   │   f(x)".into() } else { "x   │   f(x)   │   g(x)".into() }];
                for row in 0..=steps as u32 {
                    let x = start + step*row as f64;
                    vars.insert("x".into(),Number::approximate(x));
                    let values = functions.iter().map(|f| evaluate(f.trim(), &vars, angle)
                        .map_or_else(|_| "—".into(), |n| n.format(display))).collect::<Vec<_>>();
                    rows.push(format!("{}   │   {}",decimal(x),values.join("   │   ")));
                }
                Ok(rows.join("\n"))
            }
            3 => {
                let mut matrix = input.lines().filter(|line| !line.trim().is_empty())
                    .map(|line| line.split(';').map(eval).collect::<Result<Vec<_>>>()).collect::<Result<Vec<_>>>()?;
                let n = matrix.len();
                if !(1..=4).contains(&n) || matrix.iter().any(|row| row.len()!=n+1) {
                    return Err("Une ligne par équation : coefficients ; second membre.");
                }
                for col in 0..n {
                    let pivot = (col..n).max_by(|a,b| matrix[*a][col].value.abs().total_cmp(&matrix[*b][col].value.abs())).unwrap();
                    if matrix[pivot][col].value.abs() < 1e-14 { return Err("Le système n’a pas de solution unique."); }
                    matrix.swap(col,pivot);
                    let divisor = matrix[col][col];
                    for j in col..=n { matrix[col][j] = matrix[col][j].operation('/',divisor)?; }
                    for row in 0..n {
                        if row == col { continue; }
                        let factor = matrix[row][col];
                        for j in col..=n {
                            matrix[row][j] = matrix[row][j].operation('-',factor.operation('*',matrix[col][j])?)?;
                        }
                    }
                }
                let names = ["x","y","z","t"];
                Ok(matrix.iter().enumerate().map(|(i,row)| format!("{} = {}",names[i],row[n].format(display))).collect::<Vec<_>>().join("\n"))
            }
            4 => {
                let fields = input.split(';').map(str::trim).collect::<Vec<_>>();
                if fields.len()!=4 || fields.iter().filter(|&&s| s=="?").count()!=1 { return Err("Saisissez a ; b ; c ; d, avec un seul ?."); }
                let mut values = [Number::ZERO;4];
                let missing = fields.iter().position(|&s|s=="?").unwrap();
                for i in 0..4 { if i != missing { values[i]=eval(fields[i])?; } }
                let factors = if matches!(missing,0|3) { [1,2] } else { [0,3] };
                let answer = values[factors[0]].operation('*',values[factors[1]])?.operation('/',values[3-missing])?;
                if matches!(missing,1|3) && answer.value == 0.0 || missing != 1 && values[1].value == 0.0 || missing != 3 && values[3].value == 0.0 {
                    return Err("Dénominateur nul.");
                }
                Ok(format!("? = {}",answer.format(display)))
            }
            5 => Ok(if compare(input,&self.memory,angle)? { "Vrai" } else { "Faux" }.into()),
            6 => sheet(input,&self.memory,angle,display),
            9 => Ok(self.history.iter().rev().cloned().collect::<Vec<_>>().join("\n")),
            10 => { self.memory.clear(); self.history.clear(); self.last = None; Ok("Mémoires et historique effacés.".into()) }
            11 => {
                let value = self.last.ok_or("Aucun résultat à convertir.")?;
                if display == 4 { factors(value) } else { Ok(value.format(display)) }
            }
            _ => Err("Mode inconnu."),
        }
    }
}

fn compare(input: &str, vars: &HashMap<String,Number>, angle: f64) -> Result<bool> {
    for op in ["<=",">=","!=","≤","≥","≠","=","<",">"] {
        if let Some((a,b))=input.split_once(op) {
            let (a,b)=(evaluate(a,vars,angle)?,evaluate(b,vars,angle)?);
            let order = match (a.exact,b.exact) {
                (Some((a,b)),Some((c,d))) => (i128::from(a)*i128::from(d)).cmp(&(i128::from(c)*i128::from(b))),
                _ if (a.value-b.value).abs() <= 1e-12*a.value.abs().max(b.value.abs()).max(1.0) => std::cmp::Ordering::Equal,
                _ => a.value.total_cmp(&b.value),
            };
            return Ok(match op { "="=>order.is_eq(), "!="|"≠"=>!order.is_eq(), "<"=>order.is_lt(),
                ">"=>order.is_gt(), "<="|"≤"=>!order.is_gt(), _=>!order.is_lt() });
        }
    }
    Err("Saisissez une égalité ou une inégalité.")
}

fn factors(value:Number) -> Result<String> {
    let n = value.integer()?;
    if !(2..=1_000_000_000_000).contains(&n) { return Err("Factorisation : entier de 2 à 10¹²."); }
    let mut n = n;
    let mut p = 2;
    let mut factors = Vec::new();
    while p*p <= n {
        let mut count=0;
        while n%p == 0 { n/=p; count+=1; }
        if count>0 { factors.push(if count==1 { p.to_string() } else { format!("{p}^{count}") }); }
        p+=if p==2 {1} else {2};
    }
    if n>1 { factors.push(n.to_string()); }
    Ok(factors.join(" × "))
}

fn quantile(sorted: &[f64]) -> f64 {
    let middle = sorted.len()/2;
    (sorted[middle]+sorted[(sorted.len()-1)/2])/2.0
}

fn statistics(x: &[f64], y: &[f64]) -> Result<String> {
    if x.is_empty() { return Err("Saisissez au moins une valeur."); }
    let n = x.len() as f64;
    let mut sorted = x.to_vec();
    sorted.sort_by(f64::total_cmp);
    let sum = x.iter().sum::<f64>();
    let mean = sum/n;
    let m2 = x.iter().map(|x| (x-mean).powi(2)).sum::<f64>();
    let q1 = quantile(&sorted[..(sorted.len()/2).max(1)]);
    let q3 = quantile(&sorted[sorted.len().div_ceil(2).min(sorted.len()-1)..]);
    let mut result = format!("n = {}    Σx = {}    Σx² = {}\nMoyenne = {}    Variance = {}\nÉcart-type = {}    Écart-type corrigé = {}\nMin = {}    Q1 = {}    Médiane = {}\nQ3 = {}    Max = {}",
        x.len(),decimal(sum),decimal(x.iter().map(|x|x*x).sum()),decimal(mean),decimal(m2/n),decimal((m2/n).sqrt()),
        if x.len()>1 { decimal((m2/(n-1.0)).sqrt()) } else { "—".into() },
        decimal(sorted[0]),decimal(q1),decimal(quantile(&sorted)),decimal(q3),decimal(sorted[sorted.len()-1]));
    if !y.is_empty() {
        let mean_y=y.iter().sum::<f64>()/n;
        let y2=y.iter().map(|y| (y-mean_y).powi(2)).sum::<f64>();
        let cross=x.iter().zip(y).map(|(x,y)| (x-mean)*(y-mean_y)).sum::<f64>();
        result.push_str(&format!("\nMoyenne y = {}    Écart-type y = {}",decimal(mean_y),decimal((y2/n).sqrt())));
        if m2 > 0.0 {
            let a=cross/m2;
            result.push_str(&format!("\ny = {}x + {}    r = {}",decimal(a),decimal(mean_y-a*mean),
                if y2>0.0 { decimal(cross/(m2*y2).sqrt()) } else { "—".into() }));
        }
    }
    Ok(result)
}

fn cell(reference: &str) -> Option<(u8,u8)> {
    let reference = reference.trim();
    let (column, row) = reference.as_bytes().split_first()?;
    let column = column.to_ascii_lowercase();
    let row: u8 = std::str::from_utf8(row).ok()?.parse().ok()?;
    ((b'a'..=b'e').contains(&column) && (1..=45).contains(&row)).then_some((column,row))
}

fn expand_cell_ranges(formula: &str) -> Result<String> {
    let literal = formula.replace('$', "");
    let mut out = String::new();
    let mut rest = literal.as_str();
    while let Some(colon) = rest.find(':') {
        let start = rest[..colon].char_indices().rev().find(|&(_, ch)| !ch.is_ascii_alphanumeric()).map_or(0, |(i, ch)| i + ch.len_utf8());
        let end = colon + 1 + rest[colon + 1..].bytes().take_while(u8::is_ascii_alphanumeric).count();
        let (a, first) = cell(&rest[start..colon]).ok_or("Début de plage de cellules invalide.")?;
        let (b, last) = cell(&rest[colon + 1..end]).ok_or("Fin de plage de cellules invalide.")?;
        out.push_str(&rest[..start]);
        let mut references = Vec::new();
        for row in first.min(last)..=first.max(last) {
            for column in a.min(b)..=a.max(b) {
                references.push(format!("{}{row}", column as char));
            }
        }
        out.push_str(&references.join(";"));
        if out.len() > 4096 { return Err("Expression trop longue."); }
        rest = &rest[end..];
    }
    out.push_str(rest);
    Ok(out)
}

fn sheet(source: &str, vars: &HashMap<String,Number>, angle: f64, display: i32) -> Result<String> {
    let mut pending = Vec::new();
    for line in source.lines().filter(|line| !line.trim().is_empty()) {
        let (target, formula) = line.split_once('=').ok_or("Exemple de cellule : A1=2 ou B1=A1*3.")?;
        let (column,row) = cell(target).ok_or("Références disponibles : A1 à E45.")?;
        let label = format!("{}{row}",column as char);
        if pending.iter().any(|(name,_)| name == &label) { return Err("Cellule définie plusieurs fois."); }
        pending.push((label,expand_cell_ranges(formula.trim())?));
    }
    if pending.is_empty() { return Err("Saisissez des cellules à calculer."); }
    let mut values=vars.clone();
    let mut output=Vec::new();
    while !pending.is_empty() {
        let previous=pending.len();
        pending.retain(|(label,expr)| match evaluate(expr,&values,angle) {
            Ok(value) => { values.insert(label.clone(),value); output.push((label.clone(),value)); false }
            Err(_) => true,
        });
        if pending.len()==previous { return Err("Vérifiez les formules, les références et les dépendances circulaires."); }
    }
    output.sort_by_key(|(name,_)| { let (col,row)=cell(name).unwrap(); (row,col) });
    Ok(output.into_iter().map(|(label,n)|format!("{} = {}",label.to_uppercase(),n.format(display))).collect::<Vec<_>>().join("\n"))
}

#[derive(Default)]
struct Plot {
    lines: Vec<[f64;4]>,
}

impl Plot {
    fn line(&mut self, a: [f64;2], b: [f64;2]) {
        self.lines.push([a[0],a[1],b[0],b[1]]);
    }

    fn image(self) -> Option<tiny_skia::Pixmap> {
        if self.lines.is_empty() { return None; }
        let (mut min_x, mut min_y, mut max_x, mut max_y) = (0_f64,0_f64,0_f64,0_f64);
        for [x,y,a,b] in &self.lines {
            min_x=min_x.min(*x).min(*a); min_y=min_y.min(*y).min(*b);
            max_x=max_x.max(*x).max(*a); max_y=max_y.max(*y).max(*b);
        }
        let (w,h) = (630,230);
        let mut canvas=tiny_skia::Pixmap::new(w,h)?;
        canvas.fill(tiny_skia::Color::from_rgba8(229,247,247,255));
        let scale=((w as f64-38.0)/(max_x-min_x).max(0.1)).min((h as f64-38.0)/(max_y-min_y).max(0.1));
        let cx=(max_x+min_x)*0.5;
        let cy=(max_y+min_y)*0.5;
        let mut path=tiny_skia::PathBuilder::new();
        for [a,b,x,y] in self.lines {
            path.move_to((w as f64/2.0+(a-cx)*scale) as f32,(h as f64/2.0-(b-cy)*scale) as f32);
            path.line_to((w as f64/2.0+(x-cx)*scale) as f32,(h as f64/2.0-(y-cy)*scale) as f32);
        }
        let path=path.finish()?;
        let mut paint=tiny_skia::Paint::default();
        paint.set_color_rgba8(18,96,116,255);
        canvas.stroke_path(&path,&paint,&tiny_skia::Stroke { width: 2.7,..Default::default() },tiny_skia::Transform::identity(),None);
        Some(canvas)
    }
}

enum Instruction<'a> {
    Command(&'a str,&'a str),
    Repeat(&'a str,Vec<Instruction<'a>>),
    Until(&'a str,Vec<Instruction<'a>>),
    If(&'a str,Vec<Instruction<'a>>,Vec<Instruction<'a>>),
}

fn instructions<'a>(lines: &mut std::iter::Peekable<impl Iterator<Item=&'a str>>, depth: u8) -> Result<Vec<Instruction<'a>>> {
    if depth>8 { return Err("Script trop imbriqué."); }
    let mut result=Vec::new();
    while let Some(&line)=lines.peek() {
        let (command,args)=line.split_once(char::is_whitespace).unwrap_or((line,""));
        if matches!(command,"fin"|"sinon") { break; }
        lines.next();
        let args=args.trim();
        let instruction=match command {
            "repeter"|"répéter"|"jusqua"|"si" => {
                let body=instructions(lines,depth+1)?;
                let otherwise=if command=="si" && lines.peek()==Some(&"sinon") {
                    lines.next();
                    instructions(lines,depth+1)?
                } else { Vec::new() };
                if lines.next()!=Some("fin") { return Err("Terminez chaque bloc par fin."); }
                match command {
                    "si"=>Instruction::If(args,body,otherwise),
                    "jusqua"=>Instruction::Until(args,body),
                    _=>Instruction::Repeat(args,body),
                }
            }
            _=>Instruction::Command(command,args),
        };
        result.push(instruction);
    }
    Ok(result)
}

struct Turtle {
    vars: HashMap<String,Number>,
    at: [f64;2],
    heading: f64,
    pen: bool,
    budget: u32,
    messages: Vec<String>,
    plot: Plot,
}

impl Turtle {
    fn value(&self, expr: &str) -> Result<Number> {
        evaluate(expr,&self.vars,std::f64::consts::PI/180.0)
    }
    fn condition(&self, expr: &str) -> Result<bool> {
        compare(expr,&self.vars,std::f64::consts::PI/180.0)
    }
    fn move_to(&mut self, point: [f64;2]) -> Result<()> {
        if point.iter().any(|n| !(-1e7..=1e7).contains(n)) { return Err("Coordonnées hors limites."); }
        if self.pen { self.plot.line(self.at,point); }
        self.at=point;
        self.vars.insert("x".into(),Number::approximate(point[0]));
        self.vars.insert("y".into(),Number::approximate(point[1]));
        Ok(())
    }
    fn spend(&mut self) -> Result<()> {
        self.budget=self.budget.checked_sub(1).ok_or("Le programme dépasse 5 000 étapes.")?;
        Ok(())
    }
    fn run(&mut self, instructions: &[Instruction]) -> Result<()> {
        for instruction in instructions {
            self.spend()?;
            match instruction {
                Instruction::Repeat(count,body) => {
                    let count=self.value(count)?.integer()?;
                    if !(0..=5000).contains(&count) { return Err("Nombre de répétitions hors limites."); }
                    for _ in 0..count { self.spend()?; self.run(body)?; }
                }
                Instruction::Until(condition,body) => while !self.condition(condition)? { self.spend()?; self.run(body)?; },
                Instruction::If(condition,body,otherwise) => self.run(if self.condition(condition)? { body } else { otherwise })?,
                Instruction::Command(command,args) => match *command {
                    "stylo" if matches!(*args,"bas"|"haut") => self.pen=*args=="bas",
                    "tourne"|"direction" => {
                        let amount=self.value(args)?.value;
                        self.heading=(if *command=="tourne" {self.heading+amount} else {amount}).rem_euclid(360.0);
                        self.vars.insert("θ".into(),Number::approximate(self.heading));
                    }
                    "avance" => {
                        let dist=self.value(args)?.value;
                        let a=self.heading.to_radians();
                        self.move_to([self.at[0]+a.cos()*dist,self.at[1]+a.sin()*dist])?;
                    }
                    "va" => {
                        let (x,y)=args.split_once(';').ok_or("Utilisez va x;y.")?;
                        self.move_to([self.value(x)?.value,self.value(y)?.value])?;
                    }
                    "stocke" => {
                        let (variable,expr)=args.split_once('=').ok_or("Utilisez stocke n=expression.")?;
                        let variable=variable.trim().to_lowercase();
                        if variable.is_empty() || !variable.chars().all(char::is_alphabetic) {
                            return Err("Nom de variable invalide.");
                        }
                        self.vars.insert(variable,self.value(expr)?);
                    }
                    "affiche" => {
                        if self.messages.len()<100 { self.messages.push(self.value(args)?.format(0)); }
                    }
                    "commentaire" => {
                        if self.messages.len()<100 { self.messages.push(args.chars().take(100).collect()); }
                    }
                    "efface" => self.plot.lines.clear(),
                    _=>return Err("Commande inconnue. Voir les indications du mode Algo."),
                },
            }
        }
        Ok(())
    }
}

fn algorithm(source: &str, vars: &HashMap<String,Number>) -> Result<(String,Plot)> {
    let source=source.lines().map(str::trim).filter(|s| !s.is_empty()).collect::<Vec<_>>();
    let mut lines=source.iter().copied().peekable();
    let script=instructions(&mut lines,0)?;
    if lines.peek().is_some() { return Err("Fin ou sinon sans bloc."); }
    let mut turtle=Turtle { vars: vars.clone(),at:[0.0;2],heading:0.0,pen:false,budget:5000,messages:Vec::new(),plot:Plot::default() };
    turtle.move_to([0.0;2])?;
    turtle.vars.insert("θ".into(),Number::ZERO);
    turtle.run(&script)?;
    turtle.messages.push(format!("Position finale ({}, {}) · direction {}°",decimal(turtle.at[0]),decimal(turtle.at[1]),decimal(turtle.heading)));
    Ok((turtle.messages.join("\n"),turtle.plot))
}

fn math_box<'a>(input: &'a str, evaluate: &impl Fn(&'a str) -> Result<Number>) -> Result<(String,Plot)> {
    let mut pieces=input.split(';').map(str::trim);
    let command=pieces.next().unwrap_or("");
    let args=pieces.map(evaluate).collect::<Result<Vec<_>>>()?;
    let mut plot=Plot::default();
    let result=match (command,args.as_slice()) {
        ("des"|"dés"|"pile",[n]) | ("des"|"dés",[n,_]) => {
            let count=n.integer()?;
            let faces=if command=="pile" {2} else if let Some(faces)=args.get(1) {faces.integer()?} else {6};
            if !(1..=1000).contains(&count) || !(2..=20).contains(&faces) {return Err("Choisissez de 1 à 1 000 lancers et de 2 à 20 faces.");}
            let mut outcomes=vec![0;faces as usize];
            for _ in 0..count {outcomes[(random()*faces as f64) as usize]+=1;}
            outcomes.iter().enumerate().map(|(i,n)| format!("{} · {} sur {count}",if command=="pile" {["Pile","Face"][i].into()} else {(i+1).to_string()},n))
                .collect::<Vec<_>>().join("\n")
        }
        ("droite",[a,b,x]) => {
            let (a,b,x)=(a.value,b.value,x.value);
            if b<=a || x<a || x>b {return Err("Vérifiez les bornes et le point de la droite.");}
            plot.line([0.0,0.0],[10.0,0.0]);
            for i in 0..=10 {plot.line([i as f64,-0.13],[i as f64,0.13]);}
            let x0=10.0*(x-a)/(b-a);
            plot.line([x0,0.0],[x0,0.55]);
            format!("{}  →  {}  →  {}",decimal(a),decimal(x),decimal(b))
        }
        ("cercle",[t]) => {
            for i in 0..96 {
                let angle=|j| std::f64::consts::TAU*j as f64/96.0;
                let (a,b)=(angle(i),angle(i+1));
                plot.line([a.cos(),a.sin()],[b.cos(),b.sin()]);
            }
            plot.line([-1.1,0.0],[1.1,0.0]);
            plot.line([0.0,-1.1],[0.0,1.1]);
            let angle=t.value.to_radians();
            plot.line([0.0,0.0],[angle.cos(),angle.sin()]);
            format!("{}°   ·   cos = {}   ·   sin = {}",decimal(t.value),decimal(angle.cos()),decimal(angle.sin()))
        }
        _=>return Err("Essayez dés;20, pile;20, droite;0;10;3 ou cercle;45."),
    };
    Ok((result,plot))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scientific_precedence_memory_and_modes() {
        let mut c=Calculator::default();
        let mut run=|mode,input,extra|c.run(mode,input,extra,0,0).0;
        assert_eq!(run(0,"1/3+1/6",""),"1/2");
        assert_eq!(run(0,"-2^2+2^3^2",""),"508");
        assert_eq!(run(0,"5!+pgcd(24;18)→A",""),"126");
        assert_eq!(run(0,"A+Rép",""),"252");
        assert_eq!(run(0,"sqrt(8)+sqrt(2)",""),"3√2");
        assert_eq!(run(0,"π/2+π/3",""),"5π/6");
        assert_eq!(run(0,"0/0",""),"Division par zéro.");
        assert_eq!(run(5,"1/2=0,5",""),"Vrai");
        assert_eq!(run(3,"1;1;3\n2;-1;0",""),"x = 1\ny = 2");
        assert_eq!(run(4,"2;3;?;9",""),"? = 6");
        assert_eq!(run(6,"B1=somme(A1:A2)\nA1=2\nA2=4",""),"A1 = 2\nB1 = 6\nA2 = 4");
        assert!(run(1,"1;2\n2;4\n3;6","xy").contains("r = 1"));
        assert!(run(2,"x^2","0;2;1").contains("2   │   4"));
        assert!(run(7,"stylo bas\nrepeter 4\navance 30\ntourne 90\nfin","").contains("Position finale"));
    }
}
