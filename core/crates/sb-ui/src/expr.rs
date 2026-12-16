// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! A tiny safe expression language: numbers, text, booleans, `{variables}`, arithmetic,
//! comparisons, `and or not`, and `if min max clamp abs`. No loops, no state, bounded size.

use std::fmt;

/// A value.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// Number.
    Num(f64),
    /// True or false.
    Bool(bool),
    /// Text.
    Text(String),
}

impl Value {
    /// Text form, as used when filling `{name}` into a template.
    pub fn show(&self) -> String {
        match self {
            Value::Num(n) if n.fract() == 0.0 && n.abs() < 1e15 => format!("{}", *n as i64),
            Value::Num(n) => format!("{n}"),
            Value::Bool(b) => b.to_string(),
            Value::Text(t) => t.clone(),
        }
    }
}

/// Where variables come from.
pub trait Env {
    /// The current value of a variable such as `sel.channel` or `x32-main:ch/01/fader`.
    fn get(&self, name: &str) -> Option<Value>;
}

impl Env for std::collections::BTreeMap<String, Value> {
    fn get(&self, name: &str) -> Option<Value> {
        std::collections::BTreeMap::get(self, name).cloned()
    }
}

/// A parse or evaluation problem, written to be spoken.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExprError(pub String);

impl fmt::Display for ExprError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ExprError {}

fn err<T>(msg: impl Into<String>) -> Result<T, ExprError> {
    Err(ExprError(msg.into()))
}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Num(f64),
    Str(String),
    Var(String),
    Ident(String),
    Op(&'static str),
    LParen,
    RParen,
    Comma,
}

/// Longest expression accepted, in characters.
pub const MAX_LEN: usize = 500;
const MAX_DEPTH: usize = 32;

fn lex(src: &str) -> Result<Vec<Tok>, ExprError> {
    if src.chars().count() > MAX_LEN {
        return err(format!(
            "This expression is longer than {MAX_LEN} characters. Split it into smaller ones."
        ));
    }
    let cs: Vec<char> = src.chars().collect();
    let mut i = 0;
    let mut out = vec![];
    while i < cs.len() {
        let c = cs[i];
        match c {
            ' ' | '\t' | '\n' => i += 1,
            '(' => {
                out.push(Tok::LParen);
                i += 1
            }
            ')' => {
                out.push(Tok::RParen);
                i += 1
            }
            ',' => {
                out.push(Tok::Comma);
                i += 1
            }
            '{' => {
                let end = cs[i..].iter().position(|&x| x == '}');
                let Some(end) = end else {
                    return err("A { is not closed. Variables are written {like.this}.");
                };
                let name: String = cs[i + 1..i + end].iter().collect();
                if name.trim().is_empty() {
                    return err("There is an empty {} where a variable name should be.");
                }
                out.push(Tok::Var(name.trim().to_string()));
                i += end + 1;
            }
            '"' | '\'' => {
                let end = cs[i + 1..].iter().position(|&x| x == c);
                let Some(end) = end else {
                    return err("A text value is missing its closing quote.");
                };
                out.push(Tok::Str(cs[i + 1..i + 1 + end].iter().collect()));
                i += end + 2;
            }
            '0'..='9' | '.' => {
                let s = i;
                while i < cs.len() && (cs[i].is_ascii_digit() || cs[i] == '.') {
                    i += 1;
                }
                let t: String = cs[s..i].iter().collect();
                match t.parse() {
                    Ok(n) => out.push(Tok::Num(n)),
                    Err(_) => return err(format!("{t} is not a number.")),
                }
            }
            c if c.is_ascii_alphabetic() || c == '_' => {
                let s = i;
                while i < cs.len() && (cs[i].is_ascii_alphanumeric() || cs[i] == '_') {
                    i += 1;
                }
                out.push(Tok::Ident(cs[s..i].iter().collect()));
            }
            _ => {
                let two: String = cs[i..(i + 2).min(cs.len())].iter().collect();
                let op = match two.as_str() {
                    "<=" => Some("<="),
                    ">=" => Some(">="),
                    "==" => Some("=="),
                    "!=" => Some("!="),
                    _ => None,
                };
                if let Some(op) = op {
                    out.push(Tok::Op(op));
                    i += 2;
                } else {
                    let op = match c {
                        '+' => "+",
                        '-' => "-",
                        '*' => "*",
                        '/' => "/",
                        '<' => "<",
                        '>' => ">",
                        other => return err(format!("The character {other} is not allowed in an expression.")),
                    };
                    out.push(Tok::Op(op));
                    i += 1;
                }
            }
        }
    }
    Ok(out)
}

