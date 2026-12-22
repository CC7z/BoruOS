//! Pure-Rust mathematical expression parser & evaluator with implicit multiplication,
//! smart percentages, bitwise ops, user functions/variables, Bluebook statistics,
//! combinatorics, safe factorials, and exact continued-fraction (`a/b`) formatting.

use std::collections::{HashMap, HashSet};
use std::f64::consts::{E, PI, TAU};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnaryOp {
    Pos,
    Neg,
    BitNot,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    FloorDiv,
    Mod,
    Pow,
    LShift,
    RShift,
    BitAnd,
    BitOr,
    BitXor,
}

#[derive(Clone, Debug)]
pub enum Expr {
    Num(f64),
    Var(String),
    List(Vec<Expr>),
    Unary(UnaryOp, Box<Expr>),
    Binary(BinaryOp, Box<Expr>, Box<Expr>),
    Call(String, Vec<Expr>),
    Factorial(Box<Expr>),
    Percent(Box<Expr>),
}

#[derive(Clone, Debug)]
pub struct UserFunc {
    pub params: Vec<String>,
    pub body: Expr,
}

#[derive(Clone, Debug)]
pub struct EvalContext {
    pub degrees: bool,
    pub vars: HashMap<String, f64>,
    pub lists: HashMap<String, Vec<f64>>,
    pub funcs: HashMap<String, UserFunc>,
}

impl Default for EvalContext {
    fn default() -> Self {
        Self::new(true)
    }
}

impl EvalContext {
    pub fn new(degrees: bool) -> Self {
        let mut vars = HashMap::new();
        vars.insert("pi".into(), PI);
        vars.insert("e".into(), E);
        vars.insert("tau".into(), TAU);
        vars.insert("phi".into(), (1.0 + 5.0_f64.sqrt()) / 2.0);
        vars.insert("ans".into(), 0.0);
        Self {
            degrees,
            vars,
            lists: HashMap::new(),
            funcs: HashMap::new(),
        }
    }

    pub fn is_known_func(&self, name: &str) -> bool {
        is_builtin_func(name) || self.funcs.contains_key(name)
    }
}

pub fn is_builtin_func(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "sin"
            | "cos"
            | "tan"
            | "csc"
            | "sec"
            | "cot"
            | "asin"
            | "acos"
            | "atan"
            | "atan2"
            | "sinh"
            | "cosh"
            | "tanh"
            | "asinh"
            | "acosh"
            | "atanh"
            | "sqrt"
            | "cbrt"
            | "nroot"
            | "ln"
            | "log"
            | "log2"
            | "log10"
            | "exp"
            | "pow"
            | "abs"
            | "sign"
            | "floor"
            | "ceil"
            | "round"
            | "mod"
            | "fact"
            | "gcd"
            | "lcm"
            | "mean"
            | "median"
            | "stdev"
            | "stdevp"
            | "var"
            | "varp"
            | "mad"
            | "min"
            | "max"
            | "total"
            | "sum"
            | "count"
            | "length"
            | "ncr"
            | "npr"
    )
}

pub fn normalize_expr(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        match chars[i] {
            '×' | '·' => out.push('*'),
            '÷' => out.push('/'),
            '−' | '–' => out.push('-'),
            'π' => out.push_str("pi"),
            'θ' => out.push_str("theta"),
            'τ' => out.push_str("tau"),
            'φ' => out.push_str("phi"),
            '≤' => out.push_str("<="),
            '≥' => out.push_str(">="),
            '√' => out.push_str("sqrt"),
            '∛' => out.push_str("cbrt"),
            '²' => out.push_str("^2"),
            '³' => out.push_str("^3"),
            '*' if i + 1 < chars.len() && chars[i + 1] == '*' => {
                out.push('^');
                i += 1;
            }
            c => out.push(c),
        }
        i += 1;
    }
    out
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Num(f64),
    Ident(String),
    Plus,
    Minus,
    Star,
    Slash,
    DoubleSlash,
    Percent,
    Caret,
    Bang,
    Amp,
    Pipe,
    Tilde,
    LShift,
    RShift,
    LParen,
    RParen,
    LBracket,
    RBracket,
    Comma,
    Eof,
}

