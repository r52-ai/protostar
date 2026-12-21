// SPDX-License-Identifier: MIT OR Apache-2.0
//! The expression language (r52 ADR 0003, ADR 0049; data-model.md,
//! Expressions): arithmetic, comparisons, `cond ? a : b`, lists, function
//! calls, and references such as `Grade1.gain.r`. An expression has no side
//! effects and no loops, and its size and depth are limited, so one from a
//! stranger's comp can do no harm.
//!
//! This module knows the language and nothing of comps: what a name or a
//! reference means is asked of an [`Env`]. [`crate::links`] is the comp's;
//! a recipe's `first_pass` has its own.

use std::fmt;

/// The longest expression, in characters.
const MAX_CHARS: usize = 4000;
/// How deep brackets may nest.
const MAX_NESTING: usize = 48;
/// How tall an expression's tree may be: `1 + 1 + …` grows it by one a term.
const MAX_HEIGHT: usize = 150;
/// How deep evaluation may go, through every reference it follows.
pub const MAX_DEPTH: usize = 240;

/// What an expression gives.
#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    /// A number. True is 1 and false is 0.
    Num(f64),
    /// Numbers side by side: a vector, a colour, a value per channel.
    List(Vec<f64>),
    /// Text: a choice's id, a path.
    Text(String),
    /// A recipe slot's name, as a first pass gives it to a function.
    Slot(String),
}

impl Val {
    /// What it is, for a sentence: "a number".
    #[must_use]
    pub fn describe(&self) -> String {
        match self {
            Val::Num(_) => "a number".into(),
            Val::List(l) => format!("a list of {} numbers", l.len()),
            Val::Text(t) => format!("the text {t:?}"),
            Val::Slot(s) => format!("the slot {s}"),
        }
    }

    /// The number an item of a list is.
    fn number(self) -> Result<f64> {
        match self {
            Val::Num(n) => Ok(n),
            v => Err(wrong(format!("a list holds numbers, not {}", v.describe()))),
        }
    }

    fn truth(&self) -> Option<bool> {
        match self {
            Val::Num(n) => Some(*n != 0.0),
            _ => None,
        }
    }
}

/// Why an expression failed, and where in it.
#[derive(Clone, Debug, PartialEq)]
pub struct Fault {
    /// The character, counted from 1; `None` when it isn't about one place.
    pub at: Option<usize>,
    pub kind: FaultKind,
    pub message: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaultKind {
    /// It isn't an expression.
    Parse,
    /// It names a node that isn't there.
    Node,
    /// It names a parameter that isn't there.
    Param,
    /// It depends on itself.
    Cycle,
    /// Its values don't go together.
    Type,
    /// It gives no finite number at this frame; at another it may.
    Finite,
}

impl Fault {
    #[must_use]
    pub fn new(kind: FaultKind, message: impl Into<String>) -> Self {
        Self { at: None, kind, message: message.into() }
    }

    fn parse(at: usize, message: impl Into<String>) -> Self {
        Self { at: Some(at + 1), kind: FaultKind::Parse, message: message.into() }
    }

    /// The same, at this character unless it says where already.
    fn or_at(mut self, at: usize) -> Self {
        self.at.get_or_insert(at + 1);
        self
    }
}

fn wrong(message: impl Into<String>) -> Fault {
    Fault::new(FaultKind::Type, message)
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)?;
        match self.at {
            Some(at) => write!(f, " (character {at})"),
            None => Ok(()),
        }
    }
}

type Result<T, E = Fault> = std::result::Result<T, E>;

/// A name, or names joined by dots, as it stands in the text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ref {
    pub path: Vec<String>,
    /// Where it starts, in characters from 0, and how many it takes.
    pub start: usize,
    pub len: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Op {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
    And,
    Or,
}

#[derive(Clone, Debug, PartialEq)]
enum Node {
    Num(f64),
    Text(String),
    /// A reference, by its place in [`Expr::refs`].
    Ref(usize),
    Neg(Box<Tree>),
    Not(Box<Tree>),
    Bin(Op, Box<Tree>, Box<Tree>),
    If(Box<Tree>, Box<Tree>, Box<Tree>),
    List(Vec<Tree>),
    Call(String, Vec<Tree>),
}

#[derive(Clone, Debug, PartialEq)]
struct Tree {
    node: Node,
    /// The character it is about, from 0.
    at: usize,
    height: usize,
}

/// An expression, parsed.
#[derive(Clone, Debug, PartialEq)]
pub struct Expr {
    root: Tree,
    /// The names it uses, in order.
    pub refs: Vec<Ref>,
}