/// A parsed expression.
#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    /// A literal.
    Lit(Value),
    /// A variable.
    Var(String),
    /// Unary minus.
    Neg(Box<Expr>),
    /// Logical not.
    Not(Box<Expr>),
    /// Binary operation.
    Bin(&'static str, Box<Expr>, Box<Expr>),
    /// Function call.
    Call(String, Vec<Expr>),
}

struct Parser {
    t: Vec<Tok>,
    p: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.t.get(self.p)
    }
    fn ident_is(&self, word: &str) -> bool {
        matches!(self.peek(), Some(Tok::Ident(w)) if w == word)
    }
    fn or(&mut self, d: usize) -> Result<Expr, ExprError> {
        let mut l = self.and(d)?;
        while self.ident_is("or") {
            self.p += 1;
            l = Expr::Bin("or", l.into(), self.and(d)?.into());
        }
        Ok(l)
    }
    fn and(&mut self, d: usize) -> Result<Expr, ExprError> {
        let mut l = self.not(d)?;
        while self.ident_is("and") {
            self.p += 1;
            l = Expr::Bin("and", l.into(), self.not(d)?.into());
        }
        Ok(l)
    }
    fn not(&mut self, d: usize) -> Result<Expr, ExprError> {
        if self.ident_is("not") {
            self.p += 1;
            return Ok(Expr::Not(self.not(d + 1)?.into()));
        }
        self.cmp(d)
    }
    fn cmp(&mut self, d: usize) -> Result<Expr, ExprError> {
        let l = self.sum(d)?;
        if let Some(Tok::Op(op)) = self.peek().cloned()
            && ["<", "<=", ">", ">=", "==", "!="].contains(&op)
        {
            self.p += 1;
            return Ok(Expr::Bin(op, l.into(), self.sum(d)?.into()));
        }
        Ok(l)
    }
    fn sum(&mut self, d: usize) -> Result<Expr, ExprError> {
        let mut l = self.prod(d)?;
        while let Some(Tok::Op(op)) = self.peek().cloned() {
            if op != "+" && op != "-" {
                break;
            }
            self.p += 1;
            l = Expr::Bin(op, l.into(), self.prod(d)?.into());
        }
        Ok(l)
    }
    fn prod(&mut self, d: usize) -> Result<Expr, ExprError> {
        let mut l = self.unary(d)?;
        while let Some(Tok::Op(op)) = self.peek().cloned() {
            if op != "*" && op != "/" {
                break;
            }
            self.p += 1;
            l = Expr::Bin(op, l.into(), self.unary(d)?.into());
        }
        Ok(l)
    }
    fn unary(&mut self, d: usize) -> Result<Expr, ExprError> {
        if matches!(self.peek(), Some(Tok::Op("-"))) {
            self.p += 1;
            return Ok(Expr::Neg(self.unary(d + 1)?.into()));
        }
        self.atom(d)
    }
    fn atom(&mut self, d: usize) -> Result<Expr, ExprError> {
        if d > MAX_DEPTH {
            return err("This expression nests too deeply. Simplify it.");
        }
        let Some(tok) = self.peek().cloned() else {
            return err("The expression ends too soon.");
        };
        self.p += 1;
        match tok {
            Tok::Num(n) => Ok(Expr::Lit(Value::Num(n))),
            Tok::Str(s) => Ok(Expr::Lit(Value::Text(s))),
            Tok::Var(v) => Ok(Expr::Var(v)),
            Tok::LParen => {
                let e = self.or(d + 1)?;
                if self.peek() != Some(&Tok::RParen) {
                    return err("A ( is not closed.");
                }
                self.p += 1;
                Ok(e)
            }
            Tok::Ident(w) if w == "true" => Ok(Expr::Lit(Value::Bool(true))),
            Tok::Ident(w) if w == "false" => Ok(Expr::Lit(Value::Bool(false))),
            Tok::Ident(name) => {
                if self.peek() != Some(&Tok::LParen) {
                    return err(format!(
                        "{name} is not a known word. Variables go in braces, like {{{name}}}."
                    ));
                }
                self.p += 1;
                let mut args = vec![];
                if self.peek() == Some(&Tok::RParen) {
                    self.p += 1;
                } else {
                    loop {
                        args.push(self.or(d + 1)?);
                        match self.peek() {
                            Some(Tok::Comma) => self.p += 1,
                            Some(Tok::RParen) => {
                                self.p += 1;
                                break;
                            }
                            _ => return err(format!("The call to {name} is missing a ) or a comma.")),
                        }
                    }
                }
                let (lo, hi) = match name.as_str() {
                    "if" | "clamp" => (3, 3),
                    "min" | "max" => (2, 2),
                    "abs" => (1, 1),
                    _ => {
                        return err(format!(
                            "There is no function called {name}. The functions are if, min, max, clamp and abs."
                        ));
                    }
                };
                if args.len() < lo || args.len() > hi {
                    return err(format!(
                        "{name} needs {lo} value{}, and was given {}.",
                        if lo == 1 { "" } else { "s" },
                        args.len()
                    ));
                }
                Ok(Expr::Call(name, args))
            }
            Tok::RParen => err("There is a ) with no ( before it."),
            Tok::Comma => err("There is a comma where a value should be."),
            Tok::Op(op) => err(format!("There is a {op} where a value should be.")),
        }
    }
}

