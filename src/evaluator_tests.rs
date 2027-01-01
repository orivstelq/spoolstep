//! Test-only tree-walking evaluator. Shares syntax parsing and Value labels only;
//! executes lexical scopes and expressions directly, without compiling bytecode.
use crate::syntax::{
    self, Binary, Expression, ExpressionKind, Procedure, Statement, StatementKind, Unary,
};
use crate::{Machine, Step, Value, compile};
use std::collections::BTreeMap;

type Fault = &'static str;
type Scope = BTreeMap<String, Value>;
struct Evaluator<'a> {
    functions: &'a [Procedure],
    input: &'a [i64],
    cursor: usize,
    transcript: Vec<Value>,
    heap: Vec<Vec<Value>>,
    fuel: usize,
}

fn number(value: Value) -> Result<i64, Fault> {
    if let Value::Integer(n) = value {
        Ok(n)
    } else {
        Err("expected an integer")
    }
}
fn integer(n: i128) -> Result<Value, Fault> {
    i64::try_from(n)
        .map(Value::Integer)
        .map_err(|_| "integer overflow")
}
fn truth(value: Value) -> Result<bool, Fault> {
    Ok(number(value)? != 0)
}
fn arithmetic(op: Binary, left: Value, right: Value) -> Result<Value, Fault> {
    if matches!(op, Binary::Equal | Binary::NotEqual) {
        return Ok(Value::Integer(i64::from(
            (left == right) == (op == Binary::Equal),
        )));
    }
    let a = i128::from(number(left)?);
    let b = i128::from(number(right)?);
    let n = match op {
        Binary::Add => a + b,
        Binary::Subtract => a - b,
        Binary::Multiply => a * b,
        Binary::Divide | Binary::Remainder if b == 0 => return Err("division by zero"),
        Binary::Divide | Binary::Remainder if a == i128::from(i64::MIN) && b == -1 => {
            return Err("integer overflow");
        }
        Binary::Divide => a / b,
        Binary::Remainder => a % b,
        Binary::Less => i128::from(a < b),
        Binary::LessEqual => i128::from(a <= b),
        Binary::Greater => i128::from(a > b),
        Binary::GreaterEqual => i128::from(a >= b),
        Binary::Equal | Binary::NotEqual => unreachable!(),
    };
    integer(n)
}