/// What the names in an expression mean.
pub trait Env {
    /// A name or a reference's value; at `frame` instead of the one being
    /// worked out, for `value_at`.
    ///
    /// # Errors
    /// When there is no such thing, or it has no value.
    fn value(&mut self, r: &Ref, frame: Option<f64>) -> Result<Val>;

    /// The frames of a reference's keys, in order.
    ///
    /// # Errors
    /// When there is no such thing.
    fn keys(&mut self, r: &Ref) -> Result<Vec<f64>>;

    /// The frame being worked out.
    fn frame(&self) -> f64;

    /// A function that isn't built in: one `parse_with` was told of.
    ///
    /// # Errors
    /// When it fails.
    fn call(&mut self, name: &str, args: &[Val]) -> Result<Val>;

    /// How deep evaluation is, through every reference followed.
    fn depth(&mut self) -> &mut usize;
}

/// The built-in functions: name, the fewest and most arguments, and what it
/// takes, for messages and for help.
pub const FUNCTIONS: [(&str, usize, usize, &str); 28] = [
    ("abs", 1, 1, "abs(x)"),
    ("ceil", 1, 1, "ceil(x)"),
    ("clamp", 3, 3, "clamp(x, low, high)"),
    ("cos", 1, 1, "cos(radians)"),
    ("degrees", 1, 1, "degrees(radians)"),
    ("exp", 1, 1, "exp(x)"),
    ("floor", 1, 1, "floor(x)"),
    ("fract", 1, 1, "fract(x)"),
    ("lerp", 3, 3, "lerp(a, b, t)"),
    ("log", 1, 1, "log(x)"),
    ("max", 1, 16, "max(a, b, …)"),
    ("mean", 1, 1, "mean(list)"),
    ("min", 1, 16, "min(a, b, …)"),
    ("next_key", 1, 1, "next_key(Node.parameter)"),
    ("noise", 1, 2, "noise(x, seed)"),
    ("pow", 2, 2, "pow(x, power)"),
    ("prev_key", 1, 1, "prev_key(Node.parameter)"),
    ("radians", 1, 1, "radians(degrees)"),
    ("random", 1, 1, "random(seed)"),
    ("remap", 5, 5, "remap(x, from_low, from_high, to_low, to_high)"),
    ("round", 1, 1, "round(x)"),
    ("sign", 1, 1, "sign(x)"),
    ("sin", 1, 1, "sin(radians)"),
    ("smoothstep", 3, 3, "smoothstep(low, high, x)"),
    ("sqrt", 1, 1, "sqrt(x)"),
    ("tan", 1, 1, "tan(radians)"),
    ("trunc", 1, 1, "trunc(x)"),
    ("value_at", 2, 2, "value_at(Node.parameter, frame)"),
];

// ---- Reading --------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Num(f64),
    Text(String),
    /// Names joined by dots.
    Path(Vec<String>),
    Sym(&'static str),
}

const SYMBOLS: [&str; 21] =
    ["<=", ">=", "==", "!=", "&&", "||", "+", "-", "*", "/", "%", "<", ">", "!", "?", ":", "(", ")", "[", "]", ","];

