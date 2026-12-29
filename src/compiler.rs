use crate::Error;
use crate::syntax::{self, Binary, Expression, ExpressionKind, Statement, StatementKind, Unary};
use std::collections::HashMap;

pub(crate) const MAX_LOCALS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Primitive {
    Read,
    Emit,
    Alloc,
    Load,
    Store,
}

impl Primitive {
    fn named(name: &str) -> Option<(Self, usize)> {
        Some(match name {
            "read" => (Self::Read, 0),
            "emit" => (Self::Emit, 1),
            "alloc" => (Self::Alloc, 1),
            "load" => (Self::Load, 2),
            "store" => (Self::Store, 3),
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    Push(i64),
    Load(usize),
    Store(usize),
    Pop,
    Unary(Unary),
    Binary(Binary),
    Jump(usize),
    JumpIfZero(usize),
    Call(usize),
    Primitive(Primitive),
    Return,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Instruction {
    pub line: usize,
    pub operation: Operation,
}

#[derive(Debug)]
pub struct Function {
    pub name: String,
    pub arity: usize,
    pub locals: Vec<String>,
    pub code: Vec<Instruction>,
}

#[derive(Debug)]
pub struct Program {
    pub(crate) functions: Vec<Function>,
    pub(crate) entry: usize,
}

impl Program {
    pub fn functions(&self) -> &[Function] {
        &self.functions
    }
}

struct Compiler<'a> {
    known: &'a HashMap<&'a str, (usize, usize)>,
    scopes: Vec<HashMap<&'a str, usize>>,
    function: Function,
}

pub fn compile(source: &str) -> Result<Program, Error> {
    let procedures = syntax::parse(source)?;
    let mut known = HashMap::new();
    for (index, procedure) in procedures.iter().enumerate() {
        if Primitive::named(&procedure.name).is_some()
            || known
                .insert(procedure.name.as_str(), (index, procedure.parameters.len()))
                .is_some()
        {
            return Err(Error::new(
                procedure.line,
                format!("function '{}' is already defined", procedure.name),
            ));
        }
    }
    let Some(&(entry, 0)) = known.get("main") else {
        return Err(Error::new(
            0,
            "expected a main() function without parameters",
        ));
    };

    let mut functions = Vec::new();
    for procedure in &procedures {
        let mut compiler = Compiler {
            known: &known,
            scopes: vec![HashMap::new()],
            function: Function {
                name: procedure.name.clone(),
                arity: procedure.parameters.len(),
                locals: Vec::new(),
                code: Vec::new(),
            },
        };
        for parameter in &procedure.parameters {
            compiler.declare(parameter, procedure.line)?;
        }
        for statement in &procedure.body {
            compiler.statement(statement)?;
        }
        compiler.emit(procedure.line, Operation::Push(0));
        compiler.emit(procedure.line, Operation::Return);
        functions.push(compiler.function);
    }
    Ok(Program { functions, entry })
}

impl<'a> Compiler<'a> {
    fn emit(&mut self, line: usize, operation: Operation) -> usize {
        let index = self.function.code.len();
        self.function.code.push(Instruction { line, operation });
        index
    }

    fn patch(&mut self, index: usize) {
        let target = self.function.code.len();
        let operation = &mut self.function.code[index].operation;
        match operation {
            Operation::Jump(value) | Operation::JumpIfZero(value) => *value = target,
            _ => unreachable!("only branch targets are patched"),
        }
    }

    fn declare(&mut self, name: &'a str, line: usize) -> Result<usize, Error> {
        let scope = self
            .scopes
            .last_mut()
            .expect("a function has a lexical scope");
        let slot = self.function.locals.len();
        if slot == MAX_LOCALS {
            return Err(Error::new(line, "function local slot limit exceeded"));
        }
        if scope.contains_key(name) {
            return Err(Error::new(
                line,
                format!("local '{name}' is already declared in this block"),
            ));
        }
        scope.insert(name, slot);
        self.function.locals.push(name.to_owned());
        Ok(slot)
    }

    fn local(&self, name: &str, line: usize) -> Result<usize, Error> {
        self.scopes
            .iter()
            .rev()
            .find_map(|scope| scope.get(name).copied())
            .ok_or_else(|| Error::new(line, format!("unknown local '{name}'")))
    }

    fn block(&mut self, statements: &'a [Statement]) -> Result<(), Error> {
        self.scopes.push(HashMap::new());
        for statement in statements {
            self.statement(statement)?;
        }
        self.scopes.pop();
        Ok(())
    }

    fn statement(&mut self, statement: &'a Statement) -> Result<(), Error> {
        let line = statement.line;
        match &statement.kind {
            StatementKind::Let(name, value) => {
                self.expression(value)?;
                let slot = self.declare(name, line)?;
                self.emit(line, Operation::Store(slot));
            }
            StatementKind::Set(name, value) => {
                let slot = self.local(name, line)?;
                self.expression(value)?;
                self.emit(line, Operation::Store(slot));
            }
            StatementKind::Return(value) => {
                self.expression(value)?;
                self.emit(line, Operation::Return);
            }
            StatementKind::Expression(value) => {
                self.expression(value)?;
                self.emit(line, Operation::Pop);
            }
            StatementKind::If(condition, yes, no) => {
                self.expression(condition)?;
                let branch = self.emit(line, Operation::JumpIfZero(0));
                self.block(yes)?;
                if no.is_empty() {
                    self.patch(branch);
                } else {
                    let end = self.emit(line, Operation::Jump(0));
                    self.patch(branch);
                    self.block(no)?;
                    self.patch(end);
                }
            }
            StatementKind::While(condition, body) => {
                let start = self.function.code.len();
                self.expression(condition)?;
                let end = self.emit(line, Operation::JumpIfZero(0));
                self.block(body)?;
                self.emit(line, Operation::Jump(start));
                self.patch(end);
            }
        }
        Ok(())
    }

    fn expression(&mut self, value: &'a Expression) -> Result<(), Error> {
        let line = value.line;
        let operation = match &value.kind {
            ExpressionKind::Integer(number) => Operation::Push(*number),
            ExpressionKind::Local(name) => Operation::Load(self.local(name, line)?),
            ExpressionKind::Unary(op, inner) => {
                self.expression(inner)?;
                Operation::Unary(*op)
            }
            ExpressionKind::Binary(op, left, right) => {
                self.expression(left)?;
                self.expression(right)?;
                Operation::Binary(*op)
            }
            ExpressionKind::Call(name, arguments) => {
                let (operation, arity) = match Primitive::named(name) {
                    Some((primitive, arity)) => (Operation::Primitive(primitive), arity),
                    None => {
                        let &(index, arity) = self.known.get(name.as_str()).ok_or_else(|| {
                            Error::new(line, format!("unknown function '{name}'"))
                        })?;
                        (Operation::Call(index), arity)
                    }
                };
                if arguments.len() != arity {
                    return Err(Error::new(
                        line,
                        format!("'{name}' requires {arity} arguments"),
                    ));
                }
                for argument in arguments {
                    self.expression(argument)?;
                }
                operation
            }
        };
        self.emit(line, operation);
        Ok(())
    }
}