impl Expr {
    /// Parses an expression.
    pub fn parse(src: &str) -> Result<Expr, ExprError> {
        let mut p = Parser { t: lex(src)?, p: 0 };
        if p.t.is_empty() {
            return err("The expression is empty.");
        }
        let e = p.or(0)?;
        if p.p != p.t.len() {
            return err("There is something extra after the end of the expression.");
        }
        Ok(e)
    }

    /// The variables the expression reads.
    pub fn variables(&self) -> Vec<String> {
        fn walk(e: &Expr, out: &mut Vec<String>) {
            match e {
                Expr::Lit(_) => {}
                Expr::Var(v) => out.push(v.clone()),
                Expr::Neg(a) | Expr::Not(a) => walk(a, out),
                Expr::Bin(_, a, b) => {
                    walk(a, out);
                    walk(b, out);
                }
                Expr::Call(_, args) => args.iter().for_each(|a| walk(a, out)),
            }
        }
        let mut v = vec![];
        walk(self, &mut v);
        v
    }

    /// Evaluates against the current variables.
    pub fn eval(&self, env: &dyn Env) -> Result<Value, ExprError> {
        fn num(v: Value, what: &str) -> Result<f64, ExprError> {
            match v {
                Value::Num(n) => Ok(n),
                other => err(format!("{what} needs a number, but got {}.", other.show())),
            }
        }
        fn truth(v: Value) -> Result<bool, ExprError> {
            match v {
                Value::Bool(b) => Ok(b),
                other => err(format!("A true or false value was needed, but got {}.", other.show())),
            }
        }
        match self {
            Expr::Lit(v) => Ok(v.clone()),
            Expr::Var(name) => env
                .get(name)
                .ok_or_else(|| ExprError(format!("The variable {name} has no value yet."))),
            Expr::Neg(a) => Ok(Value::Num(-num(a.eval(env)?, "Minus")?)),
            Expr::Not(a) => Ok(Value::Bool(!truth(a.eval(env)?)?)),
            Expr::Bin(op, a, b) => match *op {
                "and" => Ok(Value::Bool(truth(a.eval(env)?)? && truth(b.eval(env)?)?)),
                "or" => Ok(Value::Bool(truth(a.eval(env)?)? || truth(b.eval(env)?)?)),
                "==" | "!=" => {
                    let (x, y) = (a.eval(env)?, b.eval(env)?);
                    Ok(Value::Bool((x == y) == (*op == "==")))
                }
                "<" | "<=" | ">" | ">=" => {
                    let (x, y) = (num(a.eval(env)?, op)?, num(b.eval(env)?, op)?);
                    Ok(Value::Bool(match *op {
                        "<" => x < y,
                        "<=" => x <= y,
                        ">" => x > y,
                        _ => x >= y,
                    }))
                }
                "+" => match (a.eval(env)?, b.eval(env)?) {
                    (Value::Text(x), y) => Ok(Value::Text(x + &y.show())),
                    (x, Value::Text(y)) => Ok(Value::Text(x.show() + &y)),
                    (x, y) => Ok(Value::Num(num(x, "Plus")? + num(y, "Plus")?)),
                },
                "-" => Ok(Value::Num(num(a.eval(env)?, "Minus")? - num(b.eval(env)?, "Minus")?)),
                "*" => Ok(Value::Num(num(a.eval(env)?, "Times")? * num(b.eval(env)?, "Times")?)),
                _ => {
                    let d = num(b.eval(env)?, "Divide")?;
                    if d == 0.0 {
                        return err("The expression divides by zero.");
                    }
                    Ok(Value::Num(num(a.eval(env)?, "Divide")? / d))
                }
            },
            Expr::Call(name, args) => match name.as_str() {
                "if" => {
                    if truth(args[0].eval(env)?)? {
                        args[1].eval(env)
                    } else {
                        args[2].eval(env)
                    }
                }
                "min" => Ok(Value::Num(
                    num(args[0].eval(env)?, "min")?.min(num(args[1].eval(env)?, "min")?),
                )),
                "max" => Ok(Value::Num(
                    num(args[0].eval(env)?, "max")?.max(num(args[1].eval(env)?, "max")?),
                )),
                "abs" => Ok(Value::Num(num(args[0].eval(env)?, "abs")?.abs())),
                _ => {
                    let (x, lo, hi) = (
                        num(args[0].eval(env)?, "clamp")?,
                        num(args[1].eval(env)?, "clamp")?,
                        num(args[2].eval(env)?, "clamp")?,
                    );
                    if lo > hi {
                        return err("clamp was given a lowest value above its highest.");
                    }
                    Ok(Value::Num(x.clamp(lo, hi)))
                }
            },
        }
    }

