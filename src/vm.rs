mod replay;
pub use replay::{
    CHECKPOINT_INTERVAL, HistoryInfo, MAX_CHECKPOINT_BYTES, MAX_CHECKPOINTS, ReplayError,
};

use std::collections::VecDeque;
use std::fmt;

use crate::Error;
use crate::compiler::{Instruction, Operation, Primitive, Program};
use crate::syntax::{Binary, Unary};

pub const MAX_HISTORY: usize = 16_384;
const MAX_FRAMES: usize = 64;
const MAX_OPERANDS: usize = 4096;
pub const MAX_ARRAY: usize = 4096;
pub const MAX_OBJECTS: usize = 1024;
const MAX_HEAP_CELLS: usize = 32_768;
const MAX_INPUT: usize = 4096;
const MAX_OUTPUT: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Value {
    Integer(i64),
    Reference(usize),
}

impl fmt::Display for Value {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Integer(number) => write!(formatter, "{number}"),
            Self::Reference(index) => write!(formatter, "@{index}"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub function: usize,
    pub instruction: usize,
    pub locals: Vec<Option<Value>>,
    pub(crate) base: usize,
}

impl Frame {
    /// Operand stack boundary belonging to this activation.
    pub fn base(&self) -> usize {
        self.base
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct State {
    pub frames: Vec<Frame>,
    pub operands: Vec<Value>,
    pub heap: Vec<Vec<Value>>,
    pub consumed_input: usize,
    pub transcript: Vec<Value>,
    pub result: Option<Value>,
    pub steps: u64,
    heap_cells: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Advanced,
    Finished(Value),
}

/// A compiled slot across all activations, or a cell in a numbered object.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Location {
    Local { function: usize, slot: usize },
    Cell { object: usize, offset: usize },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Change {
    pub location: Location,
    pub before: Option<Value>,
    pub after: Value,
}

enum FrameEdit {
    None,
    Pushed,
    Returned(Frame),
}

enum HeapEdit {
    None,
    Allocated,
    Cell {
        object: usize,
        offset: usize,
        prior: Value,
    },
}

struct Undo {
    instruction: usize,
    frame: FrameEdit,
    local: Option<(usize, Option<Value>)>,
    stack_at: usize,
    operands: Vec<Value>,
    heap: HeapEdit,
    input: usize,
    output: usize,
    result: Option<Value>,
    steps: u64,
}

impl Undo {
    fn same_frame_pc(&self) -> Option<usize> {
        matches!(self.frame, FrameEdit::None).then_some(self.instruction)
    }

    fn capture(state: &State, instruction: usize) -> Self {
        Self {
            instruction,
            frame: FrameEdit::None,
            local: None,
            stack_at: state.operands.len(),
            operands: Vec::new(),
            heap: HeapEdit::None,
            input: state.consumed_input,
            output: state.transcript.len(),
            result: state.result,
            steps: state.steps,
        }
    }

    fn restore(self, state: &mut State) {
        match self.frame {
            FrameEdit::None => {}
            FrameEdit::Pushed => {
                state.frames.pop();
            }
            FrameEdit::Returned(frame) => state.frames.push(frame),
        }
        let frame = state
            .frames
            .last_mut()
            .expect("undo restores the executing frame");
        frame.instruction = self.instruction;
        if let Some((slot, value)) = self.local {
            frame.locals[slot] = value;
        }
        state.operands.truncate(self.stack_at);
        state.operands.extend(self.operands);
        match self.heap {
            HeapEdit::None => {}
            HeapEdit::Allocated => {
                state.heap_cells -= state
                    .heap
                    .pop()
                    .expect("undo reverses one allocation")
                    .len()
            }
            HeapEdit::Cell {
                object,
                offset,
                prior,
            } => state.heap[object][offset] = prior,
        }
        state.consumed_input = self.input;
        state.transcript.truncate(self.output);
        state.result = self.result;
        state.steps = self.steps;
    }
}

pub struct Machine<'a> {
    program: &'a Program,
    input: Vec<i64>,
    state: State,
    history: VecDeque<Undo>,
    history_limit: usize,
    recording: Option<Box<replay::Recording>>,
    // Keep just the predecessor PC so eviction cannot invent a line entry.
    pc_before_history: Option<usize>,
}

impl<'a> Machine<'a> {
    pub fn new(program: &'a Program, input: Vec<i64>, history_limit: usize) -> Result<Self, Error> {
        if input.len() > MAX_INPUT {
            return Err(Error::new(0, "input exceeds 4096 integers"));
        }
        if history_limit > MAX_HISTORY {
            return Err(Error::new(0, "history limit exceeds 16384 instructions"));
        }
        let start = Frame {
            function: program.entry,
            instruction: 0,
            locals: vec![None; program.functions[program.entry].locals.len()],
            base: 0,
        };
        Ok(Self {
            program,
            input,
            state: State {
                frames: vec![start],
                operands: Vec::new(),
                heap: Vec::new(),
                consumed_input: 0,
                transcript: Vec::new(),
                result: None,
                steps: 0,
                heap_cells: 0,
            },
            history: VecDeque::new(),
            history_limit,
            recording: None,
            pc_before_history: None,
        })
    }

