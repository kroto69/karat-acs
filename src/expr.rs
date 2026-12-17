//! Bahasa ekspresi kecil dan aman untuk virtual parameter.
//!
//! Ini BUKAN engine script: tidak ada `eval`, tidak ada akses file/jaringan,
//! tidak ada loop atau assignment. Ekspresi hanya membaca nilai parameter
//! yang sudah tersimpan (sudah kena transform registry) dan menghitungnya.
//! Contoh: `rx_power - tx_power`,
//! `rx_power < -27 ? "kritis" : "baik"`,
//! `concat(wifi_ssid, " @ ", wan_ip)`.
//!
//! Aturan nilai: pembagian/modulo nol dan tipe yang tidak cocok menghasilkan
//! `null`, bukan panic. Variabel yang tidak dikenal juga `null` sehingga
//! `coalesce(wan_ip, "offline")` bekerja untuk device yang belum lengkap.
//!
//! Batas keamanan: panjang maks [`MAX_LEN`] karakter, kedalaman parse maks
//! [`MAX_DEPTH`], jumlah node maks [`MAX_NODES`]. Ekspresi divalidasi saat
//! disimpan; yang invalid ditolak dengan pesan berisi posisi karakter.

use serde_json::{json, Value};
use std::collections::HashMap;

pub const MAX_LEN: usize = 500;
pub const MAX_DEPTH: usize = 32;
pub const MAX_NODES: usize = 200;
/// Batas rantai rujukan virtual parameter ke virtual parameter lain.
pub const MAX_VP_DEPTH: usize = 8;

const FUNCTIONS: &[&str] = &[
    "concat",
    "upper",
    "lower",
    "trim",
    "len",
    "round",
    "abs",
    "min",
    "max",
    "coalesce",
    "contains",
    "starts_with",
    "ends_with",
];

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Num(f64),
    Str(String),
    Ident(String),
    Op(&'static str),
    LParen,
    RParen,
    Comma,
    Question,
    Colon,
}

#[derive(Debug, Clone)]
struct Token {
    tok: Tok,
    pos: usize, // posisi karakter (0-based) untuk pesan error
}

#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Num(f64),
    Str(String),
    Bool(bool),
    Null,
    Var(String),
    Unary(&'static str, Box<Expr>),
    Binary(&'static str, Box<Expr>, Box<Expr>),
    Ternary(Box<Expr>, Box<Expr>, Box<Expr>),
    Call(String, Vec<Expr>),
}

fn lex(src: &str) -> Result<Vec<Token>, String> {
    let chars: Vec<char> = src.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let pos = i;
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        match c {
            '(' => {
                out.push(Token {
                    tok: Tok::LParen,
                    pos,
                });
                i += 1;
            }
            ')' => {
                out.push(Token {
                    tok: Tok::RParen,
                    pos,
                });
                i += 1;
            }
            ',' => {
                out.push(Token {
                    tok: Tok::Comma,
                    pos,
                });
                i += 1;
            }
            '?' => {
                out.push(Token {
                    tok: Tok::Question,
                    pos,
                });
                i += 1;
            }
            ':' => {
                out.push(Token {
                    tok: Tok::Colon,
                    pos,
                });
                i += 1;
            }
            '"' | '\'' => {
                let quote = c;
                i += 1;
                let mut s = String::new();
                let mut closed = false;
                while i < chars.len() {
                    match chars[i] {
                        '\\' if i + 1 < chars.len() => {
                            let n = chars[i + 1];
                            s.push(match n {
                                'n' => '\n',
                                't' => '\t',
                                other => other,
                            });
                            i += 2;
                        }
                        ch if ch == quote => {
                            closed = true;
                            i += 1;
                            break;
                        }
                        ch => {
                            s.push(ch);
                            i += 1;
                        }
                    }
                }
                if !closed {
                    return Err(format!("string tidak ditutup mulai karakter {}", pos + 1));
                }
                out.push(Token {
                    tok: Tok::Str(s),
                    pos,
                });
            }
            c if c.is_ascii_digit()
                || (c == '.' && chars.get(i + 1).is_some_and(|n| n.is_ascii_digit())) =>
            {
                let start = i;
                while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                    i += 1;
                }
                let text: String = chars[start..i].iter().collect();
                let v: f64 = text
                    .parse()
                    .map_err(|_| format!("angka tidak valid '{text}' di karakter {}", pos + 1))?;
                out.push(Token {
                    tok: Tok::Num(v),
                    pos,
                });
            }
            c if c.is_ascii_alphabetic() || c == '_' => {
                let start = i;
                while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                    i += 1;
                }
                let name: String = chars[start..i].iter().collect();
                out.push(Token {
                    tok: Tok::Ident(name),
                    pos,
                });
            }
            _ => {
                let two: String = chars[i..usize::min(i + 2, chars.len())].iter().collect();
                let op = match two.as_str() {
                    "==" => Some("=="),
                    "!=" => Some("!="),
                    "<=" => Some("<="),
                    ">=" => Some(">="),
                    "&&" => Some("&&"),
                    "||" => Some("||"),
                    _ => None,
                };
                if let Some(op) = op {
                    out.push(Token {
                        tok: Tok::Op(op),
                        pos,
                    });
                    i += 2;
                } else if "+-*/%<>!".contains(c) {
                    let op = match c {
                        '+' => "+",
                        '-' => "-",
                        '*' => "*",
                        '/' => "/",
                        '%' => "%",
                        '<' => "<",
                        '>' => ">",
                        _ => "!",
                    };
                    out.push(Token {
                        tok: Tok::Op(op),
                        pos,
                    });
                    i += 1;
                } else {
                    return Err(format!(
                        "karakter tidak dikenal '{c}' di posisi {}",
                        pos + 1
                    ));
                }
            }
        }
    }
    Ok(out)
}

