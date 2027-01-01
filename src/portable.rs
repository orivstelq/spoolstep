//! Optional portable replay adapter. The VM and debugger session do not depend on it.
use crate::session::{Action, DEFAULT_REPLAY_BUDGET, Limits, Session, StopKind};
use crate::{MAX_HISTORY, MAX_SOURCE, State, Value};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{self, Read};

pub const SCHEMA: &str = "spoolstep-recipe-1";
pub const SEMANTICS: &str = "spoolstep-vm-1";
pub const COMPILER: &str = "spoolstep-compiler-1";
pub const MAX_RECIPE_BYTES: usize = 1024 * 1024;
pub const MAX_STEPS: u64 = 1_000_000;
pub const MAX_SAMPLES: usize = 64;
pub const MAX_BREAKPOINTS: usize = 1024;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub steps: String,
    pub history: String,
    pub checkpoints: bool,
    pub replay: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Sample {
    pub step: String,
    pub sha256: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Terminal {
    Halt,
    Trap { line: String, message: String },
    Breakpoint { line: String },
    InstructionBudget,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Recipe {
    pub schema: String,
    pub semantics: String,
    pub compiler: String,
    pub view_only: bool,
    pub source: Option<String>,
    pub source_sha256: String,
    pub input: Option<Vec<String>>,
    pub input_sha256: String,
    pub settings: Settings,
    pub breakpoints: Vec<String>,
    pub stop_step: String,
    pub terminal: Terminal,
    pub samples: Vec<Sample>,
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    VerifiedMatch,
    IncompatibleSemantics,
    AbsentSource,
    AbsentInput,
    BudgetExhausted,
    Divergence,
    ViewOnly,
    InvalidRecipe,
}

#[derive(Clone, Debug, Serialize)]
pub struct Report {
    pub status: Status,
    pub detail: String,
    pub stop_step: Option<String>,
    pub terminal: Option<Terminal>,
    pub samples: Vec<Sample>,
    pub result: Option<String>,
    pub transcript: Vec<String>,
    pub consumed_input: Option<String>,
}

impl Report {
    pub fn failure(status: Status, detail: impl Into<String>) -> Self {
        Self {
            status,
            detail: detail.into(),
            stop_step: None,
            terminal: None,
            samples: Vec::new(),
            result: None,
            transcript: Vec::new(),
            consumed_input: None,
        }
    }
    fn observation(
        status: Status,
        detail: impl Into<String>,
        session: &Session<'_>,
        observation: Observation,
    ) -> Self {
        let state = session.state();
        Self {
            status,
            detail: detail.into(),
            stop_step: Some(state.steps.to_string()),
            terminal: Some(observation.terminal),
            samples: observation.samples,
            result: state.result.map(|v| v.to_string()),
            transcript: state.transcript.iter().map(ToString::to_string).collect(),
            consumed_input: Some(state.consumed_input.to_string()),
        }
    }
}

/// SHA-256 of the exact UTF-8 source bytes (including line endings).
pub fn source_digest(source: &str) -> String {
    format!("{:x}", Sha256::digest(source.as_bytes()))
}

pub fn input_digest(input: &[i64]) -> String {
    let mut bytes = b"spoolstep-input-1\0".to_vec();
    count(&mut bytes, input.len());
    for value in input {
        bytes.extend(value.to_le_bytes());
    }
    format!("{:x}", Sha256::digest(bytes))
}

fn count(bytes: &mut Vec<u8>, number: usize) {
    bytes.extend((number as u64).to_le_bytes());
}
fn value(bytes: &mut Vec<u8>, v: Value) {
    match v {
        Value::Integer(n) => {
            bytes.push(0);
            bytes.extend(n.to_le_bytes());
        }
        Value::Reference(index) => {
            bytes.push(1);
            count(bytes, index);
        }
    }
}
fn optional(bytes: &mut Vec<u8>, v: Option<Value>) {
    match v {
        None => bytes.push(0),
        Some(v) => {
            bytes.push(1);
            value(bytes, v);
        }
    }
}
fn values(bytes: &mut Vec<u8>, list: &[Value]) {
    count(bytes, list.len());
    for &v in list {
        value(bytes, v);
    }
}

/// Canonical v1 observable state bytes, independent of native memory layout.
/// See docs/replay-recipe.md for the byte ordering and tags.
pub fn state_bytes(state: &State) -> Vec<u8> {
    let mut bytes = b"spoolstep-state-1\0".to_vec();
    bytes.extend(state.steps.to_le_bytes());
    count(&mut bytes, state.frames.len());
    for frame in &state.frames {
        count(&mut bytes, frame.function);
        count(&mut bytes, frame.instruction);
        count(&mut bytes, frame.base());
        count(&mut bytes, frame.locals.len());
        for &local in &frame.locals {
            optional(&mut bytes, local);
        }
    }
    values(&mut bytes, &state.operands);
    count(&mut bytes, state.heap.len());
    for object in &state.heap {
        values(&mut bytes, object);
    }
    count(&mut bytes, state.consumed_input);
    values(&mut bytes, &state.transcript);
    optional(&mut bytes, state.result);
    bytes
}

pub fn fingerprint(state: &State) -> String {
    format!("{:x}", Sha256::digest(state_bytes(state)))
}

fn sample(session: &Session<'_>) -> Sample {
    Sample {
        step: session.state().steps.to_string(),
        sha256: fingerprint(session.state()),
    }
}

fn canonical<T: std::str::FromStr + ToString>(text: &str) -> Option<T> {
    let value: T = text.parse().ok()?;
    (value.to_string() == text).then_some(value)
}

fn valid_hash(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Bounded read, with serde's default recursion limit and strict struct fields.
pub fn read_recipe(reader: impl Read) -> Result<Recipe, String> {
    let mut bytes = Vec::new();
    reader
        .take((MAX_RECIPE_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > MAX_RECIPE_BYTES {
        return Err("recipe exceeds 1 MiB".into());
    }
    serde_json::from_slice(&bytes).map_err(|e| format!("invalid recipe JSON: {e}"))
}

pub fn write_recipe(recipe: &Recipe, mut writer: impl io::Write) -> Result<(), String> {
    let mut bytes = serde_json::to_vec_pretty(recipe).map_err(|e| e.to_string())?;
    bytes.push(b'\n');
    if bytes.len() > MAX_RECIPE_BYTES {
        return Err("recipe exceeds 1 MiB".into());
    }
    writer.write_all(&bytes).map_err(|e| e.to_string())
}

#[derive(Clone, Debug)]
pub struct Plan {
    pub source: String,
    pub input: Vec<i64>,
    pub steps: u64,
    pub history: usize,
    pub checkpoints: bool,
    pub breakpoints: Vec<usize>,
    pub samples: Vec<u64>,
}

impl Plan {
    fn session<'a>(&self, program: &'a crate::Program) -> Result<Session<'a>, String> {
        if self.source.len() > MAX_SOURCE
            || self.input.len() > 4096
            || self.steps == 0
            || self.steps > MAX_STEPS
            || !(1..=MAX_HISTORY).contains(&self.history)
            || self.breakpoints.len() > MAX_BREAKPOINTS
            || self.samples.len() > MAX_SAMPLES - 2
            || self.samples.iter().any(|&n| n > self.steps)
        {
            return Err("plan exceeds recipe limits".into());
        }
        let mut session = Session::new(program, self.input.clone(), self.history, self.checkpoints)
            .map_err(|e| e.to_string())?;
        for &line in &self.breakpoints {
            if !session.add_breakpoint(line) {
                return Err(format!("no executable breakpoint line {line}"));
            }
        }
        Ok(session)
    }
}

fn failure(status: Status, detail: impl Into<String>) -> Box<Report> {
    Box::new(Report::failure(status, detail))
}

/// Check compatibility and all imported limits before compiling or executing.
/// A caller may supply missing source/input explicitly. No automatic file reads.
pub fn prepare(
    recipe: &Recipe,
    source: Option<String>,
    input: Option<Vec<i64>>,
    host_steps: u64,
) -> Result<Plan, Box<Report>> {
    if recipe.schema != SCHEMA || recipe.semantics != SEMANTICS || recipe.compiler != COMPILER {
        return Err(failure(
            Status::IncompatibleSemantics,
            "unsupported schema, VM semantics or compiler",
        ));
    }
    if recipe.view_only {
        return Err(failure(
            Status::ViewOnly,
            "redacted recipe is a view-only record",
        ));
    }
    let invalid = || {
        failure(
            Status::InvalidRecipe,
            "invalid canonical fields or recipe limits",
        )
    };
    let steps: u64 = canonical(&recipe.settings.steps).ok_or_else(invalid)?;
    let history: usize = canonical(&recipe.settings.history).ok_or_else(invalid)?;
    let replay: u64 = canonical(&recipe.settings.replay).ok_or_else(invalid)?;
    let terminal_step: u64 = canonical(&recipe.stop_step).ok_or_else(invalid)?;
    if steps == 0
        || steps > MAX_STEPS
        || terminal_step > steps
        || !(1..=MAX_HISTORY).contains(&history)
        || replay != DEFAULT_REPLAY_BUDGET
        || recipe.samples.is_empty()
        || recipe.samples.len() > MAX_SAMPLES
        || recipe.breakpoints.len() > MAX_BREAKPOINTS
        || !valid_hash(&recipe.source_sha256)
        || !valid_hash(&recipe.input_sha256)
    {
        return Err(invalid());
    }
    if steps > host_steps {
        return Err(failure(
            Status::BudgetExhausted,
            "recipe instruction budget exceeds host allowance",
        ));
    }
    for candidate in [recipe.source.as_deref(), source.as_deref()]
        .into_iter()
        .flatten()
    {
        if candidate.len() > MAX_SOURCE {
            return Err(invalid());
        }
        if source_digest(candidate) != recipe.source_sha256 {
            return Err(failure(Status::Divergence, "source fingerprint differs"));
        }
    }
    let source = source
        .or_else(|| recipe.source.clone())
        .ok_or_else(|| failure(Status::AbsentSource, "exact source required"))?;
    let embedded_input = recipe
        .input
        .as_ref()
        .map(|tape| {
            if tape.len() > 4096 {
                return Err(invalid());
            }
            tape.iter()
                .map(|s| canonical(s).ok_or_else(invalid))
                .collect::<Result<Vec<i64>, _>>()
        })
        .transpose()?;
    for candidate in [embedded_input.as_deref(), input.as_deref()]
        .into_iter()
        .flatten()
    {
        if candidate.len() > 4096 {
            return Err(invalid());
        }
        if input_digest(candidate) != recipe.input_sha256 {
            return Err(failure(
                Status::Divergence,
                "input tape fingerprint differs",
            ));
        }
    }
    let input = input
        .or(embedded_input)
        .ok_or_else(|| failure(Status::AbsentInput, "input tape required"))?;
    let mut breakpoints = Vec::new();
    for text in &recipe.breakpoints {
        let line: usize = canonical(text).ok_or_else(invalid)?;
        if line == 0 || line > MAX_SOURCE || breakpoints.last().is_some_and(|&n| n >= line) {
            return Err(invalid());
        }
        breakpoints.push(line);
    }
    let mut samples = Vec::new();
    let mut previous = None;
    for item in &recipe.samples {
        let step: u64 = canonical(&item.step).ok_or_else(invalid)?;
        if step > terminal_step || previous.is_some_and(|n| n >= step) || !valid_hash(&item.sha256)
        {
            return Err(invalid());
        }
        previous = Some(step);
        if step != 0 && step != terminal_step {
            samples.push(step);
        }
    }
    if recipe.samples.first().is_none_or(|s| s.step != "0") || previous != Some(terminal_step) {
        return Err(invalid());
    }
    match &recipe.terminal {
        Terminal::Trap { line, message }
            if canonical::<u64>(line).is_none_or(|n| n > MAX_SOURCE as u64)
                || message.len() > 1024 =>
        {
            return Err(invalid());
        }
        Terminal::Breakpoint { line } if !breakpoints.iter().any(|n| n.to_string() == *line) => {
            return Err(invalid());
        }
        Terminal::InstructionBudget if terminal_step != steps => return Err(invalid()),
        _ => {}
    }
    Ok(Plan {
        source,
        input,
        steps,
        history,
        checkpoints: recipe.settings.checkpoints,
        breakpoints,
        samples,
    })
}

struct Observation {
    terminal: Terminal,
    samples: Vec<Sample>,
}

fn observe(plan: &Plan, session: &mut Session<'_>) -> Result<Observation, String> {
    let mut points = plan.samples.clone();
    points.push(plan.steps);
    points.sort_unstable();
    points.dedup();
    let mut samples = vec![sample(session)];
    let mut terminal = Terminal::InstructionBudget;
    for point in points {
        if point == 0 {
            continue;
        }
        let stop = session.execute(
            Action::Continue,
            Limits {
                instructions: point - session.state().steps,
                replay: 0,
            },
            || false,
        );
        if samples
            .last()
            .is_none_or(|s| s.step != stop.step.to_string())
        {
            samples.push(sample(session));
        }
        terminal = match stop.kind {
            StopKind::InstructionBudget => continue,
            StopKind::Halt(_) => Terminal::Halt,
            StopKind::Trap(error) => Terminal::Trap {
                line: error.line.to_string(),
                message: error.message,
            },
            StopKind::Breakpoint { line } => Terminal::Breakpoint {
                line: line.to_string(),
            },
            other => return Err(format!("unexpected recording stop: {other:?}")),
        };
        break;
    }
    Ok(Observation { terminal, samples })
}

pub fn record(plan: &Plan, omit_source: bool, redact: bool) -> Result<Recipe, String> {
    let program = crate::compile(&plan.source).map_err(|e| e.to_string())?;
    let mut session = plan.session(&program)?;
    let observed = observe(plan, &mut session)?;
    if plan.samples.iter().any(|&n| n > session.state().steps) {
        return Err("sample lies after the recorded stop".into());
    }
    Ok(Recipe {
        schema: SCHEMA.into(),
        semantics: SEMANTICS.into(),
        compiler: COMPILER.into(),
        view_only: redact,
        source: (!(omit_source || redact)).then(|| plan.source.clone()),
        source_sha256: if redact {
            String::new()
        } else {
            source_digest(&plan.source)
        },
        input: (!redact).then(|| plan.input.iter().map(ToString::to_string).collect()),
        input_sha256: if redact {
            String::new()
        } else {
            input_digest(&plan.input)
        },
        settings: Settings {
            steps: plan.steps.to_string(),
            history: plan.history.to_string(),
            checkpoints: plan.checkpoints,
            replay: DEFAULT_REPLAY_BUDGET.to_string(),
        },
        breakpoints: session
            .breakpoints()
            .iter()
            .map(ToString::to_string)
            .collect(),
        stop_step: session.state().steps.to_string(),
        terminal: observed.terminal,
        samples: observed.samples,
    })
}

fn compare(recipe: &Recipe, plan: &Plan, session: &mut Session<'_>) -> Report {
    match observe(plan, session) {
        Ok(observation) => {
            let matches = recipe.stop_step == session.state().steps.to_string()
                && recipe.terminal == observation.terminal
                && recipe.samples == observation.samples;
            let (status, detail) = if matches {
                (
                    Status::VerifiedMatch,
                    "source, input, terminal stop and state fingerprints match",
                )
            } else {
                (
                    Status::Divergence,
                    "terminal stop or state fingerprints differ",
                )
            };
            Report::observation(status, detail, session, observation)
        }
        Err(error) => Report::failure(Status::InvalidRecipe, error),
    }
}

/// Replay verified source and tape in a fresh session. The callback receives
/// the verified stop and the live session only if every expected sample matches.
pub fn reopen<R>(
    recipe: &Recipe,
    source: Option<String>,
    input: Option<Vec<i64>>,
    host_steps: u64,
    on_verified: impl FnOnce(Report, Session<'_>, &Plan) -> R,
) -> Result<R, Box<Report>> {
    let plan = prepare(recipe, source, input, host_steps)?;
    let program =
        crate::compile(&plan.source).map_err(|e| failure(Status::Divergence, e.to_string()))?;
    let mut session = plan
        .session(&program)
        .map_err(|e| failure(Status::InvalidRecipe, e))?;
    let report = compare(recipe, &plan, &mut session);
    if report.status == Status::VerifiedMatch {
        Ok(on_verified(report, session, &plan))
    } else {
        Err(Box::new(report))
    }
}

/// Recompile and verify a recipe without retaining the reconstructed session.
pub fn verify(
    recipe: &Recipe,
    source: Option<String>,
    input: Option<Vec<i64>>,
    host_steps: u64,
) -> Report {
    match reopen(recipe, source, input, host_steps, |report, _, _| report) {
        Ok(report) => report,
        Err(report) => *report,
    }
}