impl Evaluator<'_> {
    fn tick(&mut self) {
        self.fuel = self
            .fuel
            .checked_sub(1)
            .expect("oracle program exceeded its bounded evaluation fuel");
    }
    fn call(&mut self, name: &str, args: &[Value], depth: usize) -> Result<Value, Fault> {
        self.tick();
        match name {
            "read" => {
                let n = *self
                    .input
                    .get(self.cursor)
                    .ok_or("recorded input exhausted")?;
                self.cursor += 1;
                return Ok(Value::Integer(n));
            }
            "emit" => {
                self.transcript.push(args[0]);
                return Ok(args[0]);
            }
            "alloc" => {
                let size = usize::try_from(number(args[0])?).map_err(|_| "invalid array length")?;
                if !(1..=4096).contains(&size) {
                    return Err("array length must be between 1 and 4096");
                }
                let id = self.heap.len();
                self.heap.push(vec![Value::Integer(0); size]);
                return Ok(Value::Reference(id));
            }
            "load" | "store" => {
                let Value::Reference(id) = args[0] else {
                    return Err("expected a heap reference");
                };
                let offset = usize::try_from(number(args[1])?)
                    .map_err(|_| "array index is outside the object")?;
                let cell = self
                    .heap
                    .get_mut(id)
                    .and_then(|object| object.get_mut(offset))
                    .ok_or("array index is outside the object")?;
                if name == "store" {
                    *cell = args[2];
                }
                return Ok(*cell);
            }
            _ => {}
        }
        if depth == 64 {
            return Err("call depth limit reached");
        }
        let function = self
            .functions
            .iter()
            .find(|f| f.name == name)
            .expect("valid source");
        let mut scopes = vec![
            function
                .parameters
                .iter()
                .cloned()
                .zip(args.iter().copied())
                .collect(),
        ];
        Ok(self
            .block(&function.body, &mut scopes, depth + 1)?
            .unwrap_or(Value::Integer(0)))
    }
    fn expr(&mut self, expr: &Expression, scopes: &[Scope], depth: usize) -> Result<Value, Fault> {
        self.tick();
        match &expr.kind {
            ExpressionKind::Integer(n) => Ok(Value::Integer(*n)),
            ExpressionKind::Local(name) => Ok(*scopes
                .iter()
                .rev()
                .find_map(|scope| scope.get(name))
                .expect("valid source")),
            ExpressionKind::Unary(op, inner) => {
                let n = number(self.expr(inner, scopes, depth)?)?;
                match op {
                    Unary::Negate => integer(-i128::from(n)),
                    Unary::Not => Ok(Value::Integer(i64::from(n == 0))),
                }
            }
            ExpressionKind::Binary(op, left, right) => {
                let lhs = self.expr(left, scopes, depth)?;
                let rhs = self.expr(right, scopes, depth)?;
                arithmetic(*op, lhs, rhs)
            }
            ExpressionKind::Call(name, arguments) => {
                let args = arguments
                    .iter()
                    .map(|arg| self.expr(arg, scopes, depth))
                    .collect::<Result<Vec<_>, _>>()?;
                self.call(name, &args, depth)
            }
        }
    }
    fn nested(
        &mut self,
        body: &[Statement],
        scopes: &mut Vec<Scope>,
        depth: usize,
    ) -> Result<Option<Value>, Fault> {
        scopes.push(Scope::new());
        let value = self.block(body, scopes, depth);
        scopes.pop();
        value
    }
    fn block(
        &mut self,
        body: &[Statement],
        scopes: &mut Vec<Scope>,
        depth: usize,
    ) -> Result<Option<Value>, Fault> {
        for statement in body {
            self.tick();
            match &statement.kind {
                StatementKind::Let(name, expr) => {
                    let value = self.expr(expr, scopes, depth)?;
                    scopes.last_mut().unwrap().insert(name.clone(), value);
                }
                StatementKind::Set(name, expr) => {
                    let value = self.expr(expr, scopes, depth)?;
                    *scopes
                        .iter_mut()
                        .rev()
                        .find_map(|scope| scope.get_mut(name))
                        .expect("valid source") = value;
                }
                StatementKind::Return(expr) => return self.expr(expr, scopes, depth).map(Some),
                StatementKind::Expression(expr) => {
                    self.expr(expr, scopes, depth)?;
                }
                StatementKind::If(condition, yes, no) => {
                    let body = if truth(self.expr(condition, scopes, depth)?)? {
                        yes
                    } else {
                        no
                    };
                    if let Some(result) = self.nested(body, scopes, depth)? {
                        return Ok(Some(result));
                    }
                }
                StatementKind::While(condition, body) => {
                    while truth(self.expr(condition, scopes, depth)?)? {
                        if let Some(result) = self.nested(body, scopes, depth)? {
                            return Ok(Some(result));
                        }
                    }
                }
            }
        }
        Ok(None)
    }
}

