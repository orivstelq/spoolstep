//! JSON adapter for a dedicated WebAssembly worker. All execution uses Session.
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};
use spoolstep::portable::{self, Recipe, Sample, Settings, Status, Terminal};
use spoolstep::session::{
    Action, Command, DEFAULT_HISTORY, DEFAULT_REPLAY_BUDGET, InstructionEvent, Limits, Progress,
    Session, Stop, StopKind,
};
use spoolstep::{Change, Location, Operation, Primitive, Program, Value, compile};
use std::collections::{BTreeMap, VecDeque};

const MAX_MESSAGE: usize = 2 * 1024 * 1024;
const MAX_SLICE: u64 = 256;
const MAX_EVENTS: usize = 4096;
const MAX_PAGE: usize = 128;
const MAX_BREAKPOINTS: usize = 1024;

self_cell::self_cell! {
    struct OwnedSession {
        owner: Program,
        #[covariant]
        dependent: Session,
    }
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
enum CommandKind {
    Step,
    Continue,
    Back,
    ReverseContinue,
    Seek,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Target {
    Local { function: usize, slot: usize },
    Cell { object: usize, offset: usize },
}
impl From<Target> for Location {
    fn from(t: Target) -> Self {
        match t {
            Target::Local { function, slot } => Self::Local { function, slot },
            Target::Cell { object, offset } => Self::Cell { object, offset },
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Request {
    Compile {
        source: String,
        tape: Vec<String>,
        checkpoints: bool,
        #[serde(default)]
        preserve: bool,
        #[serde(default = "default_history")]
        history: usize,
    },
    Begin {
        action: CommandKind,
        count: String,
        #[serde(default)]
        target: Option<String>,
        #[serde(default = "default_replay")]
        replay: String,
    },
    Poll {
        #[serde(default)]
        cancel: bool,
    },
    Breakpoint {
        line: usize,
        enabled: bool,
    },
    Watch {
        target: Target,
        enabled: bool,
    },
    Inspect {
        kind: String,
        #[serde(default)]
        index: usize,
        #[serde(default)]
        offset: usize,
        #[serde(default = "default_page")]
        limit: usize,
    },
    Snapshot,
    Fingerprint,
    Compare {
        #[serde(default)]
        offset: usize,
    },
    Swap,
    LastWrite {
        object: usize,
        offset: usize,
    },
    OpenRecipe {
        recipe: String,
        #[serde(default)]
        source: Option<String>,
        #[serde(default)]
        tape: Option<Vec<String>>,
    },
    Export {
        #[serde(default)]
        redact: bool,
    },
}
fn default_history() -> usize {
    DEFAULT_HISTORY
}
fn default_replay() -> String {
    DEFAULT_REPLAY_BUDGET.to_string()
}
fn default_page() -> usize {
    64
}
fn number<T: std::str::FromStr + ToString>(s: &str) -> Result<T, String> {
    let n: T = s
        .parse()
        .map_err(|_| "invalid decimal integer".to_owned())?;
    if n.to_string() != s {
        return Err("expected canonical decimal integer".into());
    }
    Ok(n)
}
fn tape(values: Vec<String>) -> Result<Vec<i64>, String> {
    if values.len() > 4096 {
        return Err("input exceeds 4096 integers".into());
    }
    values.iter().map(|v| number(v)).collect()
}
fn val(v: Value) -> Json {
    match v {
        Value::Integer(n) => json!({"kind":"integer", "value":n.to_string()}),
        Value::Reference(id) => json!({"kind":"reference", "id":id}),
    }
}
fn location(l: Location) -> Json {
    match l {
        Location::Local { function, slot } => {
            json!({"kind":"local", "function":function, "slot":slot})
        }
        Location::Cell { object, offset } => {
            json!({"kind":"cell", "object":object, "offset":offset})
        }
    }
}
fn change(c: Change) -> Json {
    json!({"location":location(c.location), "before":c.before.map(val), "after":val(c.after)})
}
fn error(e: &spoolstep::Error) -> Json {
    json!({"line":e.line, "message":e.message})
}
fn stop_kind(k: &StopKind) -> Json {
    match k {
        StopKind::Completed => json!({"kind":"completed"}),
        StopKind::Halt(v) => json!({"kind":"halt", "value":val(*v)}),
        StopKind::Trap(e) => json!({"kind":"trap", "error":error(e)}),
        StopKind::Breakpoint { line } => json!({"kind":"breakpoint", "line":line}),
        StopKind::Watch { change: c, reverse } => {
            json!({"kind":"watch", "change":change(*c), "reverse":reverse})
        }
        StopKind::InstructionBudget => json!({"kind":"instruction_budget"}),
        StopKind::ReplayBudget(e) => json!({"kind":"replay_budget", "error":error(e)}),
        StopKind::Cancelled => json!({"kind":"cancelled"}),
        StopKind::HistoryExhausted => json!({"kind":"history_exhausted"}),
        StopKind::Evicted(e) => json!({"kind":"evicted", "error":error(e)}),
        StopKind::Unsupported(e) => json!({"kind":"unsupported", "error":error(e)}),
        StopKind::ReplayFailed(e) => json!({"kind":"replay_failed", "error":error(e)}),
        StopKind::NoStops => json!({"kind":"no_stops"}),
    }
}
fn terminal(k: &StopKind) -> Option<Terminal> {
    match k {
        StopKind::Halt(_) => Some(Terminal::Halt),
        StopKind::Trap(e) => Some(Terminal::Trap {
            line: e.line.to_string(),
            message: e.message.clone(),
        }),
        StopKind::Breakpoint { line } => Some(Terminal::Breakpoint {
            line: line.to_string(),
        }),
        StopKind::InstructionBudget => Some(Terminal::InstructionBudget),
        _ => None,
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
struct EventKey {
    function: String,
    site: usize,
    occurrence: String,
}
#[derive(Clone, Debug, Serialize)]
struct Origin {
    function: String,
    line: usize,
    step: String,
}
#[derive(Clone, Debug, Serialize)]
struct WriteEvent {
    key: EventKey,
    step: String,
    line: usize,
    pc: usize,
    site_count: usize,
    object: usize,
    offset: usize,
    before: Json,
    after: Json,
    origin: Origin,
}
impl WriteEvent {
    fn step(&self) -> u64 {
        self.step.parse().expect("internal step")
    }
}

struct Trace {
    high_water: u64,
    truncated_through: u64,
    visits: [u64; 64],
    origins: Vec<Option<Origin>>,
    sites: Vec<Vec<Option<usize>>>,
    site_counts: Vec<usize>,
    occurrences: BTreeMap<(usize, usize), u64>,
    writes: VecDeque<WriteEvent>,
}
impl Trace {
    fn new(program: &Program) -> Self {
        let sites: Vec<Vec<Option<usize>>> = program
            .functions()
            .iter()
            .map(|f| {
                let mut ordinal = 0;
                f.code
                    .iter()
                    .map(|i| {
                        if i.operation == Operation::Primitive(Primitive::Store) {
                            ordinal += 1;
                            Some(ordinal)
                        } else {
                            None
                        }
                    })
                    .collect()
            })
            .collect();
        let site_counts = sites
            .iter()
            .map(|sites| sites.iter().filter(|site| site.is_some()).count())
            .collect();
        Self {
            high_water: 0,
            truncated_through: 0,
            visits: [0; 64],
            origins: vec![None; 64],
            sites,
            site_counts,
            occurrences: BTreeMap::new(),
            writes: VecDeque::new(),
        }
    }
    fn observe(&mut self, program: &Program, e: InstructionEvent) {
        // Re-execution of an observed prefix is deterministic. Preserve one
        // event identity per completed step and resume gathering at high water.
        if e.step <= self.high_water {
            return;
        }
        self.high_water = e.step;
        if e.starts_visit {
            self.visits[e.depth] = e.step - 1;
        }
        let function = &program.functions()[e.function];
        let origin = || Origin {
            function: function.name.clone(),
            line: e.instruction.line,
            step: self.visits[e.depth].to_string(),
        };
        if matches!(e.instruction.operation, Operation::Call(_)) && e.depth + 1 < 64 {
            self.origins[e.depth + 1] = Some(origin());
        }
        let Some(c) = e.store else {
            return;
        };
        let Location::Cell { object, offset } = c.location else {
            return;
        };
        let Some(site) = self.sites[e.function][e.pc] else {
            return;
        };
        let occurrence = self.occurrences.entry((e.function, site)).or_default();
        *occurrence += 1;
        let event = WriteEvent {
            key: EventKey {
                function: function.name.clone(),
                site,
                occurrence: occurrence.to_string(),
            },
            step: e.step.to_string(),
            line: e.instruction.line,
            pc: e.pc,
            site_count: self.site_counts[e.function],
            object,
            offset,
            before: c.before.map(val).unwrap_or(Json::Null),
            after: val(c.after),
            origin: self.origins[e.depth].clone().unwrap_or_else(origin),
        };
        if self.writes.len() == MAX_EVENTS {
            self.truncated_through = self.writes.pop_front().expect("full event buffer").step();
        }
        self.writes.push_back(event);
    }
}

struct ObservedEnd {
    step: u64,
    transcript: Vec<Value>,
    result: Option<Value>,
    heap_objects: usize,
    heap_first: Option<Vec<Value>>,
}
impl ObservedEnd {
    fn capture(s: &spoolstep::State) -> Self {
        Self {
            step: s.steps,
            transcript: s.transcript.clone(),
            result: s.result,
            heap_objects: s.heap.len(),
            heap_first: s.heap.first().map(|o| o.iter().take(32).copied().collect()),
        }
    }
}

struct Run {
    cell: OwnedSession,
    source: String,
    input: Vec<i64>,
    checkpoints: bool,
    history: usize,
    initial_hash: String,
    observed: ObservedEnd,
    trace: Trace,
    command: Option<Command>,
    last: StopKind,
}
impl Run {
    fn new(
        source: String,
        input: Vec<i64>,
        checkpoints: bool,
        history: usize,
        breaks: &[usize],
    ) -> Result<Self, Json> {
        let program =
            compile(&source).map_err(|e| json!({"status":"diagnostic", "error":error(&e)}))?;
        let trace = Trace::new(&program);
        let cell = OwnedSession::try_new(program, |p| {
            let mut s =
                Session::new(p, input.clone(), history, checkpoints).map_err(|e| e.to_string())?;
            for &line in breaks {
                if !s.add_breakpoint(line) {
                    return Err(format!("no executable line {line}"));
                }
            }
            Ok::<_, String>(s)
        })
        .map_err(|message| json!({"status":"error", "message":message}))?;
        let initial_hash = portable::fingerprint(cell.borrow_dependent().state());
        let observed = ObservedEnd::capture(cell.borrow_dependent().state());
        Ok(Self {
            cell,
            source,
            input,
            checkpoints,
            history,
            initial_hash,
            observed,
            trace,
            command: None,
            last: StopKind::Completed,
        })
    }
    fn session(&self) -> &Session<'_> {
        self.cell.borrow_dependent()
    }
    fn begin(&mut self, action: Action, limits: Limits) -> Result<(), String> {
        if self.command.is_some() {
            return Err("command already running".into());
        }
        self.command = Some(self.session().begin(action, limits));
        Ok(())
    }
    fn poll(&mut self, cancel: bool) -> Result<(bool, Stop), String> {
        let cmd = self.command.as_mut().ok_or("no active command")?;
        let trace = &mut self.trace;
        let progress = self
            .cell
            .with_dependent_mut(|p, s| s.poll(cmd, MAX_SLICE, || cancel, |e| trace.observe(p, e)));
        match progress {
            Progress::Pending(stop) => Ok((false, stop)),
            Progress::Stopped(stop) => {
                self.last = stop.kind.clone();
                self.command = None;
                if self.session().state().steps == self.trace.high_water {
                    self.observed = ObservedEnd::capture(self.session().state());
                }
                Ok((true, stop))
            }
        }
    }
    fn snapshot(&self) -> Json {
        let s = self.session();
        let state = s.state();
        let program = s.program();
        let range = s.history_info();
        let id = s.stop_id();
        let frames: Vec<_> = state
            .frames
            .iter()
            .enumerate()
            .map(|(depth, frame)| {
                json!({
                    "depth": depth,
                    "function": frame.function,
                    "name": program.functions()[frame.function].name,
                    "pc": frame.instruction,
                    "base": frame.base(),
                    "locals": frame.locals.len()
                })
            })
            .collect();
        let current = state
            .frames
            .last()
            .zip(s.next_instruction())
            .map(|(frame, instruction)| {
                json!({
                    "function": frame.function,
                    "pc": frame.instruction,
                    "line": instruction.line,
                    "operation": format!("{:?}", instruction.operation)
                })
            });
        let functions: Vec<_> = program.functions().iter().enumerate().map(|(index, function)| {
            json!({"index": index, "name": function.name, "instructions": function.code.len()})
        }).collect();
        let checkpoints: Vec<_> = s
            .checkpoints()
            .map(|(step, bytes)| json!({"step": step.to_string(), "bytes": bytes}))
            .collect();
        let watches: Vec<_> = s.watches().iter().copied().map(location).collect();
        let last_store = s.last_store_position().map(|event| {
            let mut item = change(event.change);
            item["function"] = json!(event.function);
            item["pc"] = json!(event.pc);
            item["line"] = json!(event.instruction.line);
            item["step"] = json!(event.step.to_string());
            item
        });
        json!({
            "session": id.session.get().to_string(),
            "revision": id.revision.to_string(),
            "step": state.steps.to_string(),
            "stop": stop_kind(&self.last),
            "current": current,
            "frames": frames,
            "functions": functions,
            "history": {
                "oldest": range.oldest.to_string(),
                "newest": range.newest.to_string(),
                "undo": s.history_len(),
                "undo_bytes": range.undo_bytes,
                "checkpoint_bytes": range.checkpoint_bytes,
                "checkpoints": checkpoints
            },
            "heap_objects": state.heap.len(),
            "operands": state.operands.len(),
            "transcript": state.transcript.len(),
            "consumed_input": state.consumed_input,
            "input_count": self.input.len(),
            "result": state.result.map(val),
            "breakpoints": s.breakpoints(),
            "watches": watches,
            "last_store": last_store,
            "events": self.trace.writes.len(),
            "events_truncated_through": self.trace.truncated_through.to_string()
        })
    }
    fn editor(&self) -> Json {
        json!({"source":self.source,"tape":self.input.iter().map(ToString::to_string).collect::<Vec<_>>(),"checkpoints":self.checkpoints,"history":self.history})
    }
    fn inspect(
        &self,
        kind: &str,
        index: usize,
        offset: usize,
        limit: usize,
    ) -> Result<Json, String> {
        let s = self.session();
        let state = s.state();
        let p = s.program();
        let limit = limit.clamp(1, MAX_PAGE);
        let page = |total: usize, items: Vec<Json>| {
            json!({
                "kind": kind,
                "index": index,
                "offset": offset,
                "total": total,
                "items": items,
                "session": s.stop_id().session.get().to_string(),
                "revision": s.stop_id().revision.to_string()
            })
        };
        match kind {
            "bytecode" => {
                let f = p.functions().get(index).ok_or("unknown function")?;
                Ok(page(f.code.len(), f.code.iter().enumerate().skip(offset).take(limit).map(|(pc, instruction)| {
                    json!({"pc": pc, "line": instruction.line, "operation": format!("{:?}", instruction.operation)})
                }).collect()))
            }
            "locals" => {
                let handle = s.frame_handle(index).ok_or("unknown frame")?;
                let f = s.inspect_frame(handle).ok_or("stale frame")?;
                Ok(page(
                    f.locals.len(),
                    f.locals
                        .iter()
                        .enumerate()
                        .skip(offset)
                        .take(limit)
                        .map(|(slot, value)| {
                            json!({
                                "slot": slot,
                                "name": p.functions()[f.function].locals[slot],
                                "function": f.function,
                                "value": value.map(val)
                            })
                        })
                        .collect(),
                ))
            }
            "heap_objects" => Ok(page(
                state.heap.len(),
                state
                    .heap
                    .iter()
                    .enumerate()
                    .skip(offset)
                    .take(limit)
                    .map(|(id, o)| json!({"id":id,"length":o.len()}))
                    .collect(),
            )),
            "heap" => {
                let object = state.heap.get(index).ok_or("unknown object")?;
                Ok(page(
                    object.len(),
                    object
                        .iter()
                        .enumerate()
                        .skip(offset)
                        .take(limit)
                        .map(|(i, v)| json!({"index":i,"value":val(*v)}))
                        .collect(),
                ))
            }
            "stack" | "transcript" => {
                let list = if kind == "stack" {
                    &state.operands
                } else {
                    &state.transcript
                };
                Ok(page(
                    list.len(),
                    list.iter()
                        .enumerate()
                        .skip(offset)
                        .take(limit)
                        .map(|(i, v)| json!({"index":i,"value":val(*v)}))
                        .collect(),
                ))
            }
            "input" => Ok(page(
                self.input.len(),
                self.input
                    .iter()
                    .enumerate()
                    .skip(offset)
                    .take(limit)
                    .map(|(i, n)| json!({"index":i,"value":val(Value::Integer(*n))}))
                    .collect(),
            )),
            "events" => {
                let step = state.steps;
                let oldest = s.history_range().0;
                let relevant: Vec<_> = self
                    .trace
                    .writes
                    .iter()
                    .filter(|e| e.step() <= step)
                    .collect();
                Ok(page(
                    relevant.len(),
                    relevant
                        .iter()
                        .rev()
                        .skip(offset)
                        .take(limit)
                        .map(|e| json!({"event":e,"accessible":e.step()>oldest}))
                        .collect(),
                ))
            }
            _ => Err("unknown inspection kind".into()),
        }
    }
    fn export(&self, redact: bool) -> Result<Json, String> {
        let s = self.session();
        let state = s.state();
        let step = state.steps;
        let (terminal, steps, breakpoints) = if state.result.is_some() {
            (Terminal::Halt, step, vec![])
        } else if let StopKind::Trap(e) = &self.last {
            (
                Terminal::Trap {
                    line: e.line.to_string(),
                    message: e.message.clone(),
                },
                step.checked_add(1).ok_or("step counter exhausted")?,
                vec![],
            )
        } else if step == 0 {
            let line = s
                .next_instruction()
                .ok_or("no entry instruction")?
                .line
                .to_string();
            (Terminal::Breakpoint { line: line.clone() }, 1, vec![line])
        } else {
            (Terminal::InstructionBudget, step, vec![])
        };
        if steps == 0 || steps > portable::MAX_STEPS {
            return Err("position exceeds portable replay budget".into());
        }
        let mut samples = vec![Sample {
            step: "0".into(),
            sha256: self.initial_hash.clone(),
        }];
        if step != 0 {
            samples.push(Sample {
                step: step.to_string(),
                sha256: portable::fingerprint(state),
            });
        }
        let recipe = Recipe {
            schema: portable::SCHEMA.into(),
            semantics: portable::SEMANTICS.into(),
            compiler: portable::COMPILER.into(),
            view_only: redact,
            source: (!redact).then(|| self.source.clone()),
            source_sha256: if redact {
                String::new()
            } else {
                portable::source_digest(&self.source)
            },
            input: (!redact).then(|| self.input.iter().map(ToString::to_string).collect()),
            input_sha256: if redact {
                String::new()
            } else {
                portable::input_digest(&self.input)
            },
            settings: Settings {
                steps: steps.to_string(),
                history: self.history.to_string(),
                checkpoints: self.checkpoints,
                replay: default_replay(),
            },
            breakpoints,
            stop_step: step.to_string(),
            terminal,
            samples,
        };
        let mut bytes = Vec::new();
        portable::write_recipe(&recipe, &mut bytes)?;
        Ok(json!({
            "status": "preview",
            "source_included": !redact,
            "input_included": !redact,
            "view_only": redact,
            "bytes": bytes.len(),
            "step": step.to_string(),
            "terminal": recipe.terminal,
            "recipe": String::from_utf8(bytes).expect("JSON UTF-8")
        }))
    }
    fn last_write(&self, object: usize, offset: usize) -> Json {
        let s = self.session();
        let current = s.state().steps;
        let oldest = s.history_range().0;
        let found = self.trace.writes.iter().rev().find(|e| {
            e.step() <= current && e.step() > oldest && e.object == object && e.offset == offset
        });
        if let Some(event) = found {
            let origin_accessible = event
                .origin
                .step
                .parse::<u64>()
                .is_ok_and(|step| step >= oldest && step <= current);
            json!({
                "status": "found",
                "oldest": oldest.to_string(),
                "current": current.to_string(),
                "origin_accessible": origin_accessible,
                "event": event
            })
        } else {
            json!({"status":if oldest>0 || self.trace.truncated_through>0 {"unknown"}else{"none"},"oldest":oldest.to_string(),"current":current.to_string()})
        }
    }
}

struct ImportJob {
    run: Run,
    recipe: Recipe,
    points: VecDeque<u64>,
    samples: Vec<Sample>,
}
impl ImportJob {
    fn poll(&mut self) -> Result<Option<Status>, String> {
        if self.run.command.is_none() {
            let point = *self.points.front().ok_or("missing replay endpoint")?;
            self.run.begin(
                Action::Continue,
                Limits {
                    instructions: point - self.run.session().state().steps,
                    replay: 0,
                },
            )?;
        }
        let (done, stop) = self.run.poll(false)?;
        if !done {
            return Ok(None);
        }
        if self
            .samples
            .last()
            .is_none_or(|s| s.step != stop.step.to_string())
        {
            self.samples.push(Sample {
                step: stop.step.to_string(),
                sha256: portable::fingerprint(self.run.session().state()),
            });
        }
        self.points.pop_front();
        if stop.kind == StopKind::InstructionBudget && !self.points.is_empty() {
            return Ok(None);
        }
        let matches = terminal(&stop.kind).as_ref() == Some(&self.recipe.terminal)
            && self.recipe.stop_step == stop.step.to_string()
            && self.samples == self.recipe.samples;
        Ok(Some(if matches {
            Status::VerifiedMatch
        } else {
            Status::Divergence
        }))
    }
}

#[derive(Default)]
pub struct Engine {
    active: Option<Run>,
    previous: Option<Run>,
    import: Option<ImportJob>,
}
impl Engine {
    fn current(&self) -> Result<&Run, String> {
        self.active
            .as_ref()
            .ok_or_else(|| "compile a program first".into())
    }
    fn current_mut(&mut self) -> Result<&mut Run, String> {
        self.active
            .as_mut()
            .ok_or_else(|| "compile a program first".into())
    }
    fn activate(&mut self, run: Run, preserve: bool) -> Json {
        if preserve {
            self.previous = self.active.take();
        }
        self.active = Some(run);
        let active = self.active.as_ref().unwrap();
        json!({"status":"ready","snapshot":active.snapshot(),"editor":active.editor(),"has_previous":self.previous.is_some()})
    }
    pub fn handle(&mut self, bytes: &[u8]) -> Json {
        if bytes.len() > MAX_MESSAGE {
            return json!({"status":"error","message":"message exceeds 2 MiB"});
        }
        let req = match serde_json::from_slice(bytes) {
            Ok(r) => r,
            Err(e) => return json!({"status":"error","message":format!("invalid request: {e}")}),
        };
        match self.dispatch(req) {
            Ok(r) => r,
            Err(message) => json!({"status":"error","message":message}),
        }
    }
    fn dispatch(&mut self, req: Request) -> Result<Json, String> {
        let busy =
            self.import.is_some() || self.active.as_ref().is_some_and(|r| r.command.is_some());
        if busy && !matches!(req, Request::Poll { .. }) {
            return Err("execution command is running".into());
        }
        match req {
            Request::Compile {
                source,
                tape: values,
                checkpoints,
                preserve,
                history,
            } => match Run::new(source, tape(values)?, checkpoints, history, &[]) {
                Ok(run) => Ok(self.activate(run, preserve)),
                Err(e) => Ok(e),
            },
            Request::Begin {
                action,
                count,
                target,
                replay,
            } => {
                let count: u64 = number(&count)?;
                let replay: u64 = number(&replay)?;
                if count == 0 || count > portable::MAX_STEPS || replay > DEFAULT_REPLAY_BUDGET {
                    return Err("command exceeds host budget".into());
                }
                let action = match action {
                    CommandKind::Step => Action::Step,
                    CommandKind::Continue => Action::Continue,
                    CommandKind::Back => Action::Back,
                    CommandKind::ReverseContinue => Action::ReverseContinue,
                    CommandKind::Seek => {
                        Action::Seek(number(target.as_deref().ok_or("seek target required")?)?)
                    }
                };
                self.current_mut()?.begin(
                    action,
                    Limits {
                        instructions: count,
                        replay,
                    },
                )?;
                Ok(json!({"status":"running"}))
            }
            Request::Poll { cancel } => {
                if let Some(import) = &mut self.import {
                    if cancel {
                        self.import = None;
                        return Ok(
                            json!({"status":"cancelled","detail":"verification cancelled; prior session preserved"}),
                        );
                    }
                    let result = import.poll()?;
                    if let Some(status) = result {
                        let job = self.import.take().unwrap();
                        if status == Status::VerifiedMatch {
                            let mut reply = self.activate(job.run, true);
                            reply["status"] = json!("verified_match");
                            reply["detail"] = json!("source, input, terminal and samples match");
                            return Ok(reply);
                        }
                        return Ok(
                            json!({"status":status,"detail":"recorded stop or samples differ"}),
                        );
                    }
                    return Ok(
                        json!({"status":"running","step":import.run.session().state().steps.to_string(),"phase":"verify"}),
                    );
                }
                let run = self.current_mut()?;
                let (done, stop) = run.poll(cancel)?;
                if done {
                    Ok(
                        json!({"status":"stopped","snapshot":run.snapshot(),"moved":stop.moved.to_string(),"replayed":stop.replayed.to_string()}),
                    )
                } else {
                    Ok(
                        json!({"status":"running","step":stop.step.to_string(),"moved":stop.moved.to_string(),"replayed":stop.replayed.to_string()}),
                    )
                }
            }
            Request::Breakpoint { line, enabled } => {
                let run = self.current_mut()?;
                run.cell.with_dependent_mut(|_, s| {
                    if enabled {
                        if s.breakpoints().len() >= MAX_BREAKPOINTS
                            && !s.breakpoints().contains(&line)
                        {
                            return Err("breakpoint limit reached".to_owned());
                        }
                        if !s.add_breakpoint(line) {
                            return Err("line has no instruction".to_owned());
                        }
                    } else {
                        s.remove_breakpoint(line);
                    }
                    Ok(())
                })?;
                Ok(json!({"status":"ready","snapshot":run.snapshot()}))
            }
            Request::Watch { target, enabled } => {
                let run = self.current_mut()?;
                run.cell.with_dependent_mut(|_, s| {
                    let l = target.into();
                    if enabled {
                        s.add_watch(l).map_err(|e| format!("{e:?}"))?;
                    } else {
                        s.remove_watch(l);
                    }
                    Ok::<_, String>(())
                })?;
                Ok(json!({"status":"ready","snapshot":run.snapshot()}))
            }
            Request::Inspect {
                kind,
                index,
                offset,
                limit,
            } => Ok(
                json!({"status":"ready","page":self.current()?.inspect(&kind,index,offset,limit)?}),
            ),
            Request::Snapshot => Ok(
                json!({"status":"ready","snapshot":self.current()?.snapshot(),"has_previous":self.previous.is_some()}),
            ),
            Request::Fingerprint => Ok(
                json!({"status":"ready","sha256":portable::fingerprint(self.current()?.session().state())}),
            ),
            Request::LastWrite { object, offset } => Ok(self.current()?.last_write(object, offset)),
            Request::Export { redact } => self.current()?.export(redact),
            Request::Swap => {
                if self.previous.is_none() {
                    return Err("no previous run".into());
                }
                std::mem::swap(&mut self.active, &mut self.previous);
                let a = self.current()?;
                Ok(
                    json!({"status":"ready","snapshot":a.snapshot(),"editor":a.editor(),"has_previous":self.previous.is_some()}),
                )
            }
            Request::Compare { offset } => self.compare(offset),
            Request::OpenRecipe {
                recipe,
                source,
                tape: values,
            } => {
                let recipe = match portable::read_recipe(recipe.as_bytes()) {
                    Ok(r) => r,
                    Err(message) => return Ok(json!({"status":"invalid_recipe","detail":message})),
                };
                let plan = match portable::prepare(
                    &recipe,
                    source,
                    values.map(tape).transpose()?,
                    portable::MAX_STEPS,
                ) {
                    Ok(p) => p,
                    Err(r) => return Ok(serde_json::to_value(*r).expect("report")),
                };
                let mut points: VecDeque<_> = plan.samples.iter().copied().collect();
                points.push_back(plan.steps);
                let run = match Run::new(
                    plan.source,
                    plan.input,
                    plan.checkpoints,
                    plan.history,
                    &plan.breakpoints,
                ) {
                    Ok(r) => r,
                    Err(e) => return Ok(e),
                };
                let samples = vec![Sample {
                    step: "0".into(),
                    sha256: run.initial_hash.clone(),
                }];
                self.import = Some(ImportJob {
                    run,
                    recipe,
                    points,
                    samples,
                });
                Ok(json!({"status":"running","phase":"verify"}))
            }
        }
    }
    fn compare(&self, offset: usize) -> Result<Json, String> {
        let left = self.previous.as_ref().ok_or("no previous run")?;
        let right = self.current()?;
        let left_step = left.observed.step;
        let right_step = right.observed.step;
        let mut map: BTreeMap<&EventKey, (Option<&WriteEvent>, Option<&WriteEvent>)> =
            BTreeMap::new();
        for e in left.trace.writes.iter().filter(|e| e.step() <= left_step) {
            map.entry(&e.key).or_default().0 = Some(e);
        }
        for e in right.trace.writes.iter().filter(|e| e.step() <= right_step) {
            map.entry(&e.key).or_default().1 = Some(e);
        }
        let mut rows: Vec<_> = map
            .into_iter()
            .map(|(key, (a, b))| {
                let relation = match (a, b) {
                    (Some(a), Some(b)) if a.line != b.line || a.site_count != b.site_count => {
                        "ambiguous"
                    }
                    (Some(a), Some(b)) if a.object != b.object || a.offset != b.offset => {
                        "destination_differs"
                    }
                    (Some(a), Some(b)) if a.before != b.before || a.after != b.after => {
                        "value_differs"
                    }
                    (Some(_), Some(_)) => "match",
                    _ => "unmatched",
                };
                let earliest = a
                    .map(WriteEvent::step)
                    .into_iter()
                    .chain(b.map(WriteEvent::step))
                    .min()
                    .unwrap_or(0);
                (earliest, key, a, b, relation)
            })
            .collect();
        rows.sort_by_key(|r| r.0);
        let serialize_row = |(_, key, a, b, relation): &(
            u64,
            &EventKey,
            Option<&WriteEvent>,
            Option<&WriteEvent>,
            &str,
        )| {
            let available = |run: &Run, event: Option<&WriteEvent>| {
                event.is_some_and(|e| {
                    let (old, new) = run.session().history_range();
                    e.step() > old && e.step() <= new
                })
            };
            json!({"key":key,"relation":relation,"previous":a,"current":b,"previous_accessible":available(left,*a),"current_accessible":available(right,*b)})
        };
        let first = rows
            .iter()
            .find(|r| r.4 == "destination_differs")
            .map(serialize_row);
        let page = rows
            .iter()
            .skip(offset)
            .take(MAX_PAGE)
            .map(serialize_row)
            .collect::<Vec<_>>();
        let summary = |r: &Run| {
            let st = &r.observed;
            let (old, new) = r.session().history_range();
            let transcript: Vec<_> = st.transcript.iter().take(64).copied().map(val).collect();
            let heap_first = st
                .heap_first
                .as_ref()
                .map(|object| object.iter().copied().map(val).collect::<Vec<_>>());
            json!({
                "step": st.step.to_string(),
                "oldest": old.to_string(),
                "newest": new.to_string(),
                "result": st.result.map(val),
                "transcript_count": st.transcript.len(),
                "transcript": transcript,
                "heap_objects": st.heap_objects,
                "heap_first": heap_first,
                "truncated_through": r.trace.truncated_through.to_string()
            })
        };
        Ok(json!({
            "status": "ready",
            "previous": summary(left),
            "current": summary(right),
            "same_output": left.observed.transcript == right.observed.transcript && left.observed.result == right.observed.result,
            "first_destination_difference": first,
            "total": rows.len(),
            "offset": offset,
            "rows": page
        }))
    }
}

#[cfg(target_arch = "wasm32")]
mod abi {
    use super::*;
    use std::cell::RefCell;
    thread_local! {
        static ENGINE: RefCell<Engine> = RefCell::new(Engine::default());
        static INPUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
        static OUTPUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    }
    #[unsafe(no_mangle)]
    pub extern "C" fn request_buffer(size: u32) -> u32 {
        if size as usize > MAX_MESSAGE {
            return 0;
        }
        INPUT.with(|input| {
            let mut input = input.borrow_mut();
            input.resize(size as usize, 0);
            input.as_mut_ptr() as u32
        })
    }
    #[unsafe(no_mangle)]
    pub extern "C" fn dispatch() -> u32 {
        let reply =
            INPUT.with(|input| ENGINE.with(|engine| engine.borrow_mut().handle(&input.borrow())));
        OUTPUT.with(|out| {
            let mut out = out.borrow_mut();
            *out = serde_json::to_vec(&reply).expect("serialize reply");
            if out.len() > MAX_MESSAGE {
                *out = b"{\"status\":\"error\",\"message\":\"response exceeds limit\"}".to_vec();
            }
            out.len() as u32
        })
    }
    #[unsafe(no_mangle)]
    pub extern "C" fn response_buffer() -> u32 {
        OUTPUT.with(|output| output.borrow().as_ptr() as u32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn call(engine: &mut Engine, request: Json) -> Json {
        engine.handle(&serde_json::to_vec(&request).unwrap())
    }
    #[test]
    fn imported_recipe_restores_paged_native_state() {
        let mut engine = Engine::default();
        let recipe = include_str!("../../../tests/fixtures/recipes/replay-v1.json");
        assert_eq!(
            call(&mut engine, json!({"op":"open_recipe","recipe":recipe}))["status"],
            "running"
        );
        let report = loop {
            let result = call(&mut engine, json!({"op":"poll"}));
            if result["status"] != "running" {
                break result;
            }
        };
        assert_eq!(report["status"], "verified_match");
        assert_eq!(report["snapshot"]["step"], "14062");
        call(
            &mut engine,
            json!({"op":"begin","action":"seek","count":"1","target":"3500"}),
        );
        let result = call(&mut engine, json!({"op":"poll"}));
        assert_eq!(result["snapshot"]["step"], "3500");
        let page = call(
            &mut engine,
            json!({"op":"inspect","kind":"heap","index":0,"limit":1}),
        );
        assert_eq!(page["page"]["total"], 2);
        assert_eq!(page["page"]["items"].as_array().unwrap().len(), 1);
        assert_eq!(page["page"]["items"][0]["value"]["value"], "27218");
    }
    #[test]
    fn interrupted_import_preserves_original_session() {
        let mut engine = Engine::default();
        let starting = call(
            &mut engine,
            json!({"op":"compile","source":"fn main(){return 7;}","tape":[],"checkpoints":true}),
        );
        let id = &starting["snapshot"]["session"];
        call(
            &mut engine,
            json!({"op":"open_recipe","recipe":include_str!("../../../tests/fixtures/recipes/replay-v1.json")}),
        );
        assert_eq!(
            call(&mut engine, json!({"op":"poll","cancel":true}))["status"],
            "cancelled"
        );
        assert_eq!(
            &call(&mut engine, json!({"op":"snapshot"}))["snapshot"]["session"],
            id
        );
    }
}