/// The tokens of `src`, each with where it starts and ends.
fn tokens(src: &str) -> Result<Vec<(Tok, usize, usize)>> {
    let c: Vec<char> = src.chars().collect();
    if c.len() > MAX_CHARS {
        return Err(Fault::parse(MAX_CHARS, format!("an expression is at most {MAX_CHARS} characters")));
    }
    let digit = |i: usize| c.get(i).is_some_and(char::is_ascii_digit);
    let letter = |i: usize| c.get(i).is_some_and(|c| c.is_ascii_alphabetic() || *c == '_');
    let mut out = Vec::new();
    let mut i = 0;
    while i < c.len() {
        let start = i;
        if c[i].is_whitespace() {
            i += 1;
            continue;
        }
        let tok = if digit(i) || (c[i] == '.' && digit(i + 1)) {
            while digit(i) || c.get(i) == Some(&'.') {
                i += 1;
            }
            let signed = matches!(c.get(i + 1), Some('-' | '+'));
            if matches!(c.get(i), Some('e' | 'E')) && digit(i + 1 + usize::from(signed)) {
                i += 2;
                while digit(i) {
                    i += 1;
                }
            }
            let text: String = c[start..i].iter().collect();
            Tok::Num(text.parse().map_err(|_| Fault::parse(start, format!("{text} isn't a number")))?)
        } else if letter(i) {
            let mut path = Vec::new();
            loop {
                let from = i;
                while letter(i) || digit(i) {
                    i += 1;
                }
                path.push(c[from..i].iter().collect());
                if c.get(i) == Some(&'.') && letter(i + 1) {
                    i += 1;
                } else {
                    break;
                }
            }
            Tok::Path(path)
        } else if c[i] == '"' {
            i += 1;
            while i < c.len() && c[i] != '"' {
                i += 1;
            }
            if i == c.len() {
                return Err(Fault::parse(start, "this text has no closing \""));
            }
            i += 1;
            Tok::Text(c[start + 1..i - 1].iter().collect())
        } else {
            let next: String = c[i..(i + 2).min(c.len())].iter().collect();
            let Some(s) = SYMBOLS.iter().find(|s| next.starts_with(**s)) else {
                let hint = match c[i] {
                    '=' => ": use == to compare",
                    '&' | '|' => ": use && and ||",
                    '^' => ": use pow(x, power)",
                    '\'' => ": text goes in \"double quotes\"",
                    '.' => ": a name goes after a dot, as in Grade1.gain",
                    _ => "",
                };
                return Err(Fault::parse(i, format!("{:?} isn't part of an expression{hint}", c[i])));
            };
            i += s.len();
            Tok::Sym(s)
        };
        out.push((tok, start, i));
    }
    Ok(out)
}

struct Parser<'a> {
    toks: Vec<(Tok, usize, usize)>,
    i: usize,
    end: usize,
    nesting: usize,
    refs: Vec<Ref>,
    /// Functions known beside the built-in ones.
    extra: &'a [&'a str],
}

/// Reads an expression.
///
/// # Errors
/// When it isn't one, saying at which character.
pub fn parse(src: &str) -> Result<Expr> {
    parse_with(src, &[])
}

/// Reads an expression that may call `extra` functions too.
///
/// # Errors
/// When it isn't one, saying at which character.
pub fn parse_with(src: &str, extra: &[&str]) -> Result<Expr> {
    let toks = tokens(src)?;
    let mut p = Parser { toks, i: 0, end: src.chars().count(), nesting: 0, refs: Vec::new(), extra };
    if p.toks.is_empty() {
        return Err(Fault::parse(0, "there is no expression here"));
    }
    let root = p.choice()?;
    if let Some((tok, at, _)) = p.toks.get(p.i) {
        return Err(Fault::parse(*at, format!("{} is left over: an operator is missing before it", show(tok))));
    }
    Ok(Expr { root, refs: p.refs })
}

fn show(t: &Tok) -> String {
    match t {
        Tok::Num(n) => n.to_string(),
        Tok::Text(t) => format!("{t:?}"),
        Tok::Path(p) => p.join("."),
        Tok::Sym(s) => (*s).to_owned(),
    }
}