fn tokenize(raw: &str) -> Result<Vec<Tok>, String> {
    let norm = normalize_expr(raw);
    let chars: Vec<char> = norm.chars().collect();
    let mut out = Vec::new();
    let mut i = 0usize;

    while i < chars.len() {
        let ch = chars[i];
        if ch.is_whitespace() {
            i += 1;
            continue;
        }
        // Hex / binary / octal literals
        if ch == '0' && i + 1 < chars.len() && matches!(chars[i + 1], 'x' | 'X' | 'b' | 'B' | 'o' | 'O') {
            let radix = match chars[i + 1] {
                'x' | 'X' => 16,
                'b' | 'B' => 2,
                _ => 8,
            };
            i += 2;
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_hexdigit() || chars[i] == '_') {
                i += 1;
            }
            let digits: String = chars[start..i].iter().filter(|&&c| c != '_').collect();
            if digits.is_empty() {
                return Err("Geçersiz taban sayısı".into());
            }
            let val = i128::from_str_radix(&digits, radix)
                .map_err(|_| "Sayı aralığı aşıldı".to_string())?;
            out.push(Tok::Num(val as f64));
            continue;
        }
        // Decimal / scientific literal
        if ch.is_ascii_digit() || (ch == '.' && i + 1 < chars.len() && chars[i + 1].is_ascii_digit()) {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '_') {
                i += 1;
            }
            if i < chars.len() && chars[i] == '.' {
                i += 1;
                while i < chars.len() && chars[i].is_ascii_digit() {
                    i += 1;
                }
            }
            if i < chars.len() && (chars[i] == 'e' || chars[i] == 'E') {
                let save = i;
                i += 1;
                if i < chars.len() && (chars[i] == '+' || chars[i] == '-') {
                    i += 1;
                }
                let exp_start = i;
                while i < chars.len() && chars[i].is_ascii_digit() {
                    i += 1;
                }
                if exp_start == i {
                    i = save;
                }
            }
            let s: String = chars[start..i].iter().filter(|&&c| c != '_').collect();
            let val = s.parse::<f64>().map_err(|_| format!("Geçersiz sayı: {s}"))?;
            out.push(Tok::Num(val));
            continue;
        }
        // Identifier
        if ch.is_ascii_alphabetic() || ch == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            let id: String = chars[start..i].iter().collect();
            out.push(Tok::Ident(id));
            continue;
        }
        match ch {
            '+' => out.push(Tok::Plus),
            '-' => out.push(Tok::Minus),
            '*' => out.push(Tok::Star),
            '/' => {
                if i + 1 < chars.len() && chars[i + 1] == '/' {
                    out.push(Tok::DoubleSlash);
                    i += 1;
                } else {
                    out.push(Tok::Slash);
                }
            }
            '%' => out.push(Tok::Percent),
            '^' => out.push(Tok::Caret),
            '!' => out.push(Tok::Bang),
            '&' => out.push(Tok::Amp),
            '|' => out.push(Tok::Pipe),
            '~' => out.push(Tok::Tilde),
            '(' => out.push(Tok::LParen),
            ')' => out.push(Tok::RParen),
            '[' => out.push(Tok::LBracket),
            ']' => out.push(Tok::RBracket),
            ',' => out.push(Tok::Comma),
            '<' if i + 1 < chars.len() && chars[i + 1] == '<' => {
                out.push(Tok::LShift);
                i += 1;
            }
            '>' if i + 1 < chars.len() && chars[i + 1] == '>' => {
                out.push(Tok::RShift);
                i += 1;
            }
            other => return Err(format!("Beklenmeyen karakter: '{other}'")),
        }
        i += 1;
    }
    out.push(Tok::Eof);
    Ok(out)
}