fn compare(source: &str, input: &[i64], seed: u64) {
    let ast = syntax::parse(source).unwrap();
    let mut oracle = Evaluator {
        functions: &ast,
        input,
        cursor: 0,
        transcript: Vec::new(),
        heap: Vec::new(),
        fuel: 100_000,
    };
    let expected = oracle.call("main", &[], 0);
    let program = compile(source).unwrap();
    let mut vm = Machine::new(&program, input.to_vec(), 4096).unwrap();
    vm.enable_checkpoints().unwrap();
    let mut trace = vec![vm.state().clone()];
    let actual = loop {
        assert!(trace.len() < 4096, "seed {seed}\n{source}");
        match vm.step() {
            Ok(Step::Advanced) => trace.push(vm.state().clone()),
            Ok(Step::Finished(value)) => {
                trace.push(vm.state().clone());
                break Ok(value);
            }
            Err(error) => {
                assert_eq!(vm.state(), trace.last().unwrap());
                break Err(error.message);
            }
        }
    };
    assert_eq!(
        actual.as_ref().map_err(String::as_str),
        expected.as_ref().map_err(|e| *e),
        "seed {seed}\n{source}"
    );
    assert_eq!(
        vm.state().consumed_input,
        oracle.cursor,
        "seed {seed}\n{source}"
    );
    assert_eq!(
        vm.state().transcript,
        oracle.transcript,
        "seed {seed}\n{source}"
    );
    assert_eq!(vm.state().heap, oracle.heap, "seed {seed}\n{source}");
    #[cfg(feature = "portable-replay")]
    let hashes = trace
        .iter()
        .map(crate::portable::fingerprint)
        .collect::<Vec<_>>();
    for (index, expected) in trace.iter().enumerate().rev().skip(1) {
        assert!(vm.reverse());
        assert_eq!(vm.state(), expected, "seed {seed}, step {index}\n{source}");
        #[cfg(feature = "portable-replay")]
        assert_eq!(crate::portable::fingerprint(vm.state()), hashes[index]);
    }
    for expected in trace.iter().skip(1) {
        vm.step().unwrap();
        assert_eq!(vm.state(), expected, "seed {seed}\n{source}");
    }
}

#[test]
fn generated_tree_evaluator_matches_vm_effects() {
    for seed in [
        1_u64, 2, 3, 5, 8, 13, 21, 34, 55, 89, 144, 233, 377, 610, 987, 1597,
    ] {
        let mut random = seed;
        let mut next = || {
            random = random.wrapping_mul(6364136223846793005).wrapping_add(1);
            (random >> 32) as i64
        };
        let n = next() % 12 + 1;
        let a = next() % 17 - 8;
        let b = next() % 7 + 1;
        let operator = ["+", "-", "*", "/", "%"][next() as usize % 5];
        let source = format!(
            "fn f(n,a){{if n<=0 {{return load(a,0);}} let x=n {operator} {b}; store(a,0,load(a,0)+x); if n%2 {{let x=load(a,0);emit(x);}} return f(n-1,a);}} fn main(){{let a=alloc(2);store(a,1,a);let alias=load(a,1);let n=read();let s=read();while n>0 {{if n%2 {{s=s+n;}}else{{s=s-n;}}n=n-1;}}store(alias,0,s);store(a,0,s);return emit(f({n},alias));}}"
        );
        compare(&source, &[n, a], seed);
    }
}

#[test]
fn evaluator_boundary_cases() {
    for (source, input) in [
        ("fn main(){return -7/3;}", vec![]),
        ("fn main(){return -7%3;}", vec![]),
        ("fn main(){return 9223372036854775807+1;}", vec![]),
        (
            "fn main(){emit(read());return -9223372036854775808/-1;}",
            vec![i64::MIN],
        ),
        ("fn main(){return -9223372036854775808%-1;}", vec![]),
        ("fn main(){return -(-9223372036854775808);}", vec![]),
        (
            "fn main(){let a=alloc(1);store(a,0,a);emit(a==load(a,0));return load(a,2);}",
            vec![],
        ),
        ("fn main(){emit(read());return read();}", vec![i64::MAX]),
        ("fn main(){return 1/0;}", vec![]),
        ("fn main(){return 9223372036854775807*2;}", vec![]),
        ("fn main(){return main();}", vec![]),
        (
            "fn f(n){if n {return f(n-1);} } fn main(){return f(10);}",
            vec![],
        ),
    ] {
        compare(source, &input, 0);
    }
}