impl Parser<'_> {
    /// Where the next token starts, or the text ends.
    fn at(&self) -> usize {
        self.toks.get(self.i).map_or(self.end, |t| t.1)
    }

    fn eat(&mut self, sym: &str) -> bool {
        let found = matches!(self.toks.get(self.i), Some((Tok::Sym(s), ..)) if *s == sym);
        self.i += usize::from(found);
        found
    }

    fn need(&mut self, sym: &str, open: usize, what: &str) -> Result<()> {
        if self.eat(sym) {
            return Ok(());
        }
        match self.toks.get(self.i) {
            Some((t, at, _)) => Err(Fault::parse(*at, format!("{} where {sym} should be", show(t)))),
            None => Err(Fault::parse(open, format!("{what} has no {sym}"))),
        }
    }

    fn tree(&self, node: Node, at: usize) -> Result<Tree> {
        let below = match &node {
            Node::Num(_) | Node::Text(_) | Node::Ref(_) => 0,
            Node::Neg(a) | Node::Not(a) => a.height,
            Node::Bin(_, a, b) => a.height.max(b.height),
            Node::If(a, b, c) => a.height.max(b.height).max(c.height),
            Node::List(l) | Node::Call(_, l) => l.iter().map(|t| t.height).max().unwrap_or(0),
        };
        if below >= MAX_HEIGHT {
            return Err(Fault::parse(at, "this expression is too long: split it over several parameters"));
        }
        Ok(Tree { node, at, height: below + 1 })
    }

    /// `cond ? a : b`, or what binds tighter.
    fn choice(&mut self) -> Result<Tree> {
        self.nesting += 1;
        if self.nesting > MAX_NESTING {
            return Err(Fault::parse(self.at(), "the brackets nest too deep"));
        }
        let cond = self.binary(0)?;
        let at = self.at();
        let out = if self.eat("?") {
            let a = self.choice()?;
            self.need(":", at, "this ?")?;
            let b = self.choice()?;
            self.tree(Node::If(cond.into(), a.into(), b.into()), at)?
        } else {
            cond
        };
        self.nesting -= 1;
        Ok(out)
    }

    /// Operators of `level` and tighter, loosest first; each level groups
    /// from the left. The levels are climbed in one loop, so a bracket costs
    /// the stack little.
    fn binary(&mut self, level: usize) -> Result<Tree> {
        let mut left = self.unary()?;
        loop {
            let at = self.at();
            let Some((op, of)) = self.operator(level) else { return Ok(left) };
            let right = self.binary(of + 1)?;
            left = self.tree(Node::Bin(op, left.into(), right.into()), at)?;
        }
    }

    /// Takes the next operator, if it's of `level` or tighter.
    fn operator(&mut self, level: usize) -> Option<(Op, usize)> {
        const LEVELS: [&[(&str, Op)]; 6] = [
            &[("||", Op::Or)],
            &[("&&", Op::And)],
            &[("==", Op::Eq), ("!=", Op::Ne)],
            &[("<=", Op::Le), (">=", Op::Ge), ("<", Op::Lt), (">", Op::Gt)],
            &[("+", Op::Add), ("-", Op::Sub)],
            &[("*", Op::Mul), ("/", Op::Div), ("%", Op::Rem)],
        ];
        let mut all = LEVELS.iter().enumerate().skip(level).flat_map(|(i, ops)| ops.iter().map(move |o| (i, o)));
        all.find(|(_, (s, _))| self.eat(s)).map(|(i, (_, op))| (*op, i))
    }

    fn unary(&mut self) -> Result<Tree> {
        // A run of signs is counted, not nested.
        let at = self.at();
        let mut signs = Vec::new();
        loop {
            if self.eat("-") {
                signs.push('-');
            } else if self.eat("!") {
                signs.push('!');
            } else if !self.eat("+") {
                break;
            }
        }
        let mut out = self.primary()?;
        while let Some(s) = signs.pop() {
            out = self.tree(if s == '-' { Node::Neg(out.into()) } else { Node::Not(out.into()) }, at)?;
        }
        Ok(out)
    }

    fn list(&mut self, close: &str, open: usize, what: &str) -> Result<Vec<Tree>> {
        let mut out = Vec::new();
        if self.eat(close) {
            return Ok(out);
        }
        loop {
            out.push(self.choice()?);
            if !self.eat(",") {
                self.need(close, open, what)?;
                return Ok(out);
            }
        }
    }

    fn primary(&mut self) -> Result<Tree> {
        let Some((tok, at, end)) = self.toks.get(self.i).cloned() else {
            return Err(Fault::parse(self.end, "the expression ends where a value should be"));
        };
        self.i += 1;
        match tok {
            Tok::Num(n) => self.tree(Node::Num(n), at),
            Tok::Text(t) => self.tree(Node::Text(t), at),
            Tok::Sym("(") => {
                let inner = self.choice()?;
                self.need(")", at, "this (")?;
                Ok(inner)
            }
            Tok::Sym("[") => {
                let items = self.list("]", at, "this [")?;
                self.tree(Node::List(items), at)
            }
            Tok::Path(path) if self.eat("(") => {
                let name = path.join(".");
                let known = FUNCTIONS.iter().find(|f| f.0 == name);
                if known.is_none() && !self.extra.contains(&name.as_str()) {
                    let all: Vec<&str> = FUNCTIONS.iter().map(|f| f.0).chain(self.extra.iter().copied()).collect();
                    return Err(Fault::parse(at, format!("{name} isn't a function here; they are {}", all.join(", "))));
                }
                let args = self.list(")", end, &format!("{name}("))?;
                if let Some((_, few, many, takes)) = known {
                    if !(*few..=*many).contains(&args.len()) {
                        return Err(Fault::parse(at, format!("{name} is used as {takes}")));
                    }
                    if matches!(name.as_str(), "value_at" | "prev_key" | "next_key")
                        && !matches!(args.first().map(|a| &a.node), Some(Node::Ref(_)))
                    {
                        return Err(Fault::parse(at, format!("{name} reads a parameter: {takes}")));
                    }
                }
                self.tree(Node::Call(name, args), at)
            }
            Tok::Path(path) => {
                self.refs.push(Ref { path, start: at, len: end - at });
                self.tree(Node::Ref(self.refs.len() - 1), at)
            }
            Tok::Sym(s) => Err(Fault::parse(at, format!("{s} where a value should be"))),
        }
    }
}