    pub fn state(&self) -> &State {
        &self.state
    }
    pub fn history_len(&self) -> usize {
        self.history.len()
    }

    /// Most recent completed instruction's store, including same-value stores.
    /// Returns None if that instruction is not retained or did not store.
    pub fn last_store(&self) -> Option<Change> {
        let undo = self.history.back()?;
        let (location, before, after) = if let Some((slot, prior)) = undo.local {
            let frame = self.frame();
            (
                Location::Local {
                    function: frame.function,
                    slot,
                },
                prior,
                frame.locals[slot]?,
            )
        } else if let HeapEdit::Cell {
            object,
            offset,
            prior,
        } = undo.heap
        {
            (
                Location::Cell { object, offset },
                Some(prior),
                self.state.heap[object][offset],
            )
        } else {
            return None;
        };
        Some(Change {
            location,
            before,
            after,
        })
    }

    /// Value-changing store at the tail of the current undo window, if any.
    /// Frame creation and zero-filling an allocation are not stores.
    pub fn last_change(&self) -> Option<Change> {
        self.last_store()
            .filter(|store| store.before != Some(store.after))
    }

    /// With history enabled, does the next instruction follow the previous
    /// one sequentially on the same source line and in the same frame?
    pub fn continues_source_line(&self) -> bool {
        let previous = match self.history.back() {
            Some(undo) => undo.same_frame_pc(),
            None => self.pc_before_history,
        };
        let (Some(pc), Some(frame)) = (previous, self.state.frames.last()) else {
            return false;
        };
        let code = &self.program.functions[frame.function].code;
        frame.instruction == pc + 1 && code[pc].line == code[frame.instruction].line
    }

    pub fn next_instruction(&self) -> Option<Instruction> {
        let frame = self.state.frames.last()?;
        self.program.functions[frame.function]
            .code
            .get(frame.instruction)
            .copied()
    }

    pub fn step(&mut self) -> Result<Step, Error> {
        if let Some(result) = self.state.result {
            return Ok(Step::Finished(result));
        }
        let instruction = self
            .next_instruction()
            .ok_or_else(|| Error::new(0, "instruction pointer is outside the current function"))?;
        let frame = self
            .state
            .frames
            .last_mut()
            .expect("an instruction has a frame");
        let original = frame.instruction;
        frame.instruction += 1;
        let mut delta = Undo::capture(&self.state, original);
        let result = self
            .state
            .steps
            .checked_add(1)
            .ok_or("step counter exhausted")
            .and_then(|steps| {
                self.execute(instruction.operation, &mut delta)?;
                self.state.steps = steps;
                Ok(())
            });
        if let Err(message) = result {
            delta.restore(&mut self.state);
            return Err(Error::new(instruction.line, message));
        }
        if self.history_limit > 0 {
            if self.history.len() == self.history_limit {
                self.pc_before_history = self
                    .history
                    .pop_front()
                    .and_then(|undo| undo.same_frame_pc());
            }
            self.history.push_back(delta);
        } else {
            self.pc_before_history = delta.same_frame_pc();
        }
        self.record_progress();
        Ok(self.state.result.map_or(Step::Advanced, Step::Finished))
    }

