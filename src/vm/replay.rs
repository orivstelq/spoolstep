//! A single deterministic timeline. Only the live machine owns the recording.
use super::*;
use crate::compiler::MAX_LOCALS;
use crate::syntax::MAX_ARGUMENTS;

pub const CHECKPOINT_INTERVAL: u64 = 1024;
const INTERVAL: u64 = CHECKPOINT_INTERVAL;
pub const MAX_CHECKPOINTS: usize = 32;
const COUNT: usize = MAX_CHECKPOINTS;
pub const MAX_CHECKPOINT_BYTES: usize = 16 * 1024 * 1024;
const BYTES: usize = MAX_CHECKPOINT_BYTES;

// These are compile-time checked products. The compiler emits balanced
// expressions (one operand at Return) and at most 16 arguments per call.
const MAX_SNAPSHOT: usize = size_of::<Checkpoint>()
    + MAX_FRAMES * (size_of::<Frame>() + MAX_LOCALS * size_of::<Option<Value>>())
    + MAX_OBJECTS * size_of::<Vec<Value>>()
    + (MAX_HEAP_CELLS + MAX_OPERANDS + MAX_OUTPUT) * size_of::<Value>();
const _: () = {
    let scratch_limit = 4 * 1024 * 1024;
    let max_delta = size_of::<Undo>()
        + MAX_ARGUMENTS * size_of::<Value>()
        + MAX_LOCALS * size_of::<Option<Value>>();
    assert!(MAX_SNAPSHOT <= 1024 * 1024);
    // The oldest snapshot always covers even the largest possible undo ring.
    assert!((COUNT - 1) * INTERVAL as usize >= MAX_HISTORY);
    assert!((BYTES / MAX_SNAPSHOT - 1) * INTERVAL as usize >= MAX_HISTORY);
    assert!(
        size_of::<Machine>()
            + MAX_SNAPSHOT
            + MAX_INPUT * size_of::<i64>()
            + (INTERVAL as usize + 1) * max_delta
            <= scratch_limit
    );
};

struct Checkpoint {
    state: State,
    previous: Option<usize>,
    bytes: usize,
}

pub(super) struct Recording {
    snapshots: VecDeque<Checkpoint>,
    bytes: usize,
    newest: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HistoryInfo {
    pub oldest: u64,
    pub newest: u64,
    pub checkpoints: usize,
    pub checkpoint_bytes: usize,
    pub undo_bytes: usize,
}

/// Typed failure for history navigation. Existing Machine methods still return Error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReplayError {
    Evicted(Error),
    BeyondNewest(Error),
    Budget(Error),
    Failed(Error),
}

impl ReplayError {
    fn into_error(self) -> Error {
        match self {
            Self::Evicted(e) | Self::BeyondNewest(e) | Self::Budget(e) | Self::Failed(e) => e,
        }
    }
}

impl std::fmt::Display for ReplayError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Evicted(e) | Self::BeyondNewest(e) | Self::Budget(e) | Self::Failed(e) => {
                e.fmt(f)
            }
        }
    }
}
impl std::error::Error for ReplayError {}

fn add_slice<T>(total: usize, slice: &[T]) -> usize {
    slice
        .len()
        .checked_mul(size_of::<T>())
        .and_then(|bytes| total.checked_add(bytes))
        .expect("bounded VM storage fits usize")
}

fn snapshot_bytes(state: &State) -> usize {
    let mut bytes = add_slice(size_of::<Checkpoint>(), &state.frames);
    for frame in &state.frames {
        bytes = add_slice(bytes, &frame.locals);
    }
    bytes = add_slice(bytes, &state.heap);
    for object in &state.heap {
        bytes = add_slice(bytes, object);
    }
    add_slice(add_slice(bytes, &state.operands), &state.transcript)
}

impl Recording {
    fn save(&mut self, state: &State, previous: Option<usize>) {
        let bytes = snapshot_bytes(state);
        debug_assert!(bytes <= MAX_SNAPSHOT);
        let remaining = BYTES.checked_sub(bytes).expect("one snapshot fits");
        while self.snapshots.len() >= COUNT || self.bytes > remaining {
            let oldest = self.snapshots.pop_front().expect("nonempty recording");
            self.bytes = self
                .bytes
                .checked_sub(oldest.bytes)
                .expect("accounted snapshot");
        }
        self.snapshots.push_back(Checkpoint {
            state: state.clone(),
            previous,
            bytes,
        });
        self.bytes = self.bytes.checked_add(bytes).expect("space reserved");
    }
}