// ---- Working out ----------------------------------------------------------

impl Expr {
    /// Works the expression out.
    ///
    /// # Errors
    /// When a name means nothing, or values don't go together.
    pub fn eval(&self, env: &mut dyn Env) -> Result<Val> {
        self.tree(&self.root, env)
    }

    fn tree(&self, t: &Tree, env: &mut dyn Env) -> Result<Val> {
        *env.depth() += 1;
        if *env.depth() > MAX_DEPTH {
            return Err(Fault::new(FaultKind::Cycle, "the links go too deep: shorten the chain of expressions"));
        }
        let out = self.node(t, env).map_err(|e| e.or_at(t.at));
        *env.depth() -= 1;
        out
    }

    // Each kind of step has its own function, so a deep expression takes
    // only the stack its own steps need.
    fn node(&self, t: &Tree, env: &mut dyn Env) -> Result<Val> {
        match &t.node {
            Node::Num(n) => Ok(Val::Num(*n)),
            Node::Text(s) => Ok(Val::Text(s.clone())),
            Node::Ref(i) => env.value(&self.refs[*i], None),
            Node::Neg(a) => self.negative(a, env),
            Node::Not(a) => Ok(Val::Num(f64::from(!self.truth(a, env, "!")?))),
            Node::If(c, a, b) => {
                let yes = self.truth(c, env, "?")?;
                self.tree(if yes { a } else { b }, env)
            }
            Node::Bin(op @ (Op::And | Op::Or), a, b) => self.both(*op, a, b, env),
            Node::Bin(op, a, b) => self.pair(*op, a, b, env),
            Node::List(items) => self.items(items, env),
            Node::Call(name, args) => self.call(name, args, env),
        }
    }

    fn truth(&self, t: &Tree, env: &mut dyn Env, what: &str) -> Result<bool> {
        let v = self.tree(t, env)?;
        v.truth().ok_or_else(|| wrong(format!("{what} takes a number, not {}", v.describe())))
    }

    fn negative(&self, t: &Tree, env: &mut dyn Env) -> Result<Val> {
        map(&self.tree(t, env)?, |x| -x)
    }

    fn both(&self, op: Op, a: &Tree, b: &Tree, env: &mut dyn Env) -> Result<Val> {
        let (name, settles) = if op == Op::And { ("&&", false) } else { ("||", true) };
        let out = if self.truth(a, env, name)? == settles { settles } else { self.truth(b, env, name)? };
        Ok(Val::Num(f64::from(out)))
    }

    fn pair(&self, op: Op, a: &Tree, b: &Tree, env: &mut dyn Env) -> Result<Val> {
        let a = self.tree(a, env)?;
        let b = self.tree(b, env)?;
        binary(op, &a, &b)
    }

    fn items(&self, items: &[Tree], env: &mut dyn Env) -> Result<Val> {
        let mut out = Vec::with_capacity(items.len());
        for i in items {
            out.push(self.tree(i, env)?.number().map_err(|e| e.or_at(i.at))?);
        }
        Ok(Val::List(out))
    }

    fn call(&self, name: &str, args: &[Tree], env: &mut dyn Env) -> Result<Val> {
        if let (true, Some(Node::Ref(i))) =
            (matches!(name, "value_at" | "prev_key" | "next_key"), args.first().map(|a| &a.node))
        {
            return self.read(name, &self.refs[*i], args.get(1), env);
        }
        let args = args.iter().map(|a| self.tree(a, env)).collect::<Result<Vec<_>>>()?;
        match builtin(name, &args) {
            Some(v) => v,
            None => env.call(name, &args),
        }
    }

    /// The functions that read a parameter otherwise than at this frame.
    fn read(&self, name: &str, r: &Ref, at: Option<&Tree>, env: &mut dyn Env) -> Result<Val> {
        if let Some(at) = at {
            return match self.tree(at, env)? {
                Val::Num(f) if f.is_finite() => env.value(r, Some(f)),
                v => Err(wrong(format!("value_at takes a frame, not {}", v.describe()))),
            };
        }
        let frame = env.frame();
        let keys = env.keys(r)?;
        // Before the first key and after the last, the nearest stands in.
        let found = if name == "prev_key" {
            keys.iter().rev().find(|k| **k <= frame).or(keys.first())
        } else {
            keys.iter().find(|k| **k > frame).or(keys.last())
        };
        found.map(|k| Val::Num(*k)).ok_or_else(|| wrong(format!("{} has no keys", r.path.join("."))))
    }
}

