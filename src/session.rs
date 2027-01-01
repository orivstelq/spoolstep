//! Typed, synchronous debugger controls. Clients can supply a cancellation callback
//! which is polled between instructions and before each bounded checkpoint refill.
use crate::{
    Change, Error, Frame, HistoryInfo, Instruction, Location, MAX_ARRAY, MAX_HISTORY, MAX_OBJECTS,
    Machine, Program, ReplayError, State, Step, Value,
};
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU64, Ordering};

pub const DEFAULT_HISTORY: usize = 4096;
pub const DEFAULT_REPLAY_BUDGET: u64 = 32768;
pub const MAX_WATCHES: usize = 32;
static NEXT_SESSION: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionId(u64);

impl SessionId {
    pub fn get(self) -> u64 {
        self.0
    }
}

/// Identifies a committed execution position within a process, including its revision.
/// Returning to the same step after movement creates a new identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StopId {
    pub session: SessionId,
    pub revision: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameHandle {
    stop: StopId,
    depth: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Step,
    Continue,
    Back,
    ReverseContinue,
    Seek(u64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub instructions: u64,
    pub replay: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StopKind {
    Completed,
    Halt(Value),
    Trap(Error),
    Breakpoint { line: usize },
    Watch { change: Change, reverse: bool },
    InstructionBudget,
    ReplayBudget(Error),
    Cancelled,
    HistoryExhausted,
    Evicted(Error),
    Unsupported(Error),
    ReplayFailed(Error),
    NoStops,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stop {
    pub id: StopId,
    pub step: u64,
    pub kind: StopKind,
    pub moved: u64,
    pub replayed: u64,
    /// Refill sizes in order, for clients that display progress.
    pub refills: Vec<u64>,
}

/// One successfully completed forward instruction. The location is the
/// instruction before execution, while store values describe its committed effect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InstructionEvent {
    pub step: u64,
    pub function: usize,
    pub depth: usize,
    pub pc: usize,
    pub instruction: Instruction,
    pub starts_visit: bool,
    pub store: Option<Change>,
}

/// The retained store at the preceding completed instruction, including its
/// exact source and bytecode location. A store never changes the active frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StoreObservation {
    pub step: u64,
    pub function: usize,
    pub depth: usize,
    pub pc: usize,
    pub instruction: Instruction,
    pub change: Change,
}

/// A single resumable command. Preserve this cursor between execution slices.
/// It is bound to the session and its current committed position.
pub struct Command {
    action: Action,
    remaining: Limits,
    skip_current: bool,
    position: StopId,
    finished: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Progress {
    Pending(Stop),
    Stopped(Stop),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WatchError {
    InvalidTarget,
    Limit,
}

pub struct Session<'a> {
    machine: Machine<'a>,
    program: &'a Program,
    breakpoints: BTreeSet<usize>,
    watches: BTreeSet<Location>,
    resume_visit: bool,
    id: StopId,
}

impl<'a> Session<'a> {
    pub fn new(
        program: &'a Program,
        input: Vec<i64>,
        history: usize,
        checkpoints: bool,
    ) -> Result<Self, Error> {
        if !(1..=MAX_HISTORY).contains(&history) {
            return Err(Error::new(
                0,
                "debugger history must be between 1 and 16384",
            ));
        }
        let mut machine = Machine::new(program, input, history)?;
        if checkpoints {
            machine.enable_checkpoints()?;
        }
        let id = loop {
            let current = NEXT_SESSION.load(Ordering::Relaxed);
            let next = current
                .checked_add(1)
                .ok_or_else(|| Error::new(0, "session identities exhausted"))?;
            if NEXT_SESSION
                .compare_exchange_weak(current, next, Ordering::Relaxed, Ordering::Relaxed)
                .is_ok()
            {
                break current;
            }
        };
        Ok(Self {
            machine,
            program,
            breakpoints: BTreeSet::new(),
            watches: BTreeSet::new(),
            resume_visit: false,
            id: StopId {
                session: SessionId(id),
                revision: 0,
            },
        })
    }

    pub fn program(&self) -> &'a Program {
        self.program
    }
    pub fn state(&self) -> &State {
        self.machine.state()
    }
    pub fn stop_id(&self) -> StopId {
        self.id
    }
    /// Inclusive history bounds, without scanning the undo ring.
    pub fn history_range(&self) -> (u64, u64) {
        self.machine.history_range()
    }
    pub fn history_info(&self) -> HistoryInfo {
        self.machine.history_info()
    }
    pub fn history_len(&self) -> usize {
        self.machine.history_len()
    }
    pub fn checkpoints(&self) -> impl Iterator<Item = (u64, usize)> + '_ {
        self.machine.checkpoints()
    }
    pub fn next_instruction(&self) -> Option<Instruction> {
        self.machine.next_instruction()
    }
    pub fn continues_source_line(&self) -> bool {
        self.machine.continues_source_line()
    }
    pub fn last_store(&self) -> Option<Change> {
        self.machine.last_store()
    }
    pub fn last_store_position(&self) -> Option<StoreObservation> {
        let change = self.machine.last_store()?;
        let state = self.state();
        let frame = state.frames.last()?;
        let pc = frame.instruction.checked_sub(1)?;
        let instruction = *self.program.functions()[frame.function].code.get(pc)?;
        Some(StoreObservation {
            step: state.steps,
            function: frame.function,
            depth: state.frames.len() - 1,
            pc,
            instruction,
            change,
        })
    }
    pub fn last_change(&self) -> Option<Change> {
        self.machine.last_change()
    }
    pub fn frame_handle(&self, depth: usize) -> Option<FrameHandle> {
        self.state().frames.get(depth).map(|_| FrameHandle {
            stop: self.id,
            depth,
        })
    }
    pub fn inspect_frame(&self, handle: FrameHandle) -> Option<&Frame> {
        if handle.stop != self.id {
            return None;
        }
        self.state().frames.get(handle.depth)
    }
    pub fn breakpoints(&self) -> &BTreeSet<usize> {
        &self.breakpoints
    }
    pub fn watches(&self) -> &BTreeSet<Location> {
        &self.watches
    }
    /// Returns false for a line with no compiled instruction.
    pub fn add_breakpoint(&mut self, line: usize) -> bool {
        if !self
            .program
            .functions()
            .iter()
            .any(|f| f.code.iter().any(|i| i.line == line))
        {
            return false;
        }
        self.breakpoints.insert(line);
        true
    }
    pub fn remove_breakpoint(&mut self, line: usize) -> bool {
        self.breakpoints.remove(&line)
    }
    pub fn add_watch(&mut self, location: Location) -> Result<bool, WatchError> {
        let valid = match location {
            Location::Local { function, slot } => self
                .program
                .functions()
                .get(function)
                .is_some_and(|f| slot < f.locals.len()),
            Location::Cell { object, offset } => object < MAX_OBJECTS && offset < MAX_ARRAY,
        };
        if !valid {
            return Err(WatchError::InvalidTarget);
        }
        if self.watches.contains(&location) {
            return Ok(false);
        }
        if self.watches.len() == MAX_WATCHES {
            return Err(WatchError::Limit);
        }
        Ok(self.watches.insert(location))
    }
    pub fn remove_watch(&mut self, location: Location) -> bool {
        self.watches.remove(&location)
    }

    /// Start a command. Polling it in slices preserves breakpoint visit search
    /// state and the total instruction and replay budgets across yields.
    pub fn begin(&self, action: Action, limits: Limits) -> Command {
        Command {
            action,
            remaining: limits,
            skip_current: self.machine.continues_source_line(),
            position: self.id,
            finished: false,
        }
    }

    /// Execute up to `slice` forward or backward instructions. A seek is an
    /// atomic operation. Its checkpoint replay is bounded by the replay allowance.
    /// The observer receives committed forward instructions only, including stores
    /// that leave a value unchanged. Cancellation preserves completed movement.
    pub fn poll(
        &mut self,
        command: &mut Command,
        slice: u64,
        mut cancelled: impl FnMut() -> bool,
        mut observe: impl FnMut(InstructionEvent),
    ) -> Progress {
        if command.finished
            || command.position != self.id
            || (slice == 0
                && command.remaining.instructions != 0
                && !matches!(command.action, Action::Seek(_)))
        {
            return Progress::Stopped(Stop {
                id: self.id,
                step: self.state().steps,
                kind: StopKind::Unsupported(Error::new(
                    0,
                    "command is finished, stale, or has an empty slice",
                )),
                moved: 0,
                replayed: 0,
                refills: Vec::new(),
            });
        }
        let limits = Limits {
            instructions: command.remaining.instructions.min(slice),
            replay: command.remaining.replay,
        };
        let before = self.state().steps;
        let mut refills = Vec::new();
        let mut replayed = 0;
        let kind = if cancelled() {
            StopKind::Cancelled
        } else {
            match command.action {
                Action::Step | Action::Continue => self.advance(
                    limits.instructions,
                    command.action == Action::Continue,
                    &mut cancelled,
                    &mut observe,
                ),
                Action::Back | Action::ReverseContinue => self.rewind(
                    limits,
                    command.action == Action::ReverseContinue,
                    &mut command.skip_current,
                    &mut cancelled,
                    &mut refills,
                ),
                Action::Seek(target) => {
                    match self.machine.seek_with_allowance(target, limits.replay) {
                        Ok(n) => {
                            replayed = n;
                            if target != before {
                                self.resume_visit = false;
                            }
                            StopKind::Completed
                        }
                        Err(error) => Self::replay_error(error),
                    }
                }
            }
        };
        let step = self.state().steps;
        if step != before {
            self.id.revision = self
                .id
                .revision
                .checked_add(1)
                .expect("execution revisions exhausted");
        }
        replayed += refills.iter().sum::<u64>();
        let moved = step.abs_diff(before);
        command.position = self.id;
        command.remaining.replay -= replayed;
        let pending = if matches!(command.action, Action::Seek(_)) {
            false
        } else {
            command.remaining.instructions -= moved;
            command.remaining.instructions > 0
                && matches!(kind, StopKind::InstructionBudget | StopKind::Completed)
        };
        let stop = Stop {
            id: self.id,
            step,
            kind,
            moved,
            replayed,
            refills,
        };
        command.finished = !pending;
        if pending {
            Progress::Pending(stop)
        } else {
            Progress::Stopped(stop)
        }
    }

    /// Execute one command synchronously, with the original command semantics.
    pub fn execute(
        &mut self,
        action: Action,
        limits: Limits,
        cancelled: impl FnMut() -> bool,
    ) -> Stop {
        let mut command = self.begin(action, limits);
        match self.poll(&mut command, limits.instructions, cancelled, |_| {}) {
            Progress::Stopped(stop) => stop,
            Progress::Pending(_) => unreachable!("full instruction allowance provided"),
        }
    }

    fn replay_error(error: ReplayError) -> StopKind {
        match error {
            ReplayError::Evicted(e) => StopKind::Evicted(e),
            ReplayError::BeyondNewest(e) => StopKind::Unsupported(e),
            ReplayError::Budget(e) => StopKind::ReplayBudget(e),
            ReplayError::Failed(e) => StopKind::ReplayFailed(e),
        }
    }

    fn breakpoint(&mut self) -> Option<StopKind> {
        let line = self.machine.next_instruction()?.line;
        if !self.breakpoints.contains(&line) {
            return None;
        }
        self.resume_visit = true;
        Some(StopKind::Breakpoint { line })
    }
    fn watched_change(&self) -> Option<Change> {
        self.machine
            .last_change()
            .filter(|change| self.watches.contains(&change.location))
    }
    fn advance(
        &mut self,
        limit: u64,
        search: bool,
        cancelled: &mut impl FnMut() -> bool,
        observe: &mut impl FnMut(InstructionEvent),
    ) -> StopKind {
        let mut bypass = std::mem::take(&mut self.resume_visit) && search;
        for _ in 0..limit {
            if cancelled() {
                self.resume_visit = bypass;
                return StopKind::Cancelled;
            }
            if search && !bypass {
                if let Some(stop) = self.breakpoint() {
                    return stop;
                }
            }
            let event = self
                .machine
                .state()
                .frames
                .last()
                .zip(self.machine.next_instruction())
                .map(|(frame, instruction)| InstructionEvent {
                    step: self.machine.state().steps.saturating_add(1),
                    function: frame.function,
                    depth: self.machine.state().frames.len() - 1,
                    pc: frame.instruction,
                    instruction,
                    starts_visit: !self.machine.continues_source_line(),
                    store: None,
                });
            let outcome = self.machine.step();
            if outcome.is_ok() {
                if let Some(mut event) = event {
                    event.store = self.machine.last_store();
                    observe(event);
                }
            }
            match outcome {
                Ok(Step::Advanced) => {
                    bypass = bypass && self.machine.continues_source_line();
                    if search {
                        if let Some(change) = self.watched_change() {
                            self.resume_visit = bypass;
                            return StopKind::Watch {
                                change,
                                reverse: false,
                            };
                        }
                    }
                }
                Ok(Step::Finished(value)) => return StopKind::Halt(value),
                Err(error) => {
                    self.resume_visit = bypass;
                    return StopKind::Trap(error);
                }
            }
        }
        self.resume_visit = bypass;
        if search {
            StopKind::InstructionBudget
        } else {
            StopKind::Completed
        }
    }

    fn rewind(
        &mut self,
        limits: Limits,
        search: bool,
        skip_current: &mut bool,
        cancelled: &mut impl FnMut() -> bool,
        refills: &mut Vec<u64>,
    ) -> StopKind {
        if search && self.breakpoints.is_empty() && self.watches.is_empty() {
            return StopKind::NoStops;
        }
        let mut allowance = limits.replay;
        for _ in 0..limits.instructions {
            if cancelled() {
                return StopKind::Cancelled;
            }
            if self.machine.history_len() == 0 {
                match self.machine.refill_with_allowance(allowance) {
                    Ok(0) => return StopKind::HistoryExhausted,
                    Ok(n) => {
                        allowance -= n;
                        refills.push(n);
                    }
                    Err(error) => return Self::replay_error(error),
                }
            }
            let change = if search { self.watched_change() } else { None };
            assert!(self.machine.reverse());
            self.resume_visit = false;
            if let Some(change) = change {
                return StopKind::Watch {
                    change,
                    reverse: true,
                };
            }
            if !search || self.machine.continues_source_line() {
                continue;
            }
            if !*skip_current {
                if let Some(stop) = self.breakpoint() {
                    return stop;
                }
            }
            *skip_current = false;
        }
        if search {
            if self.state().steps == self.machine.history_range().0 {
                StopKind::HistoryExhausted
            } else {
                StopKind::InstructionBudget
            }
        } else {
            StopKind::Completed
        }
    }
}