    pub fn reverse(&mut self) -> bool {
        let Some(delta) = self.history.pop_back() else {
            return false;
        };
        delta.restore(&mut self.state);
        true
    }

    fn frame(&self) -> &Frame {
        self.state
            .frames
            .last()
            .expect("the current instruction requires a frame")
    }

    fn frame_mut(&mut self) -> &mut Frame {
        self.state
            .frames
            .last_mut()
            .expect("the current instruction requires a frame")
    }

    fn arguments(&self, count: usize) -> Result<&[Value], &'static str> {
        let values = &self.state.operands;
        if values
            .len()
            .checked_sub(self.frame().base)
            .is_none_or(|n| n < count)
        {
            return Err("operand stack underflow");
        }
        Ok(&values[values.len() - count..])
    }

    fn replace_operands(
        &mut self,
        delta: &mut Undo,
        count: usize,
        value: Option<Value>,
    ) -> Result<(), &'static str> {
        self.arguments(count)?;
        let start = self.state.operands.len() - count;
        if start == MAX_OPERANDS && value.is_some() {
            return Err("operand stack limit reached");
        }
        delta.stack_at = start;
        delta
            .operands
            .extend_from_slice(&self.state.operands[start..]);
        self.state.operands.truncate(start);
        self.state.operands.extend(value);
        Ok(())
    }