fn map(v: &Val, f: impl Fn(f64) -> f64) -> Result<Val> {
    match v {
        Val::Num(n) => Ok(Val::Num(f(*n))),
        Val::List(l) => Ok(Val::List(l.iter().map(|x| f(*x)).collect())),
        v => Err(wrong(format!("this takes numbers, not {}", v.describe()))),
    }
}

/// `f` of two values: a number goes with every item of a list, and two
/// lists of one length item by item.
fn zip(a: &Val, b: &Val, f: impl Fn(f64, f64) -> f64) -> Result<Val> {
    match (a, b) {
        (Val::Num(x), Val::Num(y)) => Ok(Val::Num(f(*x, *y))),
        (Val::List(l), Val::Num(y)) => Ok(Val::List(l.iter().map(|x| f(*x, *y)).collect())),
        (Val::Num(x), Val::List(l)) => Ok(Val::List(l.iter().map(|y| f(*x, *y)).collect())),
        (Val::List(l), Val::List(m)) if l.len() == m.len() => {
            Ok(Val::List(l.iter().zip(m).map(|(x, y)| f(*x, *y)).collect()))
        }
        (Val::Slot(s), _) | (_, Val::Slot(s)) => {
            Err(wrong(format!("{s} is a slot: give it to a function that measures, as in noise_level({s})")))
        }
        _ => Err(wrong(format!("{} and {} can't be combined", a.describe(), b.describe()))),
    }
}

fn binary(op: Op, a: &Val, b: &Val) -> Result<Val> {
    let same = |a: &Val, b: &Val| match (a, b) {
        (Val::Num(_), Val::Num(_)) | (Val::Text(_), Val::Text(_)) => Ok(a == b),
        (Val::List(l), Val::List(m)) if l.len() == m.len() => Ok(l == m),
        _ => Err(wrong(format!("{} and {} can't be compared", a.describe(), b.describe()))),
    };
    let order = |f: fn(&f64, &f64) -> bool| match (a, b) {
        (Val::Num(x), Val::Num(y)) => Ok(Val::Num(f64::from(f(x, y)))),
        _ => Err(wrong(format!("only two numbers can be put in order, not {} and {}", a.describe(), b.describe()))),
    };
    match op {
        Op::Add => zip(a, b, |x, y| x + y),
        Op::Sub => zip(a, b, |x, y| x - y),
        Op::Mul => zip(a, b, |x, y| x * y),
        Op::Div => zip(a, b, |x, y| x / y),
        // The remainder has the divisor's sign, so a loop works before 0.
        Op::Rem => zip(a, b, |x, y| x - y * (x / y).floor()),
        Op::Lt => order(f64::lt),
        Op::Le => order(f64::le),
        Op::Gt => order(f64::gt),
        Op::Ge => order(f64::ge),
        Op::Eq => same(a, b).map(|s| Val::Num(f64::from(s))),
        Op::Ne => same(a, b).map(|s| Val::Num(f64::from(!s))),
        // Worked out before their right side is.
        Op::And | Op::Or => Err(wrong("&& and || take numbers")),
    }
}

/// A built-in function of plain values; `None` when there is none called
/// `name`. The parser has counted the arguments.
fn builtin(name: &str, a: &[Val]) -> Option<Result<Val>> {
    let one = |f: fn(f64) -> f64| map(&a[0], f);
    Some(match name {
        "abs" => one(f64::abs),
        "ceil" => one(f64::ceil),
        "cos" => one(f64::cos),
        "degrees" => one(f64::to_degrees),
        "exp" => one(f64::exp),
        "floor" => one(f64::floor),
        "fract" => one(|x| x - x.floor()),
        "log" => one(f64::ln),
        "radians" => one(f64::to_radians),
        "round" => one(f64::round),
        "sign" => one(|x| if x == 0.0 { 0.0 } else { x.signum() }),
        "sin" => one(f64::sin),
        "sqrt" => one(f64::sqrt),
        "tan" => one(f64::tan),
        "trunc" => one(f64::trunc),
        "random" => one(|x| hash(x, 0.0)),
        "noise" => zip(&a[0], a.get(1).unwrap_or(&Val::Num(0.0)), noise),
        "pow" => zip(&a[0], &a[1], f64::powf),
        "max" => a[1..].iter().try_fold(a[0].clone(), |x, y| zip(&x, y, f64::max)),
        "min" => a[1..].iter().try_fold(a[0].clone(), |x, y| zip(&x, y, f64::min)),
        "clamp" => zip(&a[0], &a[1], f64::max).and_then(|v| zip(&v, &a[2], f64::min)),
        "mean" => match &a[0] {
            Val::List(l) if !l.is_empty() => Ok(Val::Num(l.iter().sum::<f64>() / l.len() as f64)),
            v => map(v, |x| x),
        },
        "lerp" => lerp(&a[0], &a[1], &a[2]),
        "remap" => along(&a[0], &a[1], &a[2]).and_then(|t| lerp(&a[3], &a[4], &t)),
        "smoothstep" => along(&a[2], &a[0], &a[1]).and_then(|t| {
            map(&t, |t| {
                let t = t.clamp(0.0, 1.0);
                t * t * (3.0 - 2.0 * t)
            })
        }),
        _ => return None,
    })
}

