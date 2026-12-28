use std::collections::HashSet;

use thiserror::Error;

use crate::data_store::{UiDataStore, UiRow, UiValue};

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum ExprError {
    #[error("expressao invalida: {0}")]
    Parse(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum CompiledExpr {
    Literal(UiValue),
    Path(String),
    Not(Box<CompiledExpr>),
    Neg(Box<CompiledExpr>),
    Binary {
        op: BinaryOp,
        left: Box<CompiledExpr>,
        right: Box<CompiledExpr>,
    },
    Ternary {
        condition: Box<CompiledExpr>,
        then_branch: Box<CompiledExpr>,
        else_branch: Box<CompiledExpr>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
}

#[derive(Clone, Debug, PartialEq)]
pub enum TemplateSegment {
    Literal(String),
    Expr {
        expr: CompiledExpr,
        precision: Option<usize>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct CompiledTemplate {
    segments: Vec<TemplateSegment>,
}

impl CompiledExpr {
    pub fn parse(source: &str) -> Result<Self, ExprError> {
        let tokens = tokenize(source)?;
        let mut parser = Parser { tokens, cursor: 0 };
        let expr = parser.parse_ternary()?;
        if parser.cursor < parser.tokens.len() {
            return Err(ExprError::Parse(format!(
                "token inesperado: {:?}",
                parser.tokens[parser.cursor]
            )));
        }
        Ok(expr)
    }

    pub fn eval(&self, store: &UiDataStore, item_scope: Option<(&str, &UiRow)>) -> UiValue {
        match self {
            Self::Literal(value) => value.clone(),
            Self::Path(path) => store.resolve(path, item_scope).cloned().unwrap_or(UiValue::Null),
            Self::Not(inner) => UiValue::Bool(!inner.eval(store, item_scope).as_bool()),
            Self::Neg(inner) => UiValue::Float(-inner.eval(store, item_scope).as_f64()),
            Self::Binary { op, left, right } => match op {
                BinaryOp::And => {
                    if !left.eval(store, item_scope).as_bool() {
                        UiValue::Bool(false)
                    } else {
                        UiValue::Bool(right.eval(store, item_scope).as_bool())
                    }
                }
                BinaryOp::Or => {
                    if left.eval(store, item_scope).as_bool() {
                        UiValue::Bool(true)
                    } else {
                        UiValue::Bool(right.eval(store, item_scope).as_bool())
                    }
                }
                BinaryOp::Add => UiValue::Float(
                    left.eval(store, item_scope).as_f64() + right.eval(store, item_scope).as_f64(),
                ),
                BinaryOp::Sub => UiValue::Float(
                    left.eval(store, item_scope).as_f64() - right.eval(store, item_scope).as_f64(),
                ),
                BinaryOp::Mul => UiValue::Float(
                    left.eval(store, item_scope).as_f64() * right.eval(store, item_scope).as_f64(),
                ),
                BinaryOp::Div => {
                    let divisor = right.eval(store, item_scope).as_f64();
                    if divisor == 0.0 {
                        UiValue::Float(0.0)
                    } else {
                        UiValue::Float(left.eval(store, item_scope).as_f64() / divisor)
                    }
                }
                BinaryOp::Eq => UiValue::Bool(
                    left.eval(store, item_scope)
                        .equals(&right.eval(store, item_scope)),
                ),
                BinaryOp::Ne => UiValue::Bool(
                    !left
                        .eval(store, item_scope)
                        .equals(&right.eval(store, item_scope)),
                ),
                BinaryOp::Lt => UiValue::Bool(
                    left.eval(store, item_scope).as_f64() < right.eval(store, item_scope).as_f64(),
                ),
                BinaryOp::Le => UiValue::Bool(
                    left.eval(store, item_scope).as_f64() <= right.eval(store, item_scope).as_f64(),
                ),
                BinaryOp::Gt => UiValue::Bool(
                    left.eval(store, item_scope).as_f64() > right.eval(store, item_scope).as_f64(),
                ),
                BinaryOp::Ge => UiValue::Bool(
                    left.eval(store, item_scope).as_f64() >= right.eval(store, item_scope).as_f64(),
                ),
            },
            Self::Ternary {
                condition,
                then_branch,
                else_branch,
            } => {
                if condition.eval(store, item_scope).as_bool() {
                    then_branch.eval(store, item_scope)
                } else {
                    else_branch.eval(store, item_scope)
                }
            }
        }
    }

    pub fn collect_paths(&self, out: &mut HashSet<String>) {
        match self {
            Self::Literal(_) => {}
            Self::Path(path) => {
                if !path.starts_with('$') {
                    out.insert(path.clone());
                }
            }
            Self::Not(inner) | Self::Neg(inner) => inner.collect_paths(out),
            Self::Binary { left, right, .. } => {
                left.collect_paths(out);
                right.collect_paths(out);
            }
            Self::Ternary {
                condition,
                then_branch,
                else_branch,
            } => {
                condition.collect_paths(out);
                then_branch.collect_paths(out);
                else_branch.collect_paths(out);
            }
        }
    }
}

impl CompiledTemplate {
    pub fn parse(source: &str) -> Result<Self, ExprError> {
        let mut segments = Vec::new();
        let mut cursor = 0usize;
        let bytes = source.as_bytes();
        let mut literal_start = 0usize;

        while cursor < bytes.len() {
            if bytes[cursor] == b'{' {
                if cursor > literal_start {
                    segments.push(TemplateSegment::Literal(
                        source[literal_start..cursor].to_owned(),
                    ));
                }
                let expr_start = cursor + 1;
                let Some(rel_end) = source[expr_start..].find('}') else {
                    return Err(ExprError::Parse("chave '{' sem fechamento".to_owned()));
                };
                let inside = source[expr_start..expr_start + rel_end].trim();
                let (expr_str, precision) = split_precision(inside)?;
                let expr = CompiledExpr::parse(expr_str)?;
                segments.push(TemplateSegment::Expr { expr, precision });
                cursor = expr_start + rel_end + 1;
                literal_start = cursor;
            } else {
                cursor += 1;
            }
        }

        if literal_start < source.len() {
            segments.push(TemplateSegment::Literal(source[literal_start..].to_owned()));
        }

        Ok(Self { segments })
    }

    pub fn render(&self, store: &UiDataStore, item_scope: Option<(&str, &UiRow)>) -> String {
        let mut output = String::new();
        for segment in &self.segments {
            match segment {
                TemplateSegment::Literal(text) => output.push_str(text),
                TemplateSegment::Expr { expr, precision } => {
                    let value = expr.eval(store, item_scope);
                    output.push_str(&value.as_display_string(*precision));
                }
            }
        }
        output
    }

    pub fn collect_paths(&self, out: &mut HashSet<String>) {
        for segment in &self.segments {
            if let TemplateSegment::Expr { expr, .. } = segment {
                expr.collect_paths(out);
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Number(f64, bool),
    Str(String),
    Ident(String),
    Bang,
    Plus,
    Minus,
    Star,
    Slash,
    EqEq,
    BangEq,
    Lt,
    Le,
    Gt,
    Ge,
    AndAnd,
    OrOr,
    Question,
    Colon,
    LParen,
    RParen,
}

struct Parser {
    tokens: Vec<Token>,
    cursor: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.cursor)
    }

    fn next(&mut self) -> Option<Token> {
        let token = self.tokens.get(self.cursor).cloned();
        if token.is_some() {
            self.cursor += 1;
        }
        token
    }

    fn parse_ternary(&mut self) -> Result<CompiledExpr, ExprError> {
        let condition = self.parse_or()?;
        if matches!(self.peek(), Some(Token::Question)) {
            self.next();
            let then_branch = self.parse_ternary()?;
            if !matches!(self.next(), Some(Token::Colon)) {
                return Err(ExprError::Parse("esperado ':' no ternario".to_owned()));
            }
            let else_branch = self.parse_ternary()?;
            return Ok(CompiledExpr::Ternary {
                condition: Box::new(condition),
                then_branch: Box::new(then_branch),
                else_branch: Box::new(else_branch),
            });
        }
        Ok(condition)
    }

    fn parse_or(&mut self) -> Result<CompiledExpr, ExprError> {
        let mut left = self.parse_and()?;
        while matches!(self.peek(), Some(Token::OrOr)) {
            self.next();
            let right = self.parse_and()?;
            left = CompiledExpr::Binary {
                op: BinaryOp::Or,
                left: Box::new(left),
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    fn parse_and(&mut self) -> Result<CompiledExpr, ExprError> {
        let mut left = self.parse_equality()?;
        while matches!(self.peek(), Some(Token::AndAnd)) {
            self.next();
            let right = self.parse_equality()?;
            left = CompiledExpr::Binary {
                op: BinaryOp::And,
                left: Box::new(left),
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    fn parse_equality(&mut self) -> Result<CompiledExpr, ExprError> {
        let mut left = self.parse_comparison()?;
        loop {
            let op = match self.peek() {
                Some(Token::EqEq) => BinaryOp::Eq,
                Some(Token::BangEq) => BinaryOp::Ne,
                _ => break,
            };
            self.next();
            let right = self.parse_comparison()?;
            left = CompiledExpr::Binary {
                op,
                left: Box::new(left),
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    fn parse_comparison(&mut self) -> Result<CompiledExpr, ExprError> {
        let mut left = self.parse_term()?;
        loop {
            let op = match self.peek() {
                Some(Token::Lt) => BinaryOp::Lt,
                Some(Token::Le) => BinaryOp::Le,
                Some(Token::Gt) => BinaryOp::Gt,
                Some(Token::Ge) => BinaryOp::Ge,
                _ => break,
            };
            self.next();
            let right = self.parse_term()?;
            left = CompiledExpr::Binary {
                op,
                left: Box::new(left),
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    fn parse_term(&mut self) -> Result<CompiledExpr, ExprError> {
        let mut left = self.parse_factor()?;
        loop {
            let op = match self.peek() {
                Some(Token::Plus) => BinaryOp::Add,
                Some(Token::Minus) => BinaryOp::Sub,
                _ => break,
            };
            self.next();
            let right = self.parse_factor()?;
            left = CompiledExpr::Binary {
                op,
                left: Box::new(left),
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    fn parse_factor(&mut self) -> Result<CompiledExpr, ExprError> {
        let mut left = self.parse_unary()?;
        loop {
            let op = match self.peek() {
                Some(Token::Star) => BinaryOp::Mul,
                Some(Token::Slash) => BinaryOp::Div,
                _ => break,
            };
            self.next();
            let right = self.parse_unary()?;
            left = CompiledExpr::Binary {
                op,
                left: Box::new(left),
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    fn parse_unary(&mut self) -> Result<CompiledExpr, ExprError> {
        match self.peek() {
            Some(Token::Bang) => {
                self.next();
                Ok(CompiledExpr::Not(Box::new(self.parse_unary()?)))
            }
            Some(Token::Minus) => {
                self.next();
                Ok(CompiledExpr::Neg(Box::new(self.parse_unary()?)))
            }
            _ => self.parse_primary(),
        }
    }

    fn parse_primary(&mut self) -> Result<CompiledExpr, ExprError> {
        match self.next() {
            Some(Token::Number(value, is_int)) => {
                if is_int {
                    Ok(CompiledExpr::Literal(UiValue::Int(value as i64)))
                } else {
                    Ok(CompiledExpr::Literal(UiValue::Float(value)))
                }
            }
            Some(Token::Str(text)) => Ok(CompiledExpr::Literal(UiValue::Text(text))),
            Some(Token::Ident(ident)) => match ident.as_str() {
                "true" => Ok(CompiledExpr::Literal(UiValue::Bool(true))),
                "false" => Ok(CompiledExpr::Literal(UiValue::Bool(false))),
                "null" => Ok(CompiledExpr::Literal(UiValue::Null)),
                _ => Ok(CompiledExpr::Path(ident)),
            },
            Some(Token::LParen) => {
                let expr = self.parse_ternary()?;
                if !matches!(self.next(), Some(Token::RParen)) {
                    return Err(ExprError::Parse("parentese '(' sem fechamento".to_owned()));
                }
                Ok(expr)
            }
            other => Err(ExprError::Parse(format!("esperado valor, encontrado {other:?}"))),
        }
    }
}

fn split_precision(inside: &str) -> Result<(&str, Option<usize>), ExprError> {
    if let Some(pos) = inside.rfind(":.") {
        let digits_str = inside[pos + 2..].trim();
        if let Ok(digits) = digits_str.parse::<usize>() {
            return Ok((inside[..pos].trim(), Some(digits)));
        }
    }
    Ok((inside, None))
}

fn tokenize(source: &str) -> Result<Vec<Token>, ExprError> {
    let mut tokens = Vec::new();
    let chars: Vec<char> = source.chars().collect();
    let mut index = 0usize;

    while index < chars.len() {
        let ch = chars[index];
        if ch.is_whitespace() {
            index += 1;
            continue;
        }
        match ch {
            '!' => {
                if chars.get(index + 1) == Some(&'=') {
                    tokens.push(Token::BangEq);
                    index += 2;
                } else {
                    tokens.push(Token::Bang);
                    index += 1;
                }
            }
            '=' if chars.get(index + 1) == Some(&'=') => {
                tokens.push(Token::EqEq);
                index += 2;
            }
            '<' => {
                if chars.get(index + 1) == Some(&'=') {
                    tokens.push(Token::Le);
                    index += 2;
                } else {
                    tokens.push(Token::Lt);
                    index += 1;
                }
            }
            '>' => {
                if chars.get(index + 1) == Some(&'=') {
                    tokens.push(Token::Ge);
                    index += 2;
                } else {
                    tokens.push(Token::Gt);
                    index += 1;
                }
            }
            '&' if chars.get(index + 1) == Some(&'&') => {
                tokens.push(Token::AndAnd);
                index += 2;
            }
            '|' if chars.get(index + 1) == Some(&'|') => {
                tokens.push(Token::OrOr);
                index += 2;
            }
            '+' => {
                tokens.push(Token::Plus);
                index += 1;
            }
            '-' => {
                tokens.push(Token::Minus);
                index += 1;
            }
            '*' => {
                tokens.push(Token::Star);
                index += 1;
            }
            '/' => {
                tokens.push(Token::Slash);
                index += 1;
            }
            '?' => {
                tokens.push(Token::Question);
                index += 1;
            }
            ':' => {
                tokens.push(Token::Colon);
                index += 1;
            }
            '(' => {
                tokens.push(Token::LParen);
                index += 1;
            }
            ')' => {
                tokens.push(Token::RParen);
                index += 1;
            }
            '\'' => {
                index += 1;
                let mut text = String::new();
                while index < chars.len() && chars[index] != '\'' {
                    text.push(chars[index]);
                    index += 1;
                }
                if chars.get(index) != Some(&'\'') {
                    return Err(ExprError::Parse("string sem fechamento".to_owned()));
                }
                index += 1;
                tokens.push(Token::Str(text));
            }
            c if c.is_ascii_digit() => {
                let start = index;
                let mut is_float = false;
                while index < chars.len() && (chars[index].is_ascii_digit() || chars[index] == '.') {
                    if chars[index] == '.' {
                        is_float = true;
                    }
                    index += 1;
                }
                let raw: String = chars[start..index].iter().collect();
                let value = raw
                    .parse::<f64>()
                    .map_err(|_| ExprError::Parse(format!("numero invalido: {raw}")))?;
                tokens.push(Token::Number(value, !is_float));
            }
            c if c.is_ascii_alphabetic() || c == '_' || c == '$' => {
                let start = index;
                index += 1;
                while index < chars.len() {
                    let next_char = chars[index];
                    if next_char.is_ascii_alphanumeric()
                        || next_char == '_'
                        || next_char == '.'
                        || next_char == ':'
                    {
                        index += 1;
                    } else {
                        break;
                    }
                }
                let ident: String = chars[start..index].iter().collect();
                tokens.push(Token::Ident(ident));
            }
            _ => return Err(ExprError::Parse(format!("caractere invalido: '{ch}'"))),
        }
    }

    Ok(tokens)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expr_evaluates_precedence_short_circuit_and_div_zero() {
        let mut store = UiDataStore::new();
        store.set("player.health", UiValue::Float(20.0));
        store.set("player.max_health", UiValue::Float(100.0));
        store.set("player.peaceful", UiValue::Bool(false));

        let expr = CompiledExpr::parse("!player.peaceful && player.health / player.max_health < 0.5")
            .unwrap();
        assert!(expr.eval(&store, None).as_bool());

        let div_zero = CompiledExpr::parse("10 / 0").unwrap();
        assert_eq!(div_zero.eval(&store, None).as_f64(), 0.0);

        let ternary = CompiledExpr::parse("player.health < 30 ? 'baixo' : 'ok'").unwrap();
        assert_eq!(
            ternary.eval(&store, None),
            UiValue::Text("baixo".to_owned())
        );

        let mut paths = HashSet::new();
        expr.collect_paths(&mut paths);
        assert!(paths.contains("player.peaceful"));
        assert!(paths.contains("player.health"));
        assert!(paths.contains("player.max_health"));
    }

    #[test]
    fn template_formats_precision_and_ecs_paths() {
        let mut store = UiDataStore::new();
        store.set("perf.fps", UiValue::Float(59.94));
        store.set("ecs.player.core:torch.fuel", UiValue::Int(42));
        let template = CompiledTemplate::parse("FPS: {perf.fps:.1} | Fuel: {ecs.player.core:torch.fuel}").unwrap();
        assert_eq!(template.render(&store, None), "FPS: 59.9 | Fuel: 42");
    }
}