    fn execute(&mut self, operation: Operation, delta: &mut Undo) -> Result<(), &'static str> {
        match operation {
            Operation::Push(value) => self.replace_operands(delta, 0, Some(Value::Integer(value))),
            Operation::Load(slot) => {
                let value = self.frame().locals[slot].ok_or("local has no value")?;
                self.replace_operands(delta, 0, Some(value))
            }
            Operation::Store(slot) => {
                let value = self.arguments(1)?[0];
                self.replace_operands(delta, 1, None)?;
                delta.local = Some((slot, self.frame_mut().locals[slot].replace(value)));
                Ok(())
            }
            Operation::Pop => self.replace_operands(delta, 1, None),
            Operation::Unary(op) => {
                let value = integer(self.arguments(1)?[0])?;
                let result = match op {
                    Unary::Negate => value.checked_neg().ok_or("integer overflow")?,
                    Unary::Not => i64::from(value == 0),
                };
                self.replace_operands(delta, 1, Some(Value::Integer(result)))
            }
            Operation::Binary(op) => {
                let args = self.arguments(2)?;
                let result = binary(op, args[0], args[1])?;
                self.replace_operands(delta, 2, Some(Value::Integer(result)))
            }
            Operation::Jump(target) => {
                self.frame_mut().instruction = target;
                Ok(())
            }
            Operation::JumpIfZero(target) => {
                let condition = integer(self.arguments(1)?[0])?;
                self.replace_operands(delta, 1, None)?;
                if condition == 0 {
                    self.frame_mut().instruction = target;
                }
                Ok(())
            }
            Operation::Call(function) => {
                if self.state.frames.len() == MAX_FRAMES {
                    return Err("call depth limit reached");
                }
                let callee = &self.program.functions[function];
                let arguments = self.arguments(callee.arity)?;
                let mut locals = vec![None; callee.locals.len()];
                for (slot, argument) in locals.iter_mut().zip(arguments) {
                    *slot = Some(*argument);
                }
                self.replace_operands(delta, callee.arity, None)?;
                self.state.frames.push(Frame {
                    function,
                    instruction: 0,
                    locals,
                    base: self.state.operands.len(),
                });
                delta.frame = FrameEdit::Pushed;
                Ok(())
            }
            Operation::Return => {
                let value = self.arguments(1)?[0];
                let count = self.state.operands.len() - self.frame().base;
                let entry = self.state.frames.len() == 1;
                self.replace_operands(delta, count, (!entry).then_some(value))?;
                let frame = self
                    .state
                    .frames
                    .pop()
                    .expect("return has an executing frame");
                delta.frame = FrameEdit::Returned(frame);
                if entry {
                    self.state.result = Some(value);
                }
                Ok(())
            }
            Operation::Primitive(primitive) => self.primitive(primitive, delta),
        }
    }

    fn primitive(&mut self, primitive: Primitive, delta: &mut Undo) -> Result<(), &'static str> {
        match primitive {
            Primitive::Read => {
                let value = self
                    .input
                    .get(self.state.consumed_input)
                    .copied()
                    .ok_or("recorded input exhausted")?;
                self.replace_operands(delta, 0, Some(Value::Integer(value)))?;
                self.state.consumed_input += 1;
                Ok(())
            }
            Primitive::Emit => {
                if self.state.transcript.len() == MAX_OUTPUT {
                    return Err("output transcript limit reached");
                }
                let value = self.arguments(1)?[0];
                self.state.transcript.push(value);
                Ok(())
            }
            Primitive::Alloc => {
                let size = usize::try_from(integer(self.arguments(1)?[0])?)
                    .map_err(|_| "invalid array length")?;
                if !(1..=MAX_ARRAY).contains(&size) {
                    return Err("array length must be between 1 and 4096");
                }
                let object = self.state.heap.len();
                let cells = self
                    .state
                    .heap_cells
                    .checked_add(size)
                    .ok_or("heap limit reached")?;
                if object == MAX_OBJECTS || cells > MAX_HEAP_CELLS {
                    return Err("heap limit reached");
                }
                self.replace_operands(delta, 1, Some(Value::Reference(object)))?;
                self.state.heap.push(vec![Value::Integer(0); size]);
                self.state.heap_cells = cells;
                delta.heap = HeapEdit::Allocated;
                Ok(())
            }
            Primitive::Load | Primitive::Store => {
                let count = if primitive == Primitive::Load { 2 } else { 3 };
                let arguments = self.arguments(count)?;
                let Value::Reference(object) = arguments[0] else {
                    return Err("expected a heap reference");
                };
                let offset = usize::try_from(integer(arguments[1])?)
                    .map_err(|_| "array index is outside the object")?;
                let prior = self
                    .state
                    .heap
                    .get(object)
                    .and_then(|values| values.get(offset))
                    .copied()
                    .ok_or("array index is outside the object")?;
                let value = arguments.get(2).copied().unwrap_or(prior);
                self.replace_operands(delta, count, Some(value))?;
                if primitive == Primitive::Store {
                    self.state.heap[object][offset] = value;
                    delta.heap = HeapEdit::Cell {
                        object,
                        offset,
                        prior,
                    };
                }
                Ok(())
            }
        }
    }
}

fn integer(value: Value) -> Result<i64, &'static str> {
    match value {
        Value::Integer(number) => Ok(number),
        Value::Reference(_) => Err("expected an integer"),
    }
}

fn binary(op: Binary, left: Value, right: Value) -> Result<i64, &'static str> {
    match op {
        Binary::Equal => return Ok(i64::from(left == right)),
        Binary::NotEqual => return Ok(i64::from(left != right)),
        _ => {}
    }
    let a = integer(left)?;
    let b = integer(right)?;
    let value = match op {
        Binary::Add => a.checked_add(b),
        Binary::Subtract => a.checked_sub(b),
        Binary::Multiply => a.checked_mul(b),
        Binary::Divide | Binary::Remainder if b == 0 => return Err("division by zero"),
        Binary::Divide => a.checked_div(b),
        Binary::Remainder => a.checked_rem(b),
        Binary::Less => Some(i64::from(a < b)),
        Binary::LessEqual => Some(i64::from(a <= b)),
        Binary::Greater => Some(i64::from(a > b)),
        Binary::GreaterEqual => Some(i64::from(a >= b)),
        Binary::Equal | Binary::NotEqual => unreachable!("equality accepts either value type"),
    };
    value.ok_or("integer overflow")
}
