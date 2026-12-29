use crate::{Error, MAX_SOURCE};

pub(crate) const MAX_ARGUMENTS: usize = 16;
const MAX_DEPTH: usize = 48;
const MAX_EXPRESSION_TOKENS: usize = 192;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unary {
    Negate,
    Not,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Binary {
    Add,
    Subtract,
    Multiply,
    Divide,
    Remainder,
    Equal,
    NotEqual,
    Less,
    LessEqual,
    Greater,
    GreaterEqual,
}

#[derive(Debug)]
pub struct Expression {
    pub line: usize,
    pub kind: ExpressionKind,
}

#[derive(Debug)]
pub enum ExpressionKind {
    Integer(i64),
    Local(String),
    Call(String, Vec<Expression>),
    Unary(Unary, Box<Expression>),
    Binary(Binary, Box<Expression>, Box<Expression>),
}

#[derive(Debug)]
pub struct Statement {
    pub line: usize,
    pub kind: StatementKind,
}

#[derive(Debug)]
pub enum StatementKind {
    Let(String, Expression),
    Set(String, Expression),
    Return(Expression),
    Expression(Expression),
    While(Expression, Vec<Statement>),
    If(Expression, Vec<Statement>, Vec<Statement>),
}

#[derive(Debug)]
pub struct Procedure {
    pub line: usize,
    pub name: String,
    pub parameters: Vec<String>,
    pub body: Vec<Statement>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum TokenKind {
    Integer(u64),
    Word(String),
    Symbol(&'static str),
    End,
}

#[derive(Clone, Debug)]
struct Token {
    line: usize,
    kind: TokenKind,
}

fn tokenize(source: &str) -> Result<Vec<Token>, Error> {
    if source.len() > MAX_SOURCE {
        return Err(Error::new(0, "source exceeds 64 KiB"));
    }
    let bytes = source.as_bytes();
    let mut i = 0;
    let mut line = 1;
    let mut tokens = Vec::new();
    while i < bytes.len() {
        let start = i;
        let byte = bytes[i];
        i += 1;
        let kind = match byte {
            b' ' | b'\r' | b'\t' => continue,
            b'\n' => {
                line += 1;
                continue;
            }
            b'/' if bytes.get(i) == Some(&b'/') => {
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
                continue;
            }
            b'0'..=b'9' => {
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    i += 1;
                }
                let number = source[start..i]
                    .parse()
                    .map_err(|_| Error::new(line, "integer literal exceeds i64"))?;
                TokenKind::Integer(number)
            }
            b'a'..=b'z' | b'A'..=b'Z' | b'_' => {
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                if i - start > 64 {
                    return Err(Error::new(line, "identifier exceeds 64 characters"));
                }
                TokenKind::Word(source[start..i].to_owned())
            }
            _ => {
                let assignment = bytes.get(i) == Some(&b'=');
                let symbol = match (byte, assignment) {
                    (b'=', true) => {
                        i += 1;
                        "=="
                    }
                    (b'!', true) => {
                        i += 1;
                        "!="
                    }
                    (b'<', true) => {
                        i += 1;
                        "<="
                    }
                    (b'>', true) => {
                        i += 1;
                        ">="
                    }
                    (b'=', _) => "=",
                    (b'!', _) => "!",
                    (b'<', _) => "<",
                    (b'>', _) => ">",
                    (b'{', _) => "{",
                    (b'}', _) => "}",
                    (b'(', _) => "(",
                    (b')', _) => ")",
                    (b',', _) => ",",
                    (b';', _) => ";",
                    (b'+', _) => "+",
                    (b'-', _) => "-",
                    (b'*', _) => "*",
                    (b'/', _) => "/",
                    (b'%', _) => "%",
                    _ => return Err(Error::new(line, "unrecognized character")),
                };
                TokenKind::Symbol(symbol)
            }
        };
        tokens.push(Token { line, kind });
    }
    tokens.push(Token {
        line,
        kind: TokenKind::End,
    });
    Ok(tokens)
}

struct Parser {
    tokens: Vec<Token>,
    next: usize,
    expression_start: usize,
}

pub fn parse(text: &str) -> Result<Vec<Procedure>, Error> {
    let mut parser = Parser {
        tokens: tokenize(text)?,
        next: 0,
        expression_start: 0,
    };
    let mut procedures = Vec::new();
    while parser.peek().kind != TokenKind::End {
        if procedures.len() == 64 {
            return Err(parser.error("function limit exceeded"));
        }
        procedures.push(parser.procedure()?);
    }
    Ok(procedures)
}

impl Parser {
    fn peek(&self) -> &Token {
        &self.tokens[self.next]
    }

    fn error(&self, message: impl Into<String>) -> Error {
        Error::new(self.peek().line, message)
    }

    fn take(&mut self) -> Token {
        let token = self.peek().clone();
        if token.kind != TokenKind::End {
            self.next += 1;
        }
        token
    }

    fn symbol(&mut self, symbol: &'static str) -> bool {
        if self.peek().kind == TokenKind::Symbol(symbol) {
            self.take();
            true
        } else {
            false
        }
    }

    fn expect(&mut self, symbol: &'static str) -> Result<(), Error> {
        if self.symbol(symbol) {
            Ok(())
        } else {
            Err(self.error(format!("expected '{symbol}'")))
        }
    }

    fn word(&mut self, word: &str) -> bool {
        if matches!(&self.peek().kind, TokenKind::Word(name) if name == word) {
            self.take();
            true
        } else {
            false
        }
    }

    fn name(&mut self) -> Result<String, Error> {
        let token = self.take();
        if let TokenKind::Word(name) = token.kind {
            if !reserved(&name) {
                return Ok(name);
            }
        }
        Err(Error::new(token.line, "expected an identifier"))
    }

    fn procedure(&mut self) -> Result<Procedure, Error> {
        let line = self.peek().line;
        if !self.word("fn") {
            return Err(self.error("expected a function declaration"));
        }
        let name = self.name()?;
        self.expect("(")?;
        let mut parameters = Vec::new();
        if !self.symbol(")") {
            loop {
                if parameters.len() == MAX_ARGUMENTS {
                    return Err(self.error("function parameter limit exceeded"));
                }
                parameters.push(self.name()?);
                if !self.symbol(",") {
                    break;
                }
            }
            self.expect(")")?;
        }
        Ok(Procedure {
            line,
            name,
            parameters,
            body: self.block(0)?,
        })
    }

    fn block(&mut self, depth: usize) -> Result<Vec<Statement>, Error> {
        if depth >= MAX_DEPTH {
            return Err(self.error("nested block limit exceeded"));
        }
        self.expect("{")?;
        let mut statements = Vec::new();
        while !self.symbol("}") {
            if self.peek().kind == TokenKind::End {
                return Err(self.error("expected '}' before end of file"));
            }
            statements.push(self.statement(depth)?);
        }
        Ok(statements)
    }

    fn statement(&mut self, depth: usize) -> Result<Statement, Error> {
        let line = self.peek().line;
        let kind = if self.word("let") {
            let name = self.name()?;
            self.expect("=")?;
            let value = self.root_expression()?;
            self.expect(";")?;
            StatementKind::Let(name, value)
        } else if self.word("return") {
            let value = self.root_expression()?;
            self.expect(";")?;
            StatementKind::Return(value)
        } else if self.word("if") {
            let condition = self.root_expression()?;
            let branch = self.block(depth + 1)?;
            let alternate = if self.word("else") {
                self.block(depth + 1)?
            } else {
                Vec::new()
            };
            StatementKind::If(condition, branch, alternate)
        } else if self.word("while") {
            let condition = self.root_expression()?;
            StatementKind::While(condition, self.block(depth + 1)?)
        } else if matches!(self.peek().kind, TokenKind::Word(_))
            && self
                .tokens
                .get(self.next + 1)
                .is_some_and(|next| next.kind == TokenKind::Symbol("="))
        {
            let name = self.name()?;
            self.expect("=")?;
            let value = self.root_expression()?;
            self.expect(";")?;
            StatementKind::Set(name, value)
        } else {
            let value = self.root_expression()?;
            self.expect(";")?;
            StatementKind::Expression(value)
        };
        Ok(Statement { line, kind })
    }

    fn root_expression(&mut self) -> Result<Expression, Error> {
        self.expression_start = self.next;
        let value = self.expression(0, 0)?;
        if self.next - self.expression_start > MAX_EXPRESSION_TOKENS {
            return Err(Error::new(value.line, "expression token limit exceeded"));
        }
        Ok(value)
    }

    fn expression(&mut self, minimum: u8, depth: usize) -> Result<Expression, Error> {
        if depth >= MAX_DEPTH {
            return Err(self.error("expression nesting limit exceeded"));
        }
        if self.next - self.expression_start >= MAX_EXPRESSION_TOKENS {
            return Err(self.error("expression token limit exceeded"));
        }
        let token = self.take();
        let mut line = token.line;
        let kind = match token.kind {
            TokenKind::Integer(n) => ExpressionKind::Integer(
                i64::try_from(n).map_err(|_| Error::new(line, "integer literal exceeds i64"))?,
            ),
            TokenKind::Word(name) if !reserved(&name) => {
                if self.symbol("(") {
                    let mut arguments = Vec::new();
                    if !self.symbol(")") {
                        loop {
                            if arguments.len() == MAX_ARGUMENTS {
                                return Err(self.error("call argument limit exceeded"));
                            }
                            arguments.push(self.expression(0, depth + 1)?);
                            if !self.symbol(",") {
                                break;
                            }
                        }
                        self.expect(")")?;
                    }
                    ExpressionKind::Call(name, arguments)
                } else {
                    ExpressionKind::Local(name)
                }
            }
            TokenKind::Symbol("-") if self.peek().kind == TokenKind::Integer(1 << 63) => {
                self.take();
                ExpressionKind::Integer(i64::MIN)
            }
            TokenKind::Symbol("-" | "!") => {
                let op = if token.kind == TokenKind::Symbol("-") {
                    Unary::Negate
                } else {
                    Unary::Not
                };
                ExpressionKind::Unary(op, Box::new(self.expression(5, depth + 1)?))
            }
            TokenKind::Symbol("(") => {
                let inner = self.expression(0, depth + 1)?;
                self.expect(")")?;
                line = inner.line;
                inner.kind
            }
            _ => return Err(Error::new(line, "expected an expression")),
        };
        let mut left = Expression { line, kind };
        while let Some((op, precedence)) = binary(&self.peek().kind) {
            if precedence < minimum {
                break;
            }
            let line = self.take().line;
            let right = self.expression(precedence + 1, depth + 1)?;
            left = Expression {
                line,
                kind: ExpressionKind::Binary(op, Box::new(left), Box::new(right)),
            };
        }
        Ok(left)
    }
}

fn reserved(name: &str) -> bool {
    matches!(name, "fn" | "let" | "if" | "else" | "while" | "return")
}

fn binary(token: &TokenKind) -> Option<(Binary, u8)> {
    Some(match token {
        TokenKind::Symbol("==") => (Binary::Equal, 1),
        TokenKind::Symbol("!=") => (Binary::NotEqual, 1),
        TokenKind::Symbol("<") => (Binary::Less, 2),
        TokenKind::Symbol("<=") => (Binary::LessEqual, 2),
        TokenKind::Symbol(">") => (Binary::Greater, 2),
        TokenKind::Symbol(">=") => (Binary::GreaterEqual, 2),
        TokenKind::Symbol("+") => (Binary::Add, 3),
        TokenKind::Symbol("-") => (Binary::Subtract, 3),
        TokenKind::Symbol("*") => (Binary::Multiply, 4),
        TokenKind::Symbol("/") => (Binary::Divide, 4),
        TokenKind::Symbol("%") => (Binary::Remainder, 4),
        _ => return None,
    })
}