    /// Evaluates and requires true or false.
    pub fn eval_bool(&self, env: &dyn Env) -> Result<bool, ExprError> {
        match self.eval(env)? {
            Value::Bool(b) => Ok(b),
            other => err(format!("A true or false value was needed, but got {}.", other.show())),
        }
    }
}

/// Fills `{name}` in a template such as "ch/{sel.channel}/mix/on". Channel numbers are padded
/// to two digits when written `{sel.channel:02}`.
pub fn interpolate(template: &str, env: &dyn Env) -> Result<String, ExprError> {
    let mut out = String::new();
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let Some(end) = rest[start..].find('}') else {
            return err("A { in a name is not closed.");
        };
        let inner = &rest[start + 1..start + end];
        let (name, pad) = match inner.split_once(':') {
            Some((n, p)) if p.chars().all(|c| c.is_ascii_digit()) && !p.is_empty() => (n, Some(p)),
            _ => (inner, None),
        };
        let v = env
            .get(name.trim())
            .ok_or_else(|| ExprError(format!("The variable {name} has no value yet.")))?;
        let mut s = v.show();
        if let Some(p) = pad {
            let width: usize = p.trim_start_matches('0').parse().unwrap_or(0);
            if p.starts_with('0') {
                while s.len() < width {
                    s.insert(0, '0');
                }
            }
        }
        out.push_str(&s);
        rest = &rest[start + end + 1..];
    }
    out.push_str(rest);
    Ok(out)
}