fn lerp(a: &Val, b: &Val, t: &Val) -> Result<Val> {
    let span = zip(b, a, |b, a| b - a)?;
    zip(a, &zip(&span, t, |s, t| s * t)?, |a, d| a + d)
}

/// How far `x` is from `low` to `high`, 0 to 1 between them.
fn along(x: &Val, low: &Val, high: &Val) -> Result<Val> {
    zip(&zip(x, low, |x, l| x - l)?, &zip(high, low, |h, l| h - l)?, |d, s| d / s)
}

/// A number from 0 up to 1 that looks random, the same for the same input
/// on every machine (splitmix64's mixing).
fn hash(x: f64, seed: f64) -> f64 {
    // -0 is 0.
    let mut z = (x + 0.0).to_bits() ^ (seed + 0.0).to_bits().rotate_left(32).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
}

/// Smooth noise from -1 to 1 along `x`: 0 at whole numbers, a random slope
/// through each.
fn noise(x: f64, seed: f64) -> f64 {
    let i = x.floor();
    let t = x - i;
    let slope = |i: f64| hash(i, seed) * 2.0 - 1.0;
    let fade = t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let (a, b) = (slope(i) * t, slope(i + 1.0) * (t - 1.0));
    2.0 * (a + (b - a) * fade)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `a` is 2, `c` a list, and anything else isn't there.
    struct Names(usize);

    impl Env for Names {
        fn value(&mut self, r: &Ref, frame: Option<f64>) -> Result<Val> {
            match r.path.join(".").as_str() {
                "frame" => Ok(Val::Num(1010.0)),
                "a" => Ok(Val::Num(frame.unwrap_or(2.0))),
                "c" => Ok(Val::List(vec![1.0, 2.0, 3.0])),
                "op" => Ok(Val::Text("over".into())),
                n => Err(Fault::new(FaultKind::Node, format!("no {n}"))),
            }
        }
        fn keys(&mut self, _: &Ref) -> Result<Vec<f64>> {
            Ok(vec![1001.0, 1010.0, 1020.0])
        }
        fn frame(&self) -> f64 {
            1010.0
        }
        fn call(&mut self, name: &str, _: &[Val]) -> Result<Val> {
            Err(wrong(format!("no function {name}")))
        }
        fn depth(&mut self) -> &mut usize {
            &mut self.0
        }
    }

    fn run(src: &str) -> Result<Val> {
        parse(src)?.eval(&mut Names(0))
    }

    fn num(src: &str) -> f64 {
        match run(src) {
            Ok(Val::Num(n)) => n,
            other => panic!("{src} gave {other:?}"),
        }
    }

    #[test]
    fn operators_bind_as_in_other_languages() {
        for (src, want) in [
            ("1 + 2 * 3", 7.0),
            ("(1 + 2) * 3", 9.0),
            ("10 - 4 - 3", 3.0),
            ("-2 * -3", 6.0),
            ("--2", 2.0),
            ("1.5e2 + .5", 150.5),
            ("7 % 3", 1.0),
            ("-1 % 24", 23.0),
            ("1 < 2 == 1", 1.0),
            ("0 || 2 && 0", 0.0),
            ("!0 && 3 >= 3", 1.0),
            ("frame > 1000 ? 5 : 6", 5.0),
            ("0 ? 1 : 0 ? 2 : 3", 3.0),
            ("op == \"over\" ? 1 : 2", 1.0),
            ("a*2", 4.0),
        ] {
            assert_eq!(num(src), want, "{src}");
        }
    }

    #[test]
    fn functions() {
        for (src, want) in [
            ("clamp(5, 0, 2)", 2.0),
            ("max(1, 3, 2) - min(4, 2)", 1.0),
            ("mean(c * 2)", 4.0),
            ("lerp(10, 20, 0.25)", 12.5),
            ("remap(5, 0, 10, 100, 200)", 150.0),
            ("smoothstep(0, 1, 0.5) + smoothstep(0, 1, 9)", 1.5),
            ("round(degrees(radians(90)))", 90.0),
            ("pow(2, 10)", 1024.0),
            ("value_at(a, frame - 5)", 1005.0),
            ("prev_key(a) + next_key(a)", 2030.0),
            ("noise(3) + noise(8, 2)", 0.0),
        ] {
            assert_eq!(num(src), want, "{src}");
        }
        assert_eq!(run("[a, 1] + [1, 1]"), Ok(Val::List(vec![3.0, 2.0])));
        assert_eq!(run("c / 2"), Ok(Val::List(vec![0.5, 1.0, 1.5])));
    }

    #[test]
    fn noise_and_random_stay_in_range_and_repeat() {
        for i in 0..2000 {
            let x = f64::from(i) * 0.137 - 90.0;
            assert!((-1.0..=1.0).contains(&noise(x, 3.0)));
            assert!((0.0..1.0).contains(&hash(x, 0.0)));
            assert!((noise(x, 0.0) - noise(x + 1e-6, 0.0)).abs() < 1e-4, "no jumps");
        }
        assert_ne!(hash(1.0, 0.0), hash(1.0, 1.0));
        assert_eq!(hash(0.0, 0.0), hash(-0.0, 0.0));
    }

    #[test]
    fn mistakes_say_which_character() {
        for (src, at, says) in [
            ("", 1, "no expression"),
            ("1 +", 4, "ends where a value"),
            ("1 2", 3, "left over"),
            ("(1 + 2", 1, "this ( has no )"),
            ("2 $ 3", 3, "isn't part"),
            ("a = 2", 3, "use =="),
            ("1.2.3", 1, "isn't a number"),
            ("sinn(2)", 1, "isn't a function"),
            ("1 + clamp(2)", 5, "clamp(x, low, high)"),
            ("a ? 1", 3, "this ? has no :"),
            ("é", 1, "isn't part"),
            ("\"é\" == \"over", 8, "closing"),
            ("value_at(2, 3)", 1, "reads a parameter"),
        ] {
            let e = parse(src).unwrap_err();
            assert_eq!(e.at, Some(at), "{src}: {e}");
            assert_eq!(e.kind, FaultKind::Parse);
            assert!(e.message.contains(says), "{src}: {e}");
        }
        for (src, at, says) in [
            ("1 + c.q", 5, "no c.q"),
            ("c + [1, 2]", 3, "can't be combined"),
            ("op * 2", 4, "can't be combined"),
            ("c > 1", 3, "put in order"),
            ("[1, c]", 5, "a list holds numbers"),
        ] {
            let e = run(src).unwrap_err();
            assert_eq!(e.at, Some(at), "{src}: {e}");
            assert!(e.message.contains(says), "{src}: {e}");
        }
    }

    #[test]
    fn a_hostile_expression_is_refused_and_not_run_out_of_stack() {
        let small = std::thread::Builder::new().stack_size(512 * 1024);
        let run = || {
            assert!(parse(&"(".repeat(3000)).is_err());
            assert!(parse(&"a?".repeat(1900)).is_err());
            assert!(parse(&format!("{}1", "-".repeat(3000))).is_err());
            assert!(parse(&format!("1{}", "+1".repeat(1500))).is_err());
            assert!(parse(&"1".repeat(5000)).is_err());
            let deep = format!("{}1{}", "abs(".repeat(40), ")".repeat(40));
            assert_eq!(parse(&deep).unwrap().eval(&mut Names(0)), Ok(Val::Num(1.0)));
            let long = format!("1{}", "+1".repeat(120));
            assert_eq!(parse(&long).unwrap().eval(&mut Names(0)), Ok(Val::Num(121.0)));
        };
        small.spawn(run).unwrap().join().unwrap();
    }

    #[test]
    fn references_know_where_they_stand() {
        let e = parse("\"é\" == op ? Grade1.gain.r : parent.Blur1.size").unwrap();
        let at: Vec<(String, usize, usize)> = e.refs.iter().map(|r| (r.path.join("."), r.start, r.len)).collect();
        assert_eq!(
            at,
            vec![("op".into(), 7, 2), ("Grade1.gain.r".into(), 12, 13), ("parent.Blur1.size".into(), 28, 17)]
        );
    }
}