impl Machine<'_> {
    /// Begin retaining the deterministic timeline from step zero.
    pub fn enable_checkpoints(&mut self) -> Result<(), Error> {
        if self.state.steps != 0 || self.recording.is_some() {
            return Err(Error::new(0, "enable checkpoints once at step zero"));
        }
        let mut recording = Box::new(Recording {
            snapshots: VecDeque::new(),
            bytes: 0,
            newest: 0,
        });
        recording.save(&self.state, None);
        self.recording = Some(recording);
        Ok(())
    }

    pub(super) fn record_progress(&mut self) {
        if let Some(recording) = &mut self.recording {
            let steps = self.state.steps;
            if steps > recording.newest {
                recording.newest = steps;
                if steps % INTERVAL == 0 {
                    let previous = self
                        .history
                        .back()
                        .map_or(self.pc_before_history, Undo::same_frame_pc);
                    recording.save(&self.state, previous);
                }
            }
        }
    }

    /// Inclusive seek bounds. This query does not scan undo records.
    pub fn history_range(&self) -> (u64, u64) {
        match &self.recording {
            Some(log) => (log.snapshots[0].state.steps, log.newest),
            None => (
                self.state.steps - self.history.len() as u64,
                self.state.steps,
            ),
        }
    }

    /// Logical storage, including populated nested buffers but excluding spare capacity.
    pub fn history_info(&self) -> HistoryInfo {
        let (oldest, newest) = self.history_range();
        let mut undo_bytes = 0usize;
        for delta in &self.history {
            undo_bytes = add_slice(undo_bytes, std::slice::from_ref(delta));
            undo_bytes = add_slice(undo_bytes, &delta.operands);
            if let FrameEdit::Returned(frame) = &delta.frame {
                undo_bytes = add_slice(undo_bytes, &frame.locals);
            }
        }
        let (checkpoints, checkpoint_bytes) = self
            .recording
            .as_ref()
            .map_or((0, 0), |log| (log.snapshots.len(), log.bytes));
        HistoryInfo {
            oldest,
            newest,
            checkpoints,
            checkpoint_bytes,
            undo_bytes,
        }
    }

    /// Retained (absolute step, logical bytes) pairs, oldest first.
    pub fn checkpoints(&self) -> impl Iterator<Item = (u64, usize)> + '_ {
        self.recording
            .iter()
            .flat_map(|log| log.snapshots.iter())
            .map(|cp| (cp.state.steps, cp.bytes))
    }

    /// Move to an observed position atomically. Returns instructions replayed.
    pub fn seek(&mut self, target: u64) -> Result<u64, Error> {
        self.seek_with_allowance(target, INTERVAL)
            .map_err(ReplayError::into_error)
    }

    /// Seek atomically with an explicit maximum number of replayed instructions.
    pub fn seek_with_allowance(&mut self, target: u64, allowance: u64) -> Result<u64, ReplayError> {
        let (oldest, newest) = self.history_range();
        if target < oldest {
            return Err(ReplayError::Evicted(Error::new(
                0,
                format!("step {target} evicted, oldest accessible step is {oldest}"),
            )));
        }
        if target > newest {
            return Err(ReplayError::BeyondNewest(Error::new(
                0,
                format!("step {target} beyond newest accessible step {newest}"),
            )));
        }
        let now = self.state.steps;
        if target <= now && now - target <= self.history.len() as u64 {
            for _ in target..now {
                let reversed = self.reverse();
                debug_assert!(reversed);
            }
            return Ok(0);
        }
        self.restore(target, target, allowance.min(INTERVAL))
    }

    /// Reconstruct missing immediate undo records without changing position.
    /// The caller supplies the remaining replay allowance for this command.
    pub fn refill_history(&mut self, allowance: u64) -> Result<u64, Error> {
        self.refill_with_allowance(allowance)
            .map_err(ReplayError::into_error)
    }

    pub(crate) fn refill_with_allowance(&mut self, allowance: u64) -> Result<u64, ReplayError> {
        let now = self.state.steps;
        if !self.history.is_empty() || self.history_limit == 0 || now == self.history_range().0 {
            return Ok(0);
        }
        self.restore(now, now - 1, allowance.min(INTERVAL))
    }

    fn restore(&mut self, target: u64, anchor: u64, allowance: u64) -> Result<u64, ReplayError> {
        let cp = self
            .recording
            .as_ref()
            .and_then(|log| {
                log.snapshots
                    .iter()
                    .rev()
                    .find(|cp| cp.state.steps <= anchor)
            })
            .ok_or_else(|| {
                ReplayError::Failed(Error::new(0, "no retained checkpoint for target"))
            })?;
        let distance = target
            .checked_sub(cp.state.steps)
            .filter(|&n| n <= allowance)
            .ok_or_else(|| {
                ReplayError::Budget(Error::new(0, "replay instruction limit reached"))
            })?;
        let mut scratch = Machine {
            program: self.program,
            input: self.input.clone(),
            state: cp.state.clone(),
            history: VecDeque::new(),
            history_limit: self.history_limit,
            pc_before_history: cp.previous,
            recording: None,
        };
        for _ in 0..distance {
            if scratch.state.result.is_some() {
                return Err(ReplayError::Failed(Error::new(
                    0,
                    "replay halted before target",
                )));
            }
            scratch.step().map_err(ReplayError::Failed)?;
        }
        if scratch.state.steps != target {
            return Err(ReplayError::Failed(Error::new(0, "replay missed target")));
        }
        self.state = scratch.state;
        self.history = scratch.history;
        self.pc_before_history = scratch.pc_before_history;
        Ok(distance)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compile;

    #[test]
    fn replay_trap_or_early_halt_cannot_commit_partial_results() {
        for source in ["fn main(){return 1/0;}", "fn main(){return 3;}"] {
            let p = compile(source).unwrap();
            let mut vm = Machine::new(&p, vec![], 4).unwrap();
            vm.enable_checkpoints().unwrap();
            vm.step().unwrap();
            // Fault injection: the real high-water mark cannot cross a trap or halt.
            vm.recording.as_mut().unwrap().newest = 12;
            let before = vm.state().clone();
            let info = vm.history_info();
            assert!(vm.seek(12).is_err());
            assert_eq!(vm.state(), &before);
            assert_eq!(vm.history_info(), info);
            assert!(vm.reverse());
            assert_eq!(vm.state().steps, 0);
        }
    }

    #[test]
    fn counter_exhaustion_restores_pc_and_history() {
        let p = compile("fn main(){return 1;}").unwrap();
        let mut vm = Machine::new(&p, vec![], 4).unwrap();
        vm.state.steps = u64::MAX;
        let before = vm.state().clone();
        assert_eq!(vm.step().unwrap_err().message, "step counter exhausted");
        assert_eq!(vm.state(), &before);
        assert_eq!(vm.history_len(), 0);
    }
}