struct Parser<'a> {
    toks: Vec<Tok>,
    pos: usize,
    ctx: &'a EvalContext,
    in_abs: bool,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> &Tok {
        self.toks.get(self.pos).unwrap_or(&Tok::Eof)
    }

    fn next(&mut self) -> Tok {
        let t = self.peek().clone();
        if self.pos < self.toks.len() {
            self.pos += 1;
        }
        t
    }

    fn starts_primary(tok: &Tok, in_abs: bool) -> bool {
        match tok {
            Tok::Num(_) | Tok::Ident(_) | Tok::LParen | Tok::LBracket => true,
            Tok::Pipe => !in_abs,
            _ => false,
        }
    }

    fn parse_bitor(&mut self) -> Result<Expr, String> {
        let mut lhs = self.parse_bitxor()?;
        while matches!(self.peek(), Tok::Pipe) && !self.in_abs {
            self.next();
            let rhs = self.parse_bitxor()?;
            lhs = Expr::Binary(BinaryOp::BitOr, Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn parse_bitxor(&mut self) -> Result<Expr, String> {
        let mut lhs = self.parse_bitand()?;
        // NOTE: `^` is exponentiation in math mode (Desmos / Scientific).
        while let Tok::Ident(ref s) = *self.peek() {
            if s.eq_ignore_ascii_case("xor") {
                self.next();
                let rhs = self.parse_bitand()?;
                lhs = Expr::Binary(BinaryOp::BitXor, Box::new(lhs), Box::new(rhs));
            } else {
                break;
            }
        }
        Ok(lhs)
    }

    fn parse_bitand(&mut self) -> Result<Expr, String> {
        let mut lhs = self.parse_shift()?;
        while matches!(self.peek(), Tok::Amp) {
            self.next();
            let rhs = self.parse_shift()?;
            lhs = Expr::Binary(BinaryOp::BitAnd, Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn parse_shift(&mut self) -> Result<Expr, String> {
        let mut lhs = self.parse_add()?;
        loop {
            match self.peek() {
                Tok::LShift => {
                    self.next();
                    let rhs = self.parse_add()?;
                    lhs = Expr::Binary(BinaryOp::LShift, Box::new(lhs), Box::new(rhs));
                }
                Tok::RShift => {
                    self.next();
                    let rhs = self.parse_add()?;
                    lhs = Expr::Binary(BinaryOp::RShift, Box::new(lhs), Box::new(rhs));
                }
                _ => break,
            }
        }
        Ok(lhs)
    }

    fn parse_add(&mut self) -> Result<Expr, String> {
        let mut lhs = self.parse_mul()?;
        loop {
            match self.peek() {
                Tok::Plus => {
                    self.next();
                    let rhs = self.parse_mul()?;
                    lhs = Expr::Binary(BinaryOp::Add, Box::new(lhs), Box::new(rhs));
                }
                Tok::Minus => {
                    self.next();
                    let rhs = self.parse_mul()?;
                    lhs = Expr::Binary(BinaryOp::Sub, Box::new(lhs), Box::new(rhs));
                }
                _ => break,
            }
        }
        Ok(lhs)
    }

    fn parse_mul(&mut self) -> Result<Expr, String> {
        let mut lhs = self.parse_unary()?;
        loop {
            match self.peek() {
                Tok::Star => {
                    self.next();
                    let rhs = self.parse_unary()?;
                    lhs = Expr::Binary(BinaryOp::Mul, Box::new(lhs), Box::new(rhs));
                }
                Tok::Slash => {
                    self.next();
                    let rhs = self.parse_unary()?;
                    lhs = Expr::Binary(BinaryOp::Div, Box::new(lhs), Box::new(rhs));
                }
                Tok::DoubleSlash => {
                    self.next();
                    let rhs = self.parse_unary()?;
                    lhs = Expr::Binary(BinaryOp::FloorDiv, Box::new(lhs), Box::new(rhs));
                }
                Tok::Percent => {
                    // Distinguish binary modulo (`10 % 3`) from postfix percent (`10%`)
                    let next_tok = self.toks.get(self.pos + 1).unwrap_or(&Tok::Eof);
                    if Self::starts_primary(next_tok, self.in_abs) {
                        self.next();
                        let rhs = self.parse_unary()?;
                        lhs = Expr::Binary(BinaryOp::Mod, Box::new(lhs), Box::new(rhs));
                    } else {
                        break;
                    }
                }
                tok if Self::starts_primary(tok, self.in_abs) => {
                    // Implicit multiplication: `2x`, `3sin(x)`, `(x+1)(x-1)`
                    if matches!(tok, Tok::Ident(ref s) if s.eq_ignore_ascii_case("xor")) {
                        break;
                    }
                    let rhs = self.parse_unary()?;
                    lhs = Expr::Binary(BinaryOp::Mul, Box::new(lhs), Box::new(rhs));
                }
                _ => break,
            }
        }
        Ok(lhs)
    }

    fn parse_unary(&mut self) -> Result<Expr, String> {
        match self.peek() {
            Tok::Plus => {
                self.next();
                Ok(Expr::Unary(UnaryOp::Pos, Box::new(self.parse_unary()?)))
            }
            Tok::Minus => {
                self.next();
                Ok(Expr::Unary(UnaryOp::Neg, Box::new(self.parse_unary()?)))
            }
            Tok::Tilde => {
                self.next();
                Ok(Expr::Unary(UnaryOp::BitNot, Box::new(self.parse_unary()?)))
            }
            _ => self.parse_pow(),
        }
    }

    fn parse_pow(&mut self) -> Result<Expr, String> {
        let base = self.parse_postfix()?;
        if matches!(self.peek(), Tok::Caret) {
            self.next();
            let exp = self.parse_unary()?;
            return Ok(Expr::Binary(BinaryOp::Pow, Box::new(base), Box::new(exp)));
        }
        Ok(base)
    }

    fn parse_postfix(&mut self) -> Result<Expr, String> {
        let mut expr = self.parse_primary()?;
        loop {
            match self.peek() {
                Tok::Bang => {
                    self.next();
                    expr = Expr::Factorial(Box::new(expr));
                }
                Tok::Percent => {
                    let next_tok = self.toks.get(self.pos + 1).unwrap_or(&Tok::Eof);
                    if Self::starts_primary(next_tok, self.in_abs) {
                        // Leave `%` for binary modulo in `parse_mul`
                        break;
                    }
                    self.next();
                    expr = Expr::Percent(Box::new(expr));
                }
                _ => break,
            }
        }
        Ok(expr)
    }

    fn parse_primary(&mut self) -> Result<Expr, String> {
        match self.next() {
            Tok::Num(v) => Ok(Expr::Num(v)),
            Tok::Ident(name) => {
                // Only treat `name(...)` as a function call when `name` is a known builtin or user fn.
                // Otherwise allow implicit multiplication like `a(x+1)` or `x(y+1)`.
                if matches!(self.peek(), Tok::LParen)
                    && (self.ctx.is_known_func(&name) || name.eq_ignore_ascii_case("log"))
                {
                    self.next(); // consume `(`
                    let mut args = Vec::new();
                    if !matches!(self.peek(), Tok::RParen) {
                        loop {
                            args.push(self.parse_bitor()?);
                            if matches!(self.peek(), Tok::Comma) {
                                self.next();
                            } else {
                                break;
                            }
                        }
                    }
                    if !matches!(self.next(), Tok::RParen) {
                        return Err(format!("'{name}' çağrısında ')' eksik"));
                    }
                    return Ok(Expr::Call(name, args));
                }
                // Check implicit splitting for glued tokens like `sinx` or `2pi` (only simple single-var?)
                Ok(Expr::Var(name))
            }
            Tok::LParen => {
                let inner = self.parse_bitor()?;
                if !matches!(self.next(), Tok::RParen) {
                    return Err("Kapatılmamış '('".into());
                }
                Ok(inner)
            }
            Tok::LBracket => {
                let mut items = Vec::new();
                if !matches!(self.peek(), Tok::RBracket) {
                    loop {
                        items.push(self.parse_bitor()?);
                        if matches!(self.peek(), Tok::Comma) {
                            self.next();
                        } else {
                            break;
                        }
                    }
                }
                if !matches!(self.next(), Tok::RBracket) {
                    return Err("Kapatılmamış '['".into());
                }
                Ok(Expr::List(items))
            }
            Tok::Pipe if !self.in_abs => {
                let prev = self.in_abs;
                self.in_abs = true;
                let inner = self.parse_add()?;
                self.in_abs = prev;
                if !matches!(self.next(), Tok::Pipe) {
                    return Err("Kapatılmamış '|...|'".into());
                }
                Ok(Expr::Call("abs".into(), vec![inner]))
            }
            Tok::Eof => Err("Eksik ifade".into()),
            other => Err(format!("Beklenmeyen simge: {other:?}")),
        }
    }
}

pub fn parse_expr(input: &str, ctx: &EvalContext) -> Result<Expr, String> {
    let toks = tokenize(input)?;
    if matches!(toks.first(), Some(Tok::Eof)) {
        return Err("Boş ifade".into());
    }
    let mut parser = Parser {
        toks,
        pos: 0,
        ctx,
        in_abs: false,
    };
    let expr = parser.parse_bitor()?;
    if !matches!(parser.peek(), Tok::Eof) {
        return Err(format!("Fazladan simge: {:?}", parser.peek()));
    }
    Ok(expr)
}

pub fn eval_str(input: &str, ctx: &EvalContext) -> Result<f64, String> {
    let expr = parse_expr(input, ctx)?;
    eval_expr(&expr, ctx)
}

fn eval_list_arg(arg: &Expr, ctx: &EvalContext, out: &mut Vec<f64>) -> Result<(), String> {
    match arg {
        Expr::List(items) => {
            for it in items {
                out.push(eval_expr(it, ctx)?);
            }
            Ok(())
        }
        Expr::Var(name) => {
            if let Some(list) = ctx.lists.get(name) {
                out.extend(list.iter().copied());
                Ok(())
            } else {
                out.push(eval_expr(arg, ctx)?);
                Ok(())
            }
        }
        other => {
            out.push(eval_expr(other, ctx)?);
            Ok(())
        }
    }
}

pub fn eval_expr(expr: &Expr, ctx: &EvalContext) -> Result<f64, String> {
    let val = match expr {
        Expr::Num(v) => *v,
        Expr::Var(name) => ctx
            .vars
            .get(name)
            .copied()
            .or_else(|| ctx.vars.get(&name.to_ascii_lowercase()).copied())
            .ok_or_else(|| format!("Tanımsız değişken: {name}"))?,
        Expr::List(_) => return Err("Liste doğrudan sayıya dönüştürülemez".into()),
        Expr::Unary(op, inner) => {
            let v = eval_expr(inner, ctx)?;
            match op {
                UnaryOp::Pos => v,
                UnaryOp::Neg => -v,
                UnaryOp::BitNot => !(v as i64) as f64,
            }
        }
        Expr::Percent(inner) => eval_expr(inner, ctx)? / 100.0,
        Expr::Factorial(inner) => factorial_f64(eval_expr(inner, ctx)?)?,
        Expr::Binary(op, lhs, rhs) => {
            let l = eval_expr(lhs, ctx)?;
            // Smart percentage for `a + b%` and `a - b%`
            if matches!(op, BinaryOp::Add | BinaryOp::Sub) {
                if let Expr::Percent(p_inner) = rhs.as_ref() {
                    let pct = eval_expr(p_inner, ctx)? / 100.0;
                    return Ok(if matches!(op, BinaryOp::Add) {
                        l + l * pct
                    } else {
                        l - l * pct
                    });
                }
            }
            let r = eval_expr(rhs, ctx)?;
            match op {
                BinaryOp::Add => l + r,
                BinaryOp::Sub => l - r,
                BinaryOp::Mul => l * r,
                BinaryOp::Div => {
                    if r == 0.0 {
                        return Err("Sıfıra bölünemez".into());
                    }
                    l / r
                }
                BinaryOp::FloorDiv => {
                    if r == 0.0 {
                        return Err("Sıfıra bölünemez".into());
                    }
                    (l / r).floor()
                }
                BinaryOp::Mod => {
                    if r == 0.0 {
                        return Err("Sıfıra göre mod alınamaz".into());
                    }
                    l.rem_euclid(r)
                }
                BinaryOp::Pow => l.powf(r),
                BinaryOp::LShift => {
                    let sh = r as i64;
                    if !(0..64).contains(&sh) {
                        return Err("Kaydırma aralığı 0..63 olmalı".into());
                    }
                    ((l as i64) << sh) as f64
                }
                BinaryOp::RShift => {
                    let sh = r as i64;
                    if !(0..64).contains(&sh) {
                        return Err("Kaydırma aralığı 0..63 olmalı".into());
                    }
                    ((l as i64) >> sh) as f64
                }
                BinaryOp::BitAnd => ((l as i64) & (r as i64)) as f64,
                BinaryOp::BitOr => ((l as i64) | (r as i64)) as f64,
                BinaryOp::BitXor => ((l as i64) ^ (r as i64)) as f64,
            }
        }
        Expr::Call(name, args) => eval_call(name, args, ctx)?,
    };
    if val.is_nan() || val.is_infinite() {
        return Err("Tanımsız sayısal sonuç".into());
    }
    Ok(if val == 0.0 { 0.0 } else { val })
}

fn eval_call(name: &str, args: &[Expr], ctx: &EvalContext) -> Result<f64, String> {
    if let Some(uf) = ctx.funcs.get(name) {
        if args.len() != uf.params.len() {
            return Err(format!("{name} için {} argüman bekleniyor", uf.params.len()));
        }
        let mut sub = ctx.clone();
        for (p, a) in uf.params.iter().zip(args.iter()) {
            let v = eval_expr(a, ctx)?;
            sub.vars.insert(p.clone(), v);
        }
        return eval_expr(&uf.body, &sub);
    }

    let low = name.to_ascii_lowercase();
    let to_rad = |x: f64| if ctx.degrees { x.to_radians() } else { x };
    let from_rad = |x: f64| if ctx.degrees { x.to_degrees() } else { x };

    let need1 = || -> Result<f64, String> {
        if args.len() != 1 {
            return Err(format!("{name} 1 argüman gerektirir"));
        }
        eval_expr(&args[0], ctx)
    };

    match low.as_str() {
        "sin" => Ok(to_rad(need1()?).sin()),
        "cos" => Ok(to_rad(need1()?).cos()),
        "tan" => Ok(to_rad(need1()?).tan()),
        "csc" => Ok(1.0 / to_rad(need1()?).sin()),
        "sec" => Ok(1.0 / to_rad(need1()?).cos()),
        "cot" => Ok(1.0 / to_rad(need1()?).tan()),
        "asin" => Ok(from_rad(need1()?.asin())),
        "acos" => Ok(from_rad(need1()?.acos())),
        "atan" => Ok(from_rad(need1()?.atan())),
        "atan2" => {
            if args.len() != 2 {
                return Err("atan2(y, x) 2 argüman gerektirir".into());
            }
            Ok(from_rad(eval_expr(&args[0], ctx)?.atan2(eval_expr(&args[1], ctx)?)))
        }
        "sinh" => Ok(need1()?.sinh()),
        "cosh" => Ok(need1()?.cosh()),
        "tanh" => Ok(need1()?.tanh()),
        "asinh" => Ok(need1()?.asinh()),
        "acosh" => Ok(need1()?.acosh()),
        "atanh" => Ok(need1()?.atanh()),
        "sqrt" => Ok(need1()?.sqrt()),
        "cbrt" => Ok(need1()?.cbrt()),
        "nroot" => {
            if args.len() != 2 {
                return Err("nroot(x, n) 2 argüman gerektirir".into());
            }
            let x = eval_expr(&args[0], ctx)?;
            let n = eval_expr(&args[1], ctx)?;
            if n == 0.0 {
                return Err("Kök derecesi 0 olamaz".into());
            }
            Ok(if x < 0.0 && (n.round() as i64).abs() % 2 == 1 {
                -(-x).powf(1.0 / n)
            } else {
                x.powf(1.0 / n)
            })
        }
        "ln" => Ok(need1()?.ln()),
        "log" => {
            if args.len() == 1 {
                Ok(eval_expr(&args[0], ctx)?.log10())
            } else if args.len() == 2 {
                Ok(eval_expr(&args[0], ctx)?.log(eval_expr(&args[1], ctx)?))
            } else {
                Err("log(x) veya log(x, taban) kullanın".into())
            }
        }
        "log2" => Ok(need1()?.log2()),
        "log10" => Ok(need1()?.log10()),
        "exp" => Ok(need1()?.exp()),
        "pow" => {
            if args.len() != 2 {
                return Err("pow(a, b) 2 argüman gerektirir".into());
            }
            Ok(eval_expr(&args[0], ctx)?.powf(eval_expr(&args[1], ctx)?))
        }
        "abs" => Ok(need1()?.abs()),
        "sign" => {
            let v = need1()?;
            Ok(if v > 0.0 { 1.0 } else if v < 0.0 { -1.0 } else { 0.0 })
        }
        "floor" => Ok(need1()?.floor()),
        "ceil" => Ok(need1()?.ceil()),
        "round" => {
            if args.len() == 1 {
                Ok(eval_expr(&args[0], ctx)?.round())
            } else if args.len() == 2 {
                let x = eval_expr(&args[0], ctx)?;
                let d = eval_expr(&args[1], ctx)?.clamp(0.0, 12.0);
                let f = 10.0_f64.powf(d);
                Ok((x * f).round() / f)
            } else {
                Err("round(x[, ondalık]) kullanın".into())
            }
        }
        "mod" => {
            if args.len() != 2 {
                return Err("mod(a, b) 2 argüman gerektirir".into());
            }
            let a = eval_expr(&args[0], ctx)?;
            let b = eval_expr(&args[1], ctx)?;
            if b == 0.0 {
                return Err("Sıfıra göre mod alınamaz".into());
            }
            Ok(a.rem_euclid(b))
        }
        "fact" => factorial_f64(need1()?),
        "gcd" => {
            if args.len() != 2 {
                return Err("gcd(a, b) 2 argüman gerektirir".into());
            }
            Ok(gcd_i64(eval_expr(&args[0], ctx)?.round() as i64, eval_expr(&args[1], ctx)?.round() as i64) as f64)
        }
        "lcm" => {
            if args.len() != 2 {
                return Err("lcm(a, b) 2 argüman gerektirir".into());
            }
            let a = (eval_expr(&args[0], ctx)?.round() as i64).abs();
            let b = (eval_expr(&args[1], ctx)?.round() as i64).abs();
            if a == 0 || b == 0 {
                Ok(0.0)
            } else {
                Ok(((a / gcd_i64(a, b)) * b) as f64)
            }
        }
        "ncr" => {
            if args.len() != 2 {
                return Err("nCr(n, r) 2 argüman gerektirir".into());
            }
            let n = eval_expr(&args[0], ctx)?.round() as i64;
            let r = eval_expr(&args[1], ctx)?.round() as i64;
            comb_f64(n, r)
        }
        "npr" => {
            if args.len() != 2 {
                return Err("nPr(n, r) 2 argüman gerektirir".into());
            }
            let n = eval_expr(&args[0], ctx)?.round() as i64;
            let r = eval_expr(&args[1], ctx)?.round() as i64;
            perm_f64(n, r)
        }
        "mean" | "median" | "stdev" | "stdevp" | "var" | "varp" | "mad" | "min" | "max"
        | "total" | "sum" | "count" | "length" => {
            let mut vals = Vec::new();
            for a in args {
                eval_list_arg(a, ctx, &mut vals)?;
            }
            eval_stats(&low, &mut vals)
        }
        _ => Err(format!("Tanımsız fonksiyon: {name}")),
    }
}

fn eval_stats(name: &str, vals: &mut [f64]) -> Result<f64, String> {
    if vals.is_empty() {
        return Err(format!("{name} için en az 1 değer gerekli"));
    }
    let n = vals.len() as f64;
    let sum: f64 = vals.iter().sum();
    let mean = sum / n;
    match name {
        "mean" => Ok(mean),
        "total" | "sum" => Ok(sum),
        "count" | "length" => Ok(n),
        "min" => Ok(vals.iter().copied().fold(f64::INFINITY, f64::min)),
        "max" => Ok(vals.iter().copied().fold(f64::NEG_INFINITY, f64::max)),
        "median" => {
            vals.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            let mid = vals.len() / 2;
            if vals.len() % 2 == 1 {
                Ok(vals[mid])
            } else {
                Ok((vals[mid - 1] + vals[mid]) / 2.0)
            }
        }
        "mad" => Ok(vals.iter().map(|v| (v - mean).abs()).sum::<f64>() / n),
        "varp" => Ok(vals.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / n),
        "stdevp" => Ok((vals.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / n).sqrt()),
        "var" => {
            if vals.len() < 2 {
                return Err("Örneklem varyansı için en az 2 değer gerekli".into());
            }
            Ok(vals.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / (n - 1.0))
        }
        "stdev" => {
            if vals.len() < 2 {
                return Err("Örneklem standart sapması için en az 2 değer gerekli".into());
            }
            Ok((vals.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / (n - 1.0)).sqrt())
        }
        _ => Err("Bilinmeyen istatistik fonksiyonu".into()),
    }
}

pub fn factorial_f64(val: f64) -> Result<f64, String> {
    if val < 0.0 || (val - val.round()).abs() > 1e-9 {
        return Err("Faktöriyel yalnızca negatif olmayan tam sayılar içindir".into());
    }
    let n = val.round() as u64;
    if n > 170 {
        return Err("Faktöriyel sınırı aşıldı (en fazla 170!)".into());
    }
    let mut acc = 1.0_f64;
    for k in 2..=n {
        acc *= k as f64;
    }
    Ok(acc)
}

fn comb_f64(n: i64, r: i64) -> Result<f64, String> {
    if n < 0 || r < 0 || r > n || n > 170 {
        return Err("nCr(n, r): 0 <= r <= n <= 170 olmalı".into());
    }
    let k = r.min(n - r) as u64;
    let mut res = 1.0_f64;
    for i in 1..=k {
        res *= (n as u64 - k + i) as f64;
        res /= i as f64;
    }
    Ok(res.round())
}

fn perm_f64(n: i64, r: i64) -> Result<f64, String> {
    if n < 0 || r < 0 || r > n || n > 170 {
        return Err("nPr(n, r): 0 <= r <= n <= 170 olmalı".into());
    }
    let mut res = 1.0_f64;
    for i in 0..r as u64 {
        res *= (n as u64 - i) as f64;
    }
    Ok(res.round())
}

fn gcd_i64(mut a: i64, mut b: i64) -> i64 {
    a = a.abs();
    b = b.abs();
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    a.max(1)
}

pub fn format_number(val: f64) -> String {
    if !val.is_finite() {
        return "Tanımsız".into();
    }
    let clean = if val.abs() < 1e-13 { 0.0 } else { val };
    if (clean - clean.round()).abs() < 1e-11 && clean.abs() < 1e15 {
        return format!("{}", clean.round() as i64);
    }
    if clean.abs() >= 1e12 || (clean != 0.0 && clean.abs() < 1e-6) {
        return format!("{clean:.8e}");
    }
    let s = format!("{clean:.10}");
    let trimmed = s.trim_end_matches('0').trim_end_matches('.');
    if trimmed == "-0" || trimmed.is_empty() {
        "0".into()
    } else {
        trimmed.to_string()
    }
}

/// Continued-fraction rational approximation (`max_den = 10_000`, `tol = 1e-9`).
pub fn float_to_fraction(val: f64) -> Option<(i64, i64)> {
    if !val.is_finite() || val.abs() > 1e9 {
        return None;
    }
    let sign = if val < 0.0 { -1_i64 } else { 1_i64 };
    let x0 = val.abs();
    let max_den = 10_000_i64;
    let tol = 1e-9;

    let (mut h1, mut h2) = (1_i64, 0_i64);
    let (mut k1, mut k2) = (0_i64, 1_i64);
    let mut b = x0;
    for _ in 0..32 {
        let a = b.floor() as i64;
        let h = a.saturating_mul(h1).saturating_add(h2);
        let k = a.saturating_mul(k1).saturating_add(k2);
        if k > max_den || k <= 0 {
            break;
        }
        h2 = h1;
        h1 = h;
        k2 = k1;
        k1 = k;
        let approx = (h1 as f64) / (k1 as f64);
        if (x0 - approx).abs() < tol * x0.max(1.0) {
            return if k1 == 1 {
                Some((sign * h1, 1))
            } else {
                let g = gcd_i64(h1, k1);
                Some((sign * (h1 / g), k1 / g))
            };
        }
        let rem = b - (a as f64);
        if rem.abs() < 1e-12 {
            break;
        }
        b = 1.0 / rem;
    }
    None
}

pub fn format_as_fraction_or_decimal(val: f64, as_fraction: bool) -> String {
    if as_fraction {
        if let Some((num, den)) = float_to_fraction(val) {
            if den == 1 {
                return format!("{num}");
            }
            return format!("{num}/{den}");
        }
    }
    format_number(val)
}

pub fn expr_free_vars(expr: &Expr, bound: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    collect_vars(expr, bound, &mut seen, &mut out);
    out
}

fn collect_vars(expr: &Expr, bound: &[String], seen: &mut HashSet<String>, out: &mut Vec<String>) {
    match expr {
        Expr::Num(_) => {}
        Expr::Var(name) => {
            if !bound.iter().any(|b| b == name)
                && !matches!(name.as_str(), "pi" | "e" | "tau" | "phi" | "ans" | "x1" | "y1")
                && seen.insert(name.clone())
            {
                out.push(name.clone());
            }
        }
        Expr::List(items) => {
            for it in items {
                collect_vars(it, bound, seen, out);
            }
        }
        Expr::Unary(_, e) | Expr::Factorial(e) | Expr::Percent(e) => {
            collect_vars(e, bound, seen, out);
        }
        Expr::Binary(_, a, b) => {
            collect_vars(a, bound, seen, out);
            collect_vars(b, bound, seen, out);
        }
        Expr::Call(_, args) => {
            for a in args {
                collect_vars(a, bound, seen, out);
            }
        }
    }
}