struct Parser {
    toks: Vec<Token>,
    i: usize,
    nodes: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.i).map(|t| &t.tok)
    }
    fn pos(&self) -> usize {
        self.toks.get(self.i).map(|t| t.pos + 1).unwrap_or(0)
    }
    fn bump(&mut self) -> Option<Tok> {
        let t = self.toks.get(self.i).map(|t| t.tok.clone());
        if t.is_some() {
            self.i += 1;
        }
        t
    }
    fn node(&mut self) -> Result<(), String> {
        self.nodes += 1;
        if self.nodes > MAX_NODES {
            return Err(format!("ekspresi terlalu rumit (maks {MAX_NODES} node)"));
        }
        Ok(())
    }
    fn expect(&mut self, tok: &Tok, what: &str) -> Result<(), String> {
        if self.peek() == Some(tok) {
            self.i += 1;
            Ok(())
        } else {
            Err(format!("diharapkan {what} di karakter {}", self.pos()))
        }
    }

    fn parse_ternary(&mut self, depth: usize) -> Result<Expr, String> {
        if depth > MAX_DEPTH {
            return Err(format!("ekspresi terlalu dalam (maks {MAX_DEPTH} tingkat)"));
        }
        let cond = self.parse_or(depth + 1)?;
        if self.peek() == Some(&Tok::Question) {
            self.i += 1;
            self.node()?;
            let a = self.parse_ternary(depth + 1)?;
            self.expect(&Tok::Colon, "':' pasangan '?'")?;
            let b = self.parse_ternary(depth + 1)?;
            return Ok(Expr::Ternary(Box::new(cond), Box::new(a), Box::new(b)));
        }
        Ok(cond)
    }
    fn parse_or(&mut self, depth: usize) -> Result<Expr, String> {
        let mut lhs = self.parse_and(depth)?;
        while self.peek() == Some(&Tok::Op("||")) {
            self.i += 1;
            self.node()?;
            let rhs = self.parse_and(depth)?;
            lhs = Expr::Binary("||", Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }
    fn parse_and(&mut self, depth: usize) -> Result<Expr, String> {
        let mut lhs = self.parse_cmp(depth)?;
        while self.peek() == Some(&Tok::Op("&&")) {
            self.i += 1;
            self.node()?;
            let rhs = self.parse_cmp(depth)?;
            lhs = Expr::Binary("&&", Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }
    fn parse_cmp(&mut self, depth: usize) -> Result<Expr, String> {
        let lhs = self.parse_add(depth)?;
        if let Some(Tok::Op(op)) = self.peek().cloned() {
            if ["==", "!=", "<", "<=", ">", ">="].contains(&op) {
                self.i += 1;
                self.node()?;
                let rhs = self.parse_add(depth)?;
                return Ok(Expr::Binary(op, Box::new(lhs), Box::new(rhs)));
            }
        }
        Ok(lhs)
    }
    fn parse_add(&mut self, depth: usize) -> Result<Expr, String> {
        let mut lhs = self.parse_mul(depth)?;
        loop {
            let op = match self.peek() {
                Some(Tok::Op("+")) => "+",
                Some(Tok::Op("-")) => "-",
                _ => break,
            };
            self.i += 1;
            self.node()?;
            let rhs = self.parse_mul(depth)?;
            lhs = Expr::Binary(op, Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }
    fn parse_mul(&mut self, depth: usize) -> Result<Expr, String> {
        let mut lhs = self.parse_unary(depth)?;
        loop {
            let op = match self.peek() {
                Some(Tok::Op("*")) => "*",
                Some(Tok::Op("/")) => "/",
                Some(Tok::Op("%")) => "%",
                _ => break,
            };
            self.i += 1;
            self.node()?;
            let rhs = self.parse_unary(depth)?;
            lhs = Expr::Binary(op, Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }
    fn parse_unary(&mut self, depth: usize) -> Result<Expr, String> {
        if depth > MAX_DEPTH {
            return Err(format!("ekspresi terlalu dalam (maks {MAX_DEPTH} tingkat)"));
        }
        match self.peek() {
            Some(Tok::Op("-")) => {
                self.i += 1;
                self.node()?;
                Ok(Expr::Unary("-", Box::new(self.parse_unary(depth + 1)?)))
            }
            Some(Tok::Op("!")) => {
                self.i += 1;
                self.node()?;
                Ok(Expr::Unary("!", Box::new(self.parse_unary(depth + 1)?)))
            }
            _ => self.parse_primary(depth),
        }
    }
    fn parse_primary(&mut self, depth: usize) -> Result<Expr, String> {
        self.node()?;
        match self.bump() {
            Some(Tok::Num(v)) => Ok(Expr::Num(v)),
            Some(Tok::Str(s)) => Ok(Expr::Str(s)),
            Some(Tok::LParen) => {
                let e = self.parse_ternary(depth + 1)?;
                self.expect(&Tok::RParen, "')'")?;
                Ok(e)
            }
            Some(Tok::Ident(name)) => match name.as_str() {
                "true" => Ok(Expr::Bool(true)),
                "false" => Ok(Expr::Bool(false)),
                "null" => Ok(Expr::Null),
                _ if self.peek() == Some(&Tok::LParen) => {
                    if !FUNCTIONS.contains(&name.as_str()) {
                        return Err(format!(
                            "fungsi '{name}' tidak dikenal; yang tersedia: {}",
                            FUNCTIONS.join(", ")
                        ));
                    }
                    self.i += 1;
                    let mut args = Vec::new();
                    if self.peek() != Some(&Tok::RParen) {
                        loop {
                            args.push(self.parse_ternary(depth + 1)?);
                            if self.peek() == Some(&Tok::Comma) {
                                self.i += 1;
                            } else {
                                break;
                            }
                        }
                    }
                    self.expect(&Tok::RParen, "')' penutup fungsi")?;
                    check_arity(&name, args.len())?;
                    Ok(Expr::Call(name, args))
                }
                _ => Ok(Expr::Var(name)),
            },
            other => Err(format!(
                "diharapkan nilai/variabel di karakter {}, dapat {:?}",
                self.pos(),
                other
            )),
        }
    }
}

fn check_arity(name: &str, n: usize) -> Result<(), String> {
    let ok = match name {
        "upper" | "lower" | "trim" | "len" | "abs" => n == 1,
        "round" => (1..=2).contains(&n),
        "contains" | "starts_with" | "ends_with" => n == 2,
        _ => n >= 1, // concat, min, max, coalesce
    };
    if ok {
        Ok(())
    } else {
        Err(format!("jumlah argumen fungsi '{name}' salah ({n})"))
    }
}

/// Parse + validasi ekspresi. Dipakai saat simpan dan saat evaluasi.
pub fn parse(src: &str) -> Result<Expr, String> {
    let trimmed = src.trim();
    if trimmed.is_empty() {
        return Err("ekspresi kosong".into());
    }
    if trimmed.chars().count() > MAX_LEN {
        return Err(format!(
            "ekspresi terlalu panjang (maks {MAX_LEN} karakter)"
        ));
    }
    let toks = lex(trimmed)?;
    let mut p = Parser {
        toks,
        i: 0,
        nodes: 0,
    };
    let e = p.parse_ternary(0)?;
    if p.i != p.toks.len() {
        return Err(format!("sisa token tak terduga di karakter {}", p.pos()));
    }
    Ok(e)
}

/// Validasi saja (untuk API simpan dokumen).
pub fn validate(src: &str) -> Result<(), String> {
    parse(src).map(|_| ())
}

fn as_num(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        _ => None,
    }
}
fn as_str(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(fmt_num(n.as_f64()?)),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}
fn truthy(v: &Value) -> Option<bool> {
    match v {
        Value::Bool(b) => Some(*b),
        Value::Null => Some(false),
        Value::Number(n) => n.as_f64().map(|x| x != 0.0),
        Value::String(s) => Some(!s.is_empty()),
        _ => None,
    }
}
fn fmt_num(x: f64) -> String {
    if x == x.trunc() && x.abs() < 1e15 {
        format!("{}", x as i64)
    } else {
        let s = format!("{x:.4}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}
fn num_value(x: f64) -> Value {
    if x.is_finite() {
        json!(x)
    } else {
        Value::Null
    }
}

/// Evaluasi ekspresi terhadap lingkungan variabel (key parameter -> nilai).
/// Variabel tak dikenal = null. Tidak pernah panic.
pub fn eval(expr: &Expr, env: &HashMap<String, Value>) -> Value {
    match expr {
        Expr::Num(v) => num_value(*v),
        Expr::Str(s) => json!(s),
        Expr::Bool(b) => json!(b),
        Expr::Null => Value::Null,
        Expr::Var(name) => env.get(name).cloned().unwrap_or(Value::Null),
        Expr::Unary("-", e) => as_num(&eval(e, env))
            .map(|x| num_value(-x))
            .unwrap_or(Value::Null),
        Expr::Unary("!", e) => truthy(&eval(e, env))
            .map(|b| json!(!b))
            .unwrap_or(Value::Null),
        Expr::Unary(_, _) => Value::Null,
        Expr::Ternary(c, a, b) => match truthy(&eval(c, env)) {
            Some(true) => eval(a, env),
            Some(false) => eval(b, env),
            None => Value::Null,
        },
        Expr::Binary(op, l, r) => eval_binary(op, l, r, env),
        Expr::Call(name, args) => eval_call(name, args, env),
    }
}

fn eval_binary(op: &str, l: &Expr, r: &Expr, env: &HashMap<String, Value>) -> Value {
    // Logika short-circuit; null dianggap false.
    match op {
        "&&" => {
            return match truthy(&eval(l, env)) {
                Some(false) => json!(false),
                Some(true) => truthy(&eval(r, env))
                    .map(|b| json!(b))
                    .unwrap_or(Value::Null),
                None => Value::Null,
            }
        }
        "||" => {
            return match truthy(&eval(l, env)) {
                Some(true) => json!(true),
                Some(false) => truthy(&eval(r, env))
                    .map(|b| json!(b))
                    .unwrap_or(Value::Null),
                None => Value::Null,
            }
        }
        _ => {}
    }
    let lv = eval(l, env);
    let rv = eval(r, env);
    match op {
        "+" => {
            // Angka+angka = jumlah; salah satu string = gabung teks.
            if lv.is_string() || rv.is_string() {
                match (as_str(&lv), as_str(&rv)) {
                    (Some(a), Some(b)) => json!(format!("{a}{b}")),
                    _ => Value::Null,
                }
            } else {
                match (as_num(&lv), as_num(&rv)) {
                    (Some(a), Some(b)) => num_value(a + b),
                    _ => Value::Null,
                }
            }
        }
        "-" | "*" | "/" | "%" => match (as_num(&lv), as_num(&rv)) {
            (Some(a), Some(b)) => match op {
                "-" => num_value(a - b),
                "*" => num_value(a * b),
                "/" => {
                    if b == 0.0 {
                        Value::Null
                    } else {
                        num_value(a / b)
                    }
                }
                _ => {
                    if b == 0.0 {
                        Value::Null
                    } else {
                        num_value(a % b)
                    }
                }
            },
            _ => Value::Null,
        },
        "==" | "!=" => {
            let eq = match (as_num(&lv), as_num(&rv)) {
                (Some(a), Some(b)) if !lv.is_string() || !rv.is_string() => a == b,
                _ => lv == rv,
            };
            json!(if op == "==" { eq } else { !eq })
        }
        "<" | "<=" | ">" | ">=" => {
            let ord = match (as_num(&lv), as_num(&rv)) {
                (Some(a), Some(b)) => a.partial_cmp(&b),
                _ => match (lv.as_str(), rv.as_str()) {
                    (Some(a), Some(b)) => Some(a.cmp(b)),
                    _ => None,
                },
            };
            match ord {
                Some(o) => json!(match op {
                    "<" => o == std::cmp::Ordering::Less,
                    "<=" => o != std::cmp::Ordering::Greater,
                    ">" => o == std::cmp::Ordering::Greater,
                    _ => o != std::cmp::Ordering::Less,
                }),
                None => Value::Null,
            }
        }
        _ => Value::Null,
    }
}

fn eval_call(name: &str, args: &[Expr], env: &HashMap<String, Value>) -> Value {
    let vals: Vec<Value> = args.iter().map(|a| eval(a, env)).collect();
    match name {
        "coalesce" => vals
            .into_iter()
            .find(|v| !v.is_null() && v.as_str() != Some(""))
            .unwrap_or(Value::Null),
        "concat" => {
            let mut out = String::new();
            for v in &vals {
                if v.is_null() {
                    continue;
                }
                match as_str(v) {
                    Some(s) => out.push_str(&s),
                    None => return Value::Null,
                }
            }
            json!(out)
        }
        "upper" | "lower" | "trim" | "len" => match vals.first().and_then(as_str) {
            Some(s) => match name {
                "upper" => json!(s.to_uppercase()),
                "lower" => json!(s.to_lowercase()),
                "trim" => json!(s.trim()),
                _ => json!(s.chars().count()),
            },
            None => Value::Null,
        },
        "abs" => vals
            .first()
            .and_then(as_num)
            .map(|x| num_value(x.abs()))
            .unwrap_or(Value::Null),
        "round" => {
            let x = vals.first().and_then(as_num);
            let n = vals.get(1).and_then(as_num).unwrap_or(0.0);
            match x {
                Some(x) if (-6.0..=6.0).contains(&n) => {
                    let f = 10f64.powf(n.trunc());
                    num_value((x * f).round() / f)
                }
                _ => Value::Null,
            }
        }
        "min" | "max" => {
            let nums: Option<Vec<f64>> = vals.iter().map(as_num).collect();
            match nums {
                Some(ns) if !ns.is_empty() => num_value(if name == "min" {
                    ns.into_iter().fold(f64::INFINITY, f64::min)
                } else {
                    ns.into_iter().fold(f64::NEG_INFINITY, f64::max)
                }),
                _ => Value::Null,
            }
        }
        "contains" | "starts_with" | "ends_with" => {
            match (vals.first().and_then(as_str), vals.get(1).and_then(as_str)) {
                (Some(a), Some(b)) => json!(match name {
                    "contains" => a.contains(&b),
                    "starts_with" => a.starts_with(&b),
                    _ => a.ends_with(&b),
                }),
                _ => Value::Null,
            }
        }
        _ => Value::Null,
    }
}

/// Nama variabel yang dirujuk ekspresi (untuk deteksi siklus VP).
pub fn variables(expr: &Expr, out: &mut Vec<String>) {
    match expr {
        Expr::Var(n) => {
            if !out.contains(n) {
                out.push(n.clone());
            }
        }
        Expr::Unary(_, e) => variables(e, out),
        Expr::Binary(_, l, r) => {
            variables(l, out);
            variables(r, out);
        }
        Expr::Ternary(c, a, b) => {
            variables(c, out);
            variables(a, out);
            variables(b, out);
        }
        Expr::Call(_, args) => {
            for a in args {
                variables(a, out);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env() -> HashMap<String, Value> {
        HashMap::from([
            ("rx_power".into(), json!(-24.5)),
            ("tx_power".into(), json!(2.59)),
            ("wifi_ssid".into(), json!("WiFi-Simulator")),
            ("wan_ip".into(), json!("100.64.1.23")),
            ("uptime".into(), json!(3600)),
        ])
    }
    fn run(src: &str) -> Value {
        eval(&parse(src).unwrap(), &env())
    }

    #[test]
    fn contoh_wajib() {
        assert_eq!(run("rx_power - tx_power"), json!(-27.09));
        assert_eq!(run("round(abs(rx_power),1)"), json!(24.5));
        assert_eq!(
            run(r#"concat(wifi_ssid, " @ ", wan_ip)"#),
            json!("WiFi-Simulator @ 100.64.1.23")
        );
        assert_eq!(
            run(r#"rx_power < -27 ? "kritis" : rx_power < -25 ? "cukup" : "baik""#),
            json!("baik")
        );
        assert_eq!(run(r#"coalesce(wan_ip, "offline")"#), json!("100.64.1.23"));
        assert_eq!(run(r#"coalesce(tidak_ada, "offline")"#), json!("offline"));
    }
    #[test]
    fn prioritas_dan_kurung() {
        assert_eq!(run("1 + 2 * 3"), json!(7.0));
        assert_eq!(run("(1 + 2) * 3"), json!(9.0));
        assert_eq!(run("10 % 3"), json!(1.0));
        assert_eq!(run("-2 + 5"), json!(3.0));
        assert_eq!(run("true && !false"), json!(true));
        assert_eq!(run("uptime >= 3600 && rx_power > -27"), json!(true));
    }
    #[test]
    fn fungsi() {
        assert_eq!(run(r#"upper("abc")"#), json!("ABC"));
        assert_eq!(run(r#"len(trim("  ab "))"#), json!(2));
        assert_eq!(run("min(3,1,2)"), json!(1.0));
        assert_eq!(run("max(rx_power, -30)"), json!(-24.5));
        assert_eq!(run(r#"contains(wifi_ssid, "Sim")"#), json!(true));
        assert_eq!(run(r#"starts_with(wan_ip, "100.")"#), json!(true));
        assert_eq!(run(r#""a" + 1"#), json!("a1"));
    }
    #[test]
    fn aman_tidak_panic() {
        assert_eq!(run("1 / 0"), Value::Null);
        assert_eq!(run("1 % 0"), Value::Null);
        assert_eq!(run(r#""abc" - 1"#), Value::Null);
        assert_eq!(run("variabel_hantu + 1"), Value::Null);
        assert_eq!(run("null < 1"), Value::Null);
    }
    #[test]
    fn invalid_ditolak() {
        assert!(validate("rx_power -").is_err());
        assert!(validate("eval(1)").is_err());
        assert!(validate("round()").is_err());
        assert!(validate("").is_err());
        assert!(validate(&"1+".repeat(300)).is_err()); // > 500 char
        assert!(validate(&format!("{}1{}", "(".repeat(60), ")".repeat(60))).is_err()); // kedalaman
        assert!(validate(&vec!["1"; 150].join("+")).is_err()); // node
        let e = validate("rx_power $ 1").unwrap_err();
        assert!(e.contains("posisi"), "{e}");
    }
}
